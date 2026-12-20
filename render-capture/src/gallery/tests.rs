use super::*;
use serde_json::json;

fn surface() -> Surface {
    Surface {
        positions: vec![[0., 0., 0.], [0., 1., 0.], [1., 0., 0.]],
        normals: vec![[0., 0., 1.]; 3],
        uv: vec![],
        indices: vec![],
        material: Material {
            name: "Test".into(),
            albedo_linear: [0.5, 0.25, 0., 1.],
            metallic: 0.,
            roughness: 1.,
        },
    }
}

#[test]
fn preserves_unindexed_draw_and_rejects_invalid_triangles() -> Result<()> {
    let mut s = surface();
    s.validate(EquipmentKind::Pump)?;
    assert_eq!(s.triangles().collect::<Vec<_>>(), [[0, 1, 2]]);
    s.indices = vec![1, 2, 0];
    s.validate(EquipmentKind::Pump)?;
    assert_eq!(s.triangles().next(), Some([1, 2, 0]));
    for indices in [vec![0, 1], vec![0, 1, 3], vec![0, 1, 0], vec![0, 2, 1]] {
        s.indices = indices;
        assert!(s.validate(EquipmentKind::Pump).is_err());
    }
    s.indices.clear();
    s.positions[2] = [0., 0.5, 0.];
    assert!(s.validate(EquipmentKind::Pump).is_err());
    Ok(())
}

#[test]
fn rejects_bad_attributes_and_finishes() {
    let cases: &[fn(&mut Surface)] = &[
        |s| s.positions[1][0] = f32::NAN,
        |s| s.positions[0][2] = 1.01,
        |s| s.normals.truncate(2),
        |s| s.normals[0] = [0.; 3],
        |s| s.normals[0][0] = f32::INFINITY,
        |s| s.uv = vec![[0., 0.]; 2],
        |s| s.uv = vec![[0., f32::NAN]; 3],
        |s| s.material.name.clear(),
        |s| s.material.albedo_linear[0] = -1.,
        |s| s.material.metallic = 2.,
        |s| s.material.roughness = f32::NAN,
    ];
    for (i, change) in cases.iter().enumerate() {
        let mut s = surface();
        change(&mut s);
        assert!(s.validate(EquipmentKind::Pump).is_err(), "case {i}");
    }
}

#[test]
fn rejects_mixed_capture_camera_layout_and_corruption() -> Result<()> {
    let meshes = KINDS.map(|(kind, _)| Mesh {
        kind,
        surfaces: vec![surface()],
    });
    let mut g = Gallery {
        version: 1,
        capture_id: "capture".into(),
        key: KEY,
        feet: FEET,
        v5_enabled: true,
        surface_detail: true,
        front_face: "cw".into(),
        meshes,
        instances: std::array::from_fn(|i| Instance {
            mesh: i % 6,
            translation: [
                56. + 3. * (i % 6) as f32,
                109. + 1.5 * (i / 6) as f32,
                24.5 - 4. * (i / 6) as f32,
            ],
        }),
    };
    g.validate("capture")?;
    assert!(g.validate("other").is_err());
    g.key.tick -= 1;
    assert!(g.validate("capture").is_err());
    g.key = KEY;
    g.key.pose.pitch = -0.04;
    assert!(g.validate("capture").is_err());
    g.key = KEY;
    g.instances.swap(0, 6);
    assert!(g.validate("capture").is_err());
    g.instances.swap(0, 6);
    g.meshes.swap(0, 1);
    assert!(g.validate("capture").is_err());
    let err = Gallery::decode(b"{}", b"bad", "capture").err().unwrap();
    assert!(err.to_string().contains("digest"));
    assert!(serde_json::from_value::<Gallery>(json!({"version":1})).is_err());
    Ok(())
}

#[test]
#[ignore = "requires local A2 capture and R6 Godot export, see README"]
fn accepts_r6_export() -> Result<()> {
    let data = Dataset::load(std::env::var("EXA_CAPTURE")?)?;
    let g = data.load_gallery(std::env::var("EXA_GALLERY")?)?;
    let expected = if g.v5_enabled {
        [5180, 6232, 5272, 6208, 6968, 2460]
    } else {
        [4180, 5040, 4808, 5520, 6200, 2252]
    };
    for (mesh, count) in g.meshes.iter().zip(expected) {
        assert_eq!(
            mesh.surfaces
                .iter()
                .map(|s| s.triangles().len())
                .sum::<usize>(),
            count
        );
        assert!(mesh.surfaces.iter().all(|s| !s.uv.is_empty()));
        let steel = &mesh
            .surfaces
            .iter()
            .find(|s| s.material.name == "Brushed stainless")
            .context("missing steel")?
            .material;
        assert!((steel.albedo_linear[0] - 0.47).abs() < 1e-5 && steel.metallic == 1.);
        let roughness = if g.v5_enabled {
            0.34 / 0.80
        } else {
            0.34 / 0.92
        };
        assert!((steel.roughness - roughness).abs() < 1e-5);
    }
    Ok(())
}
