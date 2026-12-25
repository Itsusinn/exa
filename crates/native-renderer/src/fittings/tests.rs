use super::*;
use crate::{
    components::Library,
    machinery::{build, Shape},
};
use exa_native_client::{industry::Anchor, inspection::Instruments};
use exa_protocol::{ColumnDesign, Equipment, EquipmentKind as K, EquipmentReading, PipeAnchor};

fn record(kind: K) -> Equipment {
    Equipment {
        id: 17,
        revision: 1,
        kind,
        origin: [0; 3],
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: kind.is_column().then(ColumnDesign::default),
        utility: kind.initial_utility(),
        contents: vec![],
        internal_energy_j: 0.,
        enabled: true,
        unit_enabled: false,
        opening: 0.25,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}
fn sample() -> EquipmentReading {
    EquipmentReading {
        status: "flowing".into(),
        temperature_k: None,
        pressure_pa: Some(101325.),
        volume_m3: 0.5,
        capacity_m3: 2.,
        flow_m3_s: -0.002,
        thermal: None,
    }
}
fn show(model: &Model, d: &Equipment, v5: bool) -> Visual {
    project(
        model,
        (d.kind == K::Pump).then_some(d.pump_reversed),
        Leads::default(),
        v5,
        Some((d, Instruments::read(d))),
    )
    .unwrap()
}
fn text(out: &Visual, role: Role) -> &str {
    &out.labels.iter().find(|l| l.role == role).unwrap().text
}
fn check(out: &Visual) {
    for p in &out.parts {
        assert!(p.offset.is_finite() && p.basis.determinant() > 0.);
        assert!((p.normal_matrix.transpose() * p.basis).abs_diff_eq(Mat3::IDENTITY, 0.001));
        assert!(p.color.into_iter().all(|c| (0. ..=1.).contains(&c)));
        assert_eq!(p.color[3], 1.);
    }
    for l in &out.labels {
        assert!(l.offset.is_finite() && l.basis.determinant() > 0.999);
        assert_eq!(l.basis.y_axis, Vec3::Y);
        assert!(l.height > 0. && l.max_width == 0.31);
    }
}

#[test]
fn all_tags_and_live_telemetry() -> Result<()> {
    let lib = Library::load()?;
    for (kind, name, count) in [
        (K::Tank, "常压罐", 5),
        (K::Vessel, "密闭罐", 5),
        (K::Pump, "输送泵", 3),
        (K::Valve, "调节阀", 3),
        (K::HeatExchanger, "双流换热器", 1),
        (K::Column, "规划塔", 1),
        (K::RefluxColumn, "规划回流塔", 1),
        (K::Condenser, "冷凝器", 1),
        (K::Reboiler, "再沸器", 1),
    ] {
        let mut d = record(kind);
        let m = build(&lib, &Shape::from_device(&d)?)?;
        let off = show(&m, &d, false);
        assert!(off.labels.is_empty() && off.parts.iter().all(|p| p.group == Group::Arrow));
        let missing = show(&m, &d, true);
        assert_eq!(missing.labels.len(), count);
        assert!(text(&missing, Role::Tag).ends_with(&format!("{name}  #17")));
        check(&missing);
        d.reading = Some(sample());
        let live = show(&m, &d, true);
        check(&live);
        if count == 1 {
            continue;
        }
        let role = if count == 5 {
            Role::Quantity
        } else {
            Role::Flow
        };
        assert!(
            text(&missing, role).contains("无读数"),
            "Missing unavailable reading"
        );
        if count == 5 {
            assert!(text(&live, role) == "液量  25.0%", "Wrong fill level");
            assert!(
                text(&live, Role::Range) == "显示 0–200 kPa",
                "Wrong gauge range"
            );
            assert_eq!(live.parts.len(), 6);
            d.reading.as_mut().unwrap().volume_m3 = 0.000001;
            let tiny = show(&m, &d, true);
            if kind == K::Tank {
                assert!(text(&tiny, Role::Volume).starts_with("0.001 L"));
            }
            check(&tiny);
        } else {
            assert_eq!(text(&live, role), "-2.000 L/s");
            assert!(
                text(&live, Role::Control)
                    == if kind == K::Pump {
                        "已启用"
                    } else {
                        "开度  25.0%"
                    },
                "Wrong control state"
            );
            d.reading.as_mut().unwrap().flow_m3_s = -1e-10;
            assert_eq!(text(&show(&m, &d, true), role), "−<0.0005 L/s");
            d.reading.as_mut().unwrap().flow_m3_s = 0.;
            assert!(
                text(&show(&m, &d, true), role) == "无流量",
                "Expected no flow"
            );
        }
        for (status, msg) in [("暂停维护", "已暂停"), ("unknown", "无读数")] {
            d.reading.as_mut().unwrap().status = status.into();
            let out = show(&m, &d, true);
            assert!(text(&out, role).contains(msg));
            if count == 5 {
                assert_eq!(text(&out, Role::Range), "");
                assert_eq!(text(&out, Role::Volume), "");
                assert_eq!(out.parts.len(), 4);
            }
        }
    }
    Ok(())
}

#[test]
fn discharge_and_preview() -> Result<()> {
    let lib = Library::load()?;
    for (axis, dir) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
        let mut d = record(K::Pump);
        d.axis = axis as u8;
        let m = build(&lib, &Shape::from_device(&d)?)?;
        for reverse in [false, true] {
            d.pump_reversed = reverse;
            let forward = if reverse { -dir } else { dir };
            let out = show(&m, &d, false);
            check(&out);
            assert_eq!(out.parts.len(), 72);
            for bands in out.parts.as_chunks::<9>().0 {
                let along = |p: &Part, t: f32| {
                    (p.offset - Vec3::splat(0.5) + p.basis.x_axis * t).dot(forward)
                };
                assert!(along(&bands[4], 0.5) > 0.19 && along(&bands[4], -0.5) < -0.18);
                assert!(along(&bands[0], -0.5) > 0.);
                assert!(bands[..5]
                    .windows(2)
                    .all(|w| along(&w[0], 0.5) < along(&w[1], 0.5)));
            }
            let ghost = project(
                &m,
                Some(reverse),
                Leads {
                    faces: 1,
                    clearance: 0,
                },
                true,
                None,
            )?;
            assert!(ghost.labels.is_empty());
            assert_eq!(ghost.parts.len(), 77);
            let simple = project(
                &m,
                Some(reverse),
                Leads {
                    faces: 1,
                    clearance: 1,
                },
                false,
                None,
            )?;
            assert_eq!(simple.parts, ghost.parts);
            assert_eq!(&simple.parts[..72], out.parts.as_slice());
            check(&ghost);
        }
    }
    Ok(())
}

#[test]
fn cable_faces_and_panel_gap() -> Result<()> {
    let lib = Library::load()?;
    let m = build(&lib, &Shape::from_device(&record(K::Cable))?)?;
    for faces in 0u8..64 {
        let leads = Leads {
            faces,
            clearance: 0b100010,
        };
        for v5 in [true, false] {
            let out = project(&m, None, leads, v5, None)?;
            let cable = record(K::Cable);
            let installed = project(
                &m,
                None,
                leads,
                v5,
                Some((&cable, Instruments::read(&cable))),
            )?;
            assert_eq!(out.parts, installed.parts);
            check(&out);
            let mut parts = out.parts.as_slice();
            for (i, axis) in WIRE_DIRECTIONS.into_iter().enumerate() {
                if faces & (1 << i) == 0 {
                    continue;
                }
                let bent = v5 && leads.clearance & (1 << i) != 0;
                let (run, rest) = parts.split_at(if bent { 6 } else { 5 });
                parts = rest;
                let center = m.junction.unwrap();
                if bent {
                    let line = &run[3];
                    assert!((line.offset - center).dot(axis) > 0.65);
                    assert!(line.offset.y + line.basis.x_axis.length() < 0.39);
                    assert!((line.offset + line.basis.y_axis * 0.5 - center).dot(axis) > 0.85);
                    assert!(run[2].basis.y_axis.y < -0.19);
                } else {
                    assert_eq!(run[0].offset, center + axis * 0.5);
                    assert_eq!(run[0].basis.y_axis, axis * 0.76);
                }
            }
            assert!(parts.is_empty());
        }
    }
    Ok(())
}

#[test]
fn anchors_are_world_space_and_optional() -> Result<()> {
    let mut t = Trail {
        start: None,
        target: None,
        segments: vec![],
        valid: false,
        can_submit: false,
        revision: 1,
    };
    assert!(markers(&t)?.is_empty());
    for n in WIRE_DIRECTIONS {
        let a = Anchor {
            key: PipeAnchor {
                id: 1,
                revision: 2,
                port: 0,
            },
            position: [-7., 2., 12.],
            normal: n.as_ivec3().to_array(),
        };
        t.start = Some(a);
        t.target = None;
        assert_eq!(markers(&t)?.len(), 4);
        t.target = Some(a);
        let parts = markers(&t)?;
        assert_eq!(parts.len(), 28);
        for p in parts {
            assert!((p.offset - Vec3::from_array(a.position)).dot(n).abs() < 1e-5);
            assert!(p.basis.z_axis.dot(n) > 0.);
        }
    }
    t.start.as_mut().unwrap().position[0] = f32::NAN;
    assert!(markers(&t).is_err());
    Ok(())
}
