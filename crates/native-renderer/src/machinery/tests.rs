use super::*;
use exa_client::presentation::equipment_ports;
use exa_protocol::{ColumnDesign, TankSize};
use std::collections::HashSet;

fn device(kind: K) -> Equipment {
    Equipment {
        id: 0,
        revision: 0,
        kind,
        origin: [-4096, 12, 96],
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: kind.is_column().then(ColumnDesign::default),
        utility: kind.initial_utility(),
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: false,
        unit_enabled: false,
        opening: 1.0,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}

fn check(lib: &Library, d: &Equipment) -> Shape {
    let shape = Shape::from_device(d).unwrap();
    let model = build(lib, &shape).unwrap();
    let bounds = model.bounds;
    assert!(bounds.min.cmplt(bounds.max).all());
    assert_bounds(d, bounds);
    let world = Vec3::from_array(d.origin.map(|x| x as f32));
    let ports = equipment_ports(d);
    assert_eq!(ports.len(), shape.ports().len());
    let flanges: Vec<_> = model
        .instances
        .iter()
        .filter(|i| i.mesh == Mesh::Part("port_flange", 0))
        .collect();
    assert_eq!(flanges.len(), ports.len());
    for ((p, q), f) in shape.ports().iter().zip(ports).zip(flanges) {
        assert_eq!(p.position() + world, Vec3::from_array(q.position));
        assert_eq!((p.id, p.normal, p.circuit), (q.id, q.normal, q.circuit));
        assert_eq!(f.offset, p.position());
        assert_eq!(
            f.basis.x_axis,
            -Vec3::from_array(q.normal.map(|x| x as f32))
        );
    }
    if let Some(m) = &model.instrument {
        assert!(m.position.is_finite() && m.basis.determinant() > 0.999);
        assert_eq!(m.basis.y_axis, Y);
    }
    assert_eq!(
        model.instrument.is_some(),
        matches!(
            d.kind,
            K::Pump
                | K::Valve
                | K::Tank
                | K::Vessel
                | K::HeatExchanger
                | K::Condenser
                | K::Reboiler
                | K::Column
                | K::RefluxColumn
        )
    );
    assert_eq!(model.junction, (d.kind == K::Cable).then_some(C));
    if d.kind == K::Pump {
        assert_eq!(
            model.pump_basis.unwrap().x_axis,
            [X, Y, Z][usize::from(d.axis)]
        );
    }
    if d.kind.is_column() {
        let ring = model
            .instances
            .iter()
            .find(|i| i.mesh == Mesh::Part("shell_band", 0) && i.finish == Brass)
            .unwrap();
        assert!((ring.offset.y + 0.035 - shape.ports()[0].position().y).abs() < 1e-5);
    }
    // Check in model space to avoid losing precision at distant world coordinates.
    let mut local = d.clone();
    local.origin = [0; 3];
    let boxes = exa_client::presentation::equipment_collision_boxes(&local);
    let mut tris = 0;
    let mut accents = Vec::new();
    for i in &model.instances {
        if let Mesh::Part(name, index) = i.mesh {
            let source = &lib.get(name).unwrap().parts[index];
            match (name, i.finish) {
                ("pipe_shaft", paint) if !matches!(paint, Original(_)) => accents.push(paint),
                ("shell_band", Brass) if d.kind.is_column() => {}
                _ => assert_eq!(i.finish, Original(source.material)),
            }
        }
        let (verts, indices) = i.mesh.data(lib).unwrap();
        assert!(!verts.is_empty() && !indices.is_empty() && indices.len().is_multiple_of(3));
        tris += indices.len() / 3;
        assert!(i
            .finish
            .surface(lib)
            .unwrap()
            .color
            .iter()
            .all(|c| c.is_finite()));
        for vert in verts {
            let w = i.transform(vert);
            let p = Vec3::from_array(w.position);
            assert!(
                boxes.iter().any(|b| (0..3)
                    .all(|axis| p[axis] >= b.min[axis] - 1e-5 && p[axis] <= b.max[axis] + 1e-5)),
                "{:?} {:?} vertex {p:?} outside collision geometry",
                d.kind,
                i.mesh
            );
            assert!(p.is_finite() && p.cmpge(bounds.min).all() && p.cmple(bounds.max).all());
            assert!(Vec3::from_array(w.normal).is_normalized());
            let recovered = i.basis.transpose() * Vec3::from_array(w.normal);
            assert!(recovered.normalize().dot(Vec3::from_array(vert.normal)) > 0.9999);
            assert_eq!(w.uv, vert.uv);
        }
        for tri in indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|j| Vec3::from_array(verts[j as usize].position));
            let n = (b - a).cross(c - a);
            if !matches!(i.mesh, Mesh::Part(..)) {
                assert!(n.dot(Vec3::from_array(verts[tri[0] as usize].normal)) > 0.0);
            }
            // Preserve original sharp edges, degenerates and winding. Positive determinants cannot reverse facing.
            if n.length_squared() > 1e-14 {
                let actual = (i.basis * (b - a)).cross(i.basis * (c - a));
                assert!(actual.dot(i.normal_matrix * n) > 0.0);
            }
        }
    }
    let expected: &[Finish] = match d.kind {
        K::Tank | K::Vessel => &[Marine, Marine],
        K::Column => &[Brass, Marine, Warm],
        K::RefluxColumn => &[Brass, Marine, Warm, Cool, Warm],
        K::HeatExchanger => &[Warm, Warm, Cool, Cool],
        K::Condenser => &[Marine, Marine, Cool, Cool],
        K::Reboiler => &[Marine, Marine, Marine, Warm, Warm],
        K::Valve | K::Pump => &[Warm, Warm],
        _ => &[],
    };
    assert_eq!(accents, expected);
    if d.axis == 0 && d.pipe_ends.is_none() {
        println!(
            "{:?} {:?} instances {} triangles {tris} bounds {bounds:?}",
            d.kind,
            d.size(),
            model.instances.len()
        );
    }
    shape
}

fn assert_bounds(d: &Equipment, bounds: Bounds) {
    let tolerance = Vec3::splat(1e-5);
    let size = Vec3::from_array(d.size().map(|x| x as f32));
    assert!(bounds.min.cmpge(-tolerance).all());
    assert!(bounds.max.cmple(size + tolerance).all());
}

#[test]
fn all_vessel_sizes_and_feed_positions_have_distinct_models() {
    let lib = Library::load().unwrap();
    let mut keys = HashSet::new();
    let mut verify = |d: &Equipment| {
        let key = Shape::from_device(d).unwrap();
        let model = build(&lib, &key).unwrap();
        assert_bounds(d, model.bounds);
        assert!(keys.insert(key));
    };
    for diameter in 2..=6 {
        for kind in [K::Tank, K::Vessel] {
            let mut d = device(kind);
            for height in 3..=12 {
                d.tank_size = Some(TankSize { diameter, height });
                verify(&d);
            }
        }
        for kind in [K::Column, K::RefluxColumn] {
            let mut d = device(kind);
            for trays in 2..=12 {
                for feed in 1..=trays {
                    let design = d.column_design.as_mut().unwrap();
                    design.diameter = diameter;
                    design.spec.trays = trays;
                    design.spec.feed_tray = feed;
                    verify(&d);
                }
            }
        }
    }
    assert_eq!(keys.len(), 870);
}

#[test]
fn every_device_axis_and_fitting() {
    let lib = Library::load().unwrap();
    let mut keys = HashSet::new();
    assert_eq!(K::ALL.len(), 16);
    for kind in K::ALL {
        let mut d = device(kind);
        for axis in 0..kind.axis_count() {
            d.axis = axis;
            if kind == K::PipeRack && axis == 1 {
                assert!(Shape::from_device(&d).is_err());
                continue;
            }
            let key = check(&lib, &d);
            assert!(keys.insert(key.clone()));
            if kind == K::Pipe {
                d.pipe_ends = Some([2 * axis, 2 * axis + 1]);
                assert_eq!(key, Shape::from_device(&d).unwrap());
                d.pipe_ends = None;
            }
        }
        d.axis = kind.axis_count();
        assert!(Shape::from_device(&d).is_err());
    }
    let mut pipe = device(K::Pipe);
    let mut fittings = HashSet::new();
    for a in 0..6 {
        for b in a + 1..6 {
            pipe.pipe_ends = Some([a, b]);
            assert!(fittings.insert(check(&lib, &pipe)));
        }
    }
    assert_eq!(fittings.len(), 15);
}

#[test]
fn every_local_port_matches_the_world_query_at_the_footprint_corner() {
    for kind in K::ALL {
        let mut d = device(kind);
        for axis in 0..kind.axis_count() {
            d.axis = axis;
            d.origin = [0; 3];
            let expected = equipment_ports(&d);
            d.origin = [i32::MAX, 127, i32::MIN];
            assert_eq!(local_equipment_ports(&d), expected, "{kind:?} axis {axis}");
        }
    }
}

#[test]
fn dimensions_feed_and_cache_identity() {
    let lib = Library::load().unwrap();
    let mut keys = HashSet::new();
    for kind in [K::Tank, K::Vessel] {
        let mut d = device(kind);
        let default = Shape::from_device(&d).unwrap();
        d.tank_size = Some(TankSize::default());
        assert_eq!(default, Shape::from_device(&d).unwrap());
        for (diameter, height) in [(2, 3), (3, 3), (3, 12), (6, 12)] {
            d.tank_size = Some(TankSize { diameter, height });
            assert!(keys.insert(check(&lib, &d)));
        }
    }
    for kind in [K::Column, K::RefluxColumn] {
        for diameter in [2, 6] {
            for trays in [2, 12] {
                for feed in [1, trays] {
                    let mut d = device(kind);
                    let design = d.column_design.as_mut().unwrap();
                    design.diameter = diameter;
                    design.spec.trays = trays;
                    design.spec.feed_tray = feed;
                    assert!(keys.insert(check(&lib, &d)));
                    d.column_design.as_mut().unwrap().spec.pressure_pa = 500_000.0;
                    d.id = 8;
                    d.revision = 9;
                    d.origin = [i32::MAX, 20, i32::MIN];
                    assert!(keys.contains(&Shape::from_device(&d).unwrap()));
                }
            }
        }
    }
    let mut d = device(K::Pump);
    let key = Shape::from_device(&d).unwrap();
    d.enabled = true;
    d.pump_reversed = true;
    d.opening = 0.1;
    d.internal_energy_j = 24.0;
    d.contents.push(exa_protocol::MaterialAmount {
        material: "water".into(),
        moles: 1.0,
    });
    assert_eq!(key, Shape::from_device(&d).unwrap());
}

#[test]
fn rejects_invalid_geometry() {
    let mut d = device(K::Pipe);
    for ends in [[1, 1], [2, 0], [1, 6]] {
        d.pipe_ends = Some(ends);
        assert!(Shape::from_device(&d).is_err());
    }
    d.kind = K::Tank;
    d.pipe_ends = Some([0, 1]);
    assert!(Shape::from_device(&d).is_err());
    d.pipe_ends = None;
    d.tank_size = Some(TankSize {
        diameter: 7,
        height: 3,
    });
    assert!(Shape::from_device(&d).is_err());
    let mut d = device(K::Column);
    for (trays, feed) in [(1, 1), (13, 2), (2, 0), (12, 13)] {
        let spec = &mut d.column_design.as_mut().unwrap().spec;
        spec.trays = trays;
        spec.feed_tray = feed;
        assert!(Shape::from_device(&d).is_err());
    }
    d.column_design = None;
    assert!(Shape::from_device(&d).is_err());
    let lib = Library::load().unwrap();
    assert!(Mesh::Cylinder(255).data(&lib).is_err());
    assert!(Mesh::Part("absent", 0).data(&lib).is_err());
}
