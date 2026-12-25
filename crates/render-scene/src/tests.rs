use super::*;
use std::fs;

#[test]
fn damaged_manifest_and_geometry_are_rejected() -> Result<()> {
    let root = std::env::temp_dir().join(format!(
        "r10-scene-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&root)?;
    let mut m = empty();
    m.geometry_bytes = 4;
    m.geometry_sha256 = sha256(b"data");
    let write = |m: &Manifest| -> Result<()> {
        let bytes = serde_json::to_vec(m)?;
        fs::write(root.join("scene.sha256"), sha256(&bytes))?;
        fs::write(root.join("scene.json"), bytes)?;
        Ok(())
    };
    let rejected = |reason: &str| {
        let err = Package::open(&root)
            .err()
            .expect("invalid package accepted");
        assert!(err.to_string().contains(reason), "{err}");
    };
    write(&m)?;
    for wrong in ["a".repeat(64), "1234".into(), "F".repeat(64)] {
        let err = Package::open_expected(&root, &wrong)
            .err()
            .expect("wrong fingerprint accepted");
        assert!(err.to_string().contains("scene fingerprint"));
    }
    fs::write(root.join("scene.json"), b"{}")?;
    rejected("manifest digest");
    m.version = 0;
    write(&m)?;
    rejected("unsupported version");
    m.version = LEGACY_VERSION;
    write(&m)?;
    fs::write(root.join("geometry.bin"), b"DATA")?;
    rejected("geometry digest");
    fs::write(root.join("geometry.bin"), b"data!")?;
    rejected("file size");
    for file in ["scene.sha256", "scene.json", "geometry.bin"] {
        fs::remove_file(root.join(file))?;
    }
    fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn raw_surface_covers_exactly_the_planes() {
    let mut manifest = empty();
    manifest.surfaces.push(Surface {
        offset: 4,
        vertices: 3,
        indices: 3,
        material: Material::Water,
    });
    let mut p = Package {
        manifest,
        data: (0..188).collect(),
        fingerprint: String::new(),
    };
    let raw = p.surface_bytes(0).unwrap();
    assert_eq!(raw, &p.data[4..184]);
    let s = p.planes(0).unwrap();
    assert_eq!(
        raw,
        [s.positions, s.normals, s.uv, s.colors, s.uv2, s.indices].concat()
    );
    assert!(p.surface_bytes(1).is_none());
    p.data.truncate(183);
    assert!(p.surface_bytes(0).is_none());
    p.manifest.surfaces[0].offset = usize::MAX;
    assert!(p.surface_bytes(0).is_none());
    p.manifest.surfaces[0].vertices = usize::MAX;
    assert!(p.surface_bytes(0).is_none());
}

pub(super) fn empty() -> Manifest {
    Manifest {
        version: LEGACY_VERSION,
        source: None,
        capture: format!("sha256-{}", sha256(b"capture")),
        gallery_sha256: sha256(b"gallery"),
        viewport: [1280, 800],
        clip: [0.05, 2048.],
        hz: 30,
        front: "cw".into(),
        geometry_bytes: 0,
        geometry_sha256: String::new(),
        surfaces: vec![],
        resources: vec![],
        frames: vec![],
        close: vec![],
    }
}

#[test]
fn source_identifiers_are_canonical() -> Result<()> {
    let mut m = empty();
    m.geometry_sha256 = sha256(b"data");
    m.check_header()?;
    for invalid in [
        "a".repeat(63),
        "a".repeat(65),
        "A".repeat(64),
        "g".repeat(64),
        format!("{}\n", "a".repeat(63)),
    ] {
        let mut bad = empty();
        bad.geometry_sha256 = m.geometry_sha256.clone();
        bad.capture = format!("sha256-{invalid}");
        assert!(bad.check_header().is_err());
        bad.capture = m.capture.clone();
        bad.gallery_sha256 = invalid;
        assert!(bad.check_header().is_err());
    }
    m.capture = sha256(b"missing-prefix");
    assert!(m.check_header().is_err());
    Ok(())
}

#[test]
#[ignore = "set EXA_SCENE to a compiled A2+A3 package"]
fn actual_handoffs_and_corrupt_references() -> Result<()> {
    let dir = std::env::var_os("EXA_SCENE").context("EXA_SCENE")?;
    let expected = fs::read_to_string(Path::new(&dir).join("scene.sha256"))?;
    let package = Package::open_expected(dir, &expected)?;
    let mut m = package.manifest;
    let forest: Vec<_> = m.frames[..=1].iter().flat_map(|f| &f.batches).collect();
    let mut replaced = 0;
    let mut covered_by_parent = 0;
    for pair in forest.windows(2) {
        assert!(pair[1].coverage.covered_columns >= pair[0].coverage.covered_columns);
        let next = &pair[1].visible;
        for &id in &pair[0].visible {
            let Key::Far { origin, stride, .. } = m.resources[id].key else {
                continue;
            };
            if stride <= 1 || next.contains(&id) {
                continue;
            }
            // Early A2 tiles can already be visible before their parent arrives.
            // A newly available ancestor may cover them until all siblings are ready.
            if next.iter().any(|&other| {
                let Key::Far {
                    origin: o,
                    stride: s,
                    ..
                } = m.resources[other].key
                else {
                    return false;
                };
                let size = i32::from(s) * 16;
                s >= stride && origin.map(|v| v.div_euclid(size) * size) == o
            }) {
                covered_by_parent += 1;
                continue;
            }
            let span = i32::from(stride) * 16;
            let area: usize = next
                .iter()
                .filter_map(|&child| {
                    let Key::Far {
                        origin: o,
                        stride: s,
                        ..
                    } = m.resources[child].key
                    else {
                        return None;
                    };
                    (s < stride && (0..2).all(|i| (origin[i]..origin[i] + span).contains(&o[i])))
                        .then_some(usize::from(s).pow(2))
                })
                .sum();
            assert_eq!(area, usize::from(stride).pow(2));
            replaced += 1;
        }
    }
    assert!(replaced > 0);
    println!("forest refinements={replaced} covered_by_same_or_coarser={covered_by_parent}");
    assert!(m.frames[4..124].iter().all(|f| f.gate.is_none()));
    assert!(m.frames[123].center[0] < m.frames[3].center[0]);
    assert!(m.resources.iter().any(|r| r.surfaces.is_empty()));
    assert!(m
        .surfaces
        .iter()
        .any(|s| matches!(s.material, Material::Water)));
    let old = m.frames[1].gate.take();
    assert!(m.schedule().is_err());
    m.frames[1].gate = old;
    m.resources[0].network_epoch = 1;
    assert!(m.schedule().is_err());
    m.resources[0].network_epoch = 2;
    let id = m.frames[132].batches[0].release.pop().unwrap();
    assert!(m.schedule().is_err());
    m.frames[132].batches[0].release.push(id);
    m.schedule()?;
    // Exercise a different start even if the real captures happen to coincide.
    let shift = |value: &mut String| -> Result<()> {
        *value = (value.parse::<u64>()? + 9876).to_string();
        Ok(())
    };
    if let Some(source) = &mut m.source {
        shift(&mut source.sim_tick)?;
        shift(&mut source.clock_tick)?;
    }
    for f in &mut m.frames {
        if let Some(tick) = &mut f.frame_tick {
            shift(tick)?;
        }
        for value in [
            &mut f.sim_tick,
            &mut f.clock_tick,
            &mut f.authority_tick,
            &mut f.clock_sync,
        ] {
            shift(value)?;
        }
    }
    m.schedule()?;
    let saved = std::mem::replace(&mut m.frames[1].sim_tick, "1".into());
    assert!(m.schedule().is_err());
    m.frames[1].sim_tick = saved;
    m.schedule()?;
    m.close.pop();
    assert!(m.schedule().is_err());
    let start = u64::MAX.to_string();
    if let Some(source) = &mut m.source {
        source.sim_tick = start.clone();
        m.frames[0].frame_tick = Some(start.clone());
    } else {
        m.frames[0].authority_tick = start.clone();
        m.frames[0].clock_tick = start.clone();
    }
    m.frames[0].sim_tick = start;
    assert!(m
        .schedule()
        .unwrap_err()
        .to_string()
        .contains("clock overflow"));
    Ok(())
}
