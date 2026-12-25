//! Compare geometry, grip and drops with item_visual_v6.gd without camera, animation or pixel readback.
use super::*;
use exa_protocol::ItemKind;
use std::ptr;

fn model(id: &str) -> &'static Model {
    item(id).unwrap()
}

fn near(got: Vec3, want: Vec3) {
    assert!(got.abs_diff_eq(want, 0.00001), "{got:?} != {want:?}");
}

fn validate(m: &Model) {
    assert!((3..=2400).contains(&m.indices.len()), "{:?}", m.key);
    assert!(m.indices.len().is_multiple_of(3));
    let mut used = vec![false; m.vertices.len()];
    for v in &m.vertices {
        let p = Vec3::from(v.position);
        assert!(p.is_finite() && p.cmpge(m.bounds.min).all() && p.cmple(m.bounds.max).all());
        assert!(Vec3::from(v.normal).is_normalized());
        assert!(v.uv.into_iter().all(f32::is_finite));
        for c in v.srgb.into_iter().chain(v.linear_rgb()) {
            assert!((0.0..=1.).contains(&c));
        }
    }
    for tri in m.indices.as_chunks::<3>().0 {
        let vertices = tri.map(|index| {
            used[index as usize] = true;
            m.vertices[index as usize]
        });
        let [a, b, c] = vertices.map(|v| Vec3::from(v.position));
        let normal = (b - a).cross(c - a);
        assert!(
            normal.length_squared() > 1e-16,
            "{:?} degenerate face",
            m.key
        );
        for v in vertices {
            assert!(
                normal.dot(v.normal.into()) > 0.,
                "{:?} reversed face",
                m.key
            );
        }
    }
    assert!(used.into_iter().all(|x| x));
    for c in [m.material.metallic, m.material.roughness] {
        assert!((0.0..=1.).contains(&c));
    }
}

#[test]
fn registered_items_have_distinct_bounded_meshes_and_two_finishes() {
    // Share the offline catalogue with Ground tests to avoid duplicating the ID list.
    let mut session = exa_client::session::Session::default();
    session.load_demo();
    let registry = session.model.item_registry.as_ref().unwrap();
    let mut counts = [0; 4];
    let mut seen: Vec<&Model> = vec![model("unknown")];
    for d in registry.iter() {
        let id = d.id.as_str();
        let m = model(id);
        let Key::Item(key) = m.key else {
            panic!("missing {id}")
        };
        assert_eq!(key, id);
        validate(m);
        for other in &seen {
            assert!(
                m.vertices != other.vertices || m.indices != other.indices,
                "{id} duplicates {:?}",
                other.key
            );
            if id.starts_with("exa:vehicle/")
                || matches!(other.key, Key::Item(k) if k.starts_with("exa:vehicle/"))
            {
                assert!(m
                    .vertices
                    .iter()
                    .map(|v| v.position)
                    .ne(other.vertices.iter().map(|v| v.position)));
            }
        }
        seen.push(m);
        counts[match d.kind {
            ItemKind::Block(_) => 0,
            ItemKind::Equipment(_) => 1,
            ItemKind::Supply => 2,
            ItemKind::Tool => 3,
        }] += 1;
        let metal = matches!(d.kind, ItemKind::Equipment(_))
            || matches!(
                id,
                "exa:crowbar" | "exa:craft/scrap" | "exa:vehicle/axle" | "exa:vehicle/engine"
            );
        assert_eq!(m.material, if metal { METAL } else { MATTE }, "{id}");
        let size = m.bounds.max - m.bounds.min;
        assert!((size.max_element() - 1.).abs() < 1e-5);
        if id.starts_with("exa:vehicle/") {
            assert!(size.min_element() > 0.15);
        }
        assert_eq!(m.grip.is_some(), matches!(d.kind, ItemKind::Tool));
        if m.grip.is_none() {
            near(m.center, Vec3::ZERO);
        }
        assert!(ptr::eq(m, held(id, true).unwrap()));
        assert!(ptr::eq(m, ground(id, true).unwrap()));
        check_transforms(m);
    }
    assert_eq!(counts, [31, 16, 13, 3]);
    assert_eq!(seen.len(), 64);
}

fn check_transforms(m: &Model) {
    for detailed in [false, true] {
        let wrist = m.wrist(detailed).unwrap();
        assert!(wrist.is_finite() && wrist.determinant() > 0.);
        if let Some(grip) = m.grip {
            near(
                wrist.transform_point3(grip),
                if detailed {
                    vec3(-0.055, 0.03, 0.015)
                } else {
                    Vec3::ZERO
                },
            );
        } else {
            let bottom = wrist.transform_point3(m.bounds.min).y;
            assert!((bottom - if detailed { 0.035 } else { 0.02 }).abs() < 0.00001);
        }
    }
    let at = vec3(-42., 16., 23.);
    let start = m.world(at.into(), 0.);
    let after = m.world(at.into(), 0.5);
    assert_ne!(start.x_axis, after.x_axis);
    assert_ne!(start.w_axis.y, after.w_axis.y);
    assert_eq!(m.world(at.into(), 0.5), after);
    near(
        after.transform_vector3(Vec3::X),
        0.38 * vec3(0.325_f32.cos(), 0., -0.325_f32.sin()),
    );
    for time in [0., 0.5, std::f64::consts::FRAC_PI_2 / 0.65, 10_000.] {
        let world = m.world(at.into(), time);
        let y = 0.28 + 0.028 * (3. * 0.65 * time).sin() as f32;
        near(world.transform_point3(m.center), at + Vec3::Y * y);
        assert!(world.transform_point3(m.bounds.min).y > at.y);
    }
    assert_eq!(m.ground_local(f64::NAN), m.ground_local(0.));
}

#[test]
fn tools_keep_their_handle_origin_and_working_end() {
    for (id, simple, detailed) in [
        ("exa:crowbar", 3.65, 3.65),
        ("exa:craft/stone_knife", 2.24, 2.24),
        ("exa:craft/stone_hammer", 2.35, 2.65),
    ] {
        let m = model(id);
        assert_eq!(m.grip, Some(Vec3::ZERO));
        assert!(m.bounds.min.cmplt(Vec3::ZERO).all() && m.bounds.max.cmpgt(Vec3::ZERO).all());
        assert!(m.bounds.max.y > 0.7 && m.center.y > 0.2);
        for (detail, scale) in [(false, simple), (true, detailed)] {
            let axis = m.wrist(detail).unwrap().transform_vector3(Vec3::Y);
            assert!((axis.length() - scale).abs() < 1e-5 && axis.z < 0.);
        }
    }
    let bar = model("exa:crowbar");
    assert!(bar.bounds.min.z < -0.14 && bar.bounds.max.z < 0.05);
    assert!(bar
        .vertices
        .iter()
        .any(|v| v.position[1] > 0.5 && v.position[2] < -0.15));
    let knife = model("exa:craft/stone_knife").bounds;
    let hammer = model("exa:craft/stone_hammer").bounds;
    assert!(knife.max.x - knife.min.x < 0.25);
    assert!(hammer.max.x - hammer.min.x > 0.45);
}

// Check part counts per construction so a colour change alone cannot satisfy catalogue tests.
#[test]
fn profiles_preserve_parts_and_openings() {
    for (id, boxes, tubes, facets) in [
        ("furniture/bed", 5, 0, 0),
        ("furniture/chair", 6, 0, 0),
        ("furniture/table", 3, 0, 0),
        ("furniture/cabinet", 5, 0, 0),
        ("furniture/medical_cabinet", 3, 0, 0),
        ("furniture/toolbox", 6, 0, 0),
        ("furniture/shelf", 6, 0, 0),
        ("vehicle/frame", 14, 4, 0),
        ("vehicle/axle", 0, 11, 0),
        ("vehicle/engine", 9, 7, 0),
        ("vehicle/cargo_box", 21, 4, 0),
        ("vehicle/seat", 14, 2, 0),
        ("crowbar", 4, 12, 0),
        ("craft/stone_knife", 0, 5, 16),
        ("craft/stone_hammer", 0, 7, 48),
        ("craft/scrap", 5, 2, 0),
        ("craft/cloth", 13, 3, 0),
        ("supplies", 10, 0, 0),
        ("field_supplies", 11, 0, 0),
        ("berries", 2, 6, 0),
        ("drinking_water", 0, 4, 0),
        ("ration", 5, 0, 0),
        ("bandage", 5, 0, 0),
        ("utility/generator", 16, 3, 0),
        ("utility/cable", 2, 4, 3 * 16 * 6 * 2),
        ("utility/purifier", 4, 11, 0),
        ("utility/intake", 15, 9, 0),
        ("column", 0, 5, 0),
        ("reflux_column", 0, 8, 0),
        ("tank", 2, 3, 0),
        ("vessel", 0, 8, 0),
        ("pipe", 0, 3, 0),
        ("tee", 0, 5, 0),
        ("valve", 0, 7, 0),
        ("pump", 1, 6, 0),
        ("pipe_rack", 7, 0, 0),
        ("heat_exchanger", 8, 2, 0),
        ("condenser", 2, 6, 0),
        ("reboiler", 2, 6, 0),
    ] {
        let m = model(&format!("exa:{id}"));
        assert_eq!(
            m.indices.len(),
            36 * boxes + 120 * tubes + 3 * facets,
            "{id}"
        );
    }
    for (id, size) in [
        ("exa:furniture/bed", vec3(30., 20., 9.8)),
        ("exa:furniture/table", vec3(28., 22., 9.4)),
        ("exa:furniture/chair", vec3(22., 29., 10.)),
        ("exa:furniture/cabinet", vec3(28., 26., 9.8)),
        ("exa:furniture/medical_cabinet", vec3(22., 28., 9.4)),
        ("exa:furniture/shelf", vec3(28., 28., 10.)),
        ("exa:furniture/toolbox", vec3(30., 22., 10.)),
        ("exa:utility/cable", vec3(36., 24., 13.)),
        ("exa:utility/generator", vec3(34., 23.5, 19.2)),
        (
            "exa:vehicle/frame",
            vec3(
                34.,
                5.5 * 0.62_f32.cos() + 22.5 * 0.62_f32.sin(),
                5.5 * 0.62_f32.sin() + 22.5 * 0.62_f32.cos(),
            ),
        ),
    ] {
        let b = model(id).bounds;
        near(b.max - b.min, size / size.max_element());
    }
}

#[test]
fn tiles_have_upright_grain_minerals_and_gravel_steps() {
    let gravel = model("exa:gravel");
    for (id, z) in [("exa:road/step", 0.5), ("exa:road/landing", 1.)] {
        let road = model(id);
        near(road.bounds.max - road.bounds.min, vec3(1., 0.5, z));
        assert_eq!(road.indices.len(), 6 * 8 * 8 * 6);
        for (a, b) in road.vertices.iter().zip(&gravel.vertices) {
            assert_eq!(a.srgb, b.srgb);
        }
    }
    for (id, vein) in [
        ("exa:coal_ore", 0x262830),
        ("exa:iron_ore", 0xf3ae75),
        ("exa:copper_ore", 0x58ebbc),
    ] {
        near(
            Vec3::from(model(id).vertices[0].srgb),
            geometry::rgb(vein) * 0.84,
        );
    }
    for (face, n) in geometry::FACES.into_iter().enumerate() {
        let start = face * 8 * 8 * 4;
        let grass = &model("exa:grass").vertices;
        let dirt = &model("exa:dirt").vertices;
        assert_eq!(grass[start].normal, n.to_array());
        assert_eq!(grass[start].srgb == dirt[start].srgb, n.y <= 0.);
        assert_eq!(
            grass[start + 7 * 8 * 4].srgb == dirt[start + 7 * 8 * 4].srgb,
            n.y < 0.
        );
        assert_eq!(
            model("exa:wood").vertices[start].srgb == model("exa:birch_wood").vertices[start].srgb,
            n.y != 0.
        );
    }
}

#[test]
fn srgb_is_decoded_once_with_a_linear_toe() {
    let mut v = model("exa:grass").vertices[0];
    v.srgb = [0.04, 0.5, 1.];
    near(v.linear_rgb().into(), vec3(0.04 / 12.92, 0.21404114, 1.));
    assert_eq!((METAL.metallic, METAL.roughness), (0.46, 0.36));
    assert_eq!((MATTE.metallic, MATTE.roughness), (0., 0.84));
}

#[test]
fn empty_legacy_and_future_ids_never_allocate_per_instance_meshes() {
    assert!(item("").is_none() && ground("", true).is_none() && held("", true).is_none());
    let fallback = model("unknown");
    assert_eq!(fallback.key, Key::Unknown);
    validate(fallback);
    assert_eq!(fallback.indices.len(), 108);
    for id in [
        "legacy:exa:pipe",
        "管道",
        "exa:air",
        "exa:water",
        "exa:Stone",
        " exa:grass",
    ] {
        assert!(ptr::eq(fallback, model(id)));
    }
    for i in 0..256 {
        assert!(ptr::eq(fallback, model(&format!("future:{i}"))));
    }
}

#[test]
fn ground_switches_layout_without_multiplying_meshes_or_moving_bags() {
    use crate::ground::Ground;
    use exa_native_client::{Flow, Frame, Host};
    use exa_protocol::{frontier::ground::MAX_ITEMS, GroundItem3d, RemainsView, SurvivalSnapshot};

    // Extend a roaming frame in memory and check the three renderer inputs without networking.
    let host = Host::default();
    let mut session = exa_client::session::Session::default();
    session.load_demo();
    let w = &mut session.model;
    let position = [-12., 5., 8.];
    w.survival = Some(Box::new(SurvivalSnapshot {
        life: Default::default(),
        death_cause: None,
        craft: None,
        utility: None,
        needs: Default::default(),
        remains: vec![RemainsView {
            id: 1,
            position,
            stacks: 2,
            reachable: false,
        }],
    }));
    let mut cache = Ground::default();
    let one = model("exa:crowbar");
    for n in [1, MAX_ITEMS, 1] {
        w.items = (1..=n)
            .map(|i| GroundItem3d {
                id: i as u32,
                position,
                item_id: "exa:crowbar".into(),
                instance: None,
            })
            .collect();
        cache.update(
            &Frame {
                world: w,
                flow: Flow::World,
                demo: true,
                ..host.frame()
            }
            .render(),
        );
        assert_eq!(cache.len(), n);
        let world = one.world(position, 0.5);
        if n == 1 {
            let (kind, row) = &cache.singles()[0];
            let mesh = ground(kind, true).unwrap();
            assert!(ptr::eq(mesh, one));
            assert_eq!(mesh.world(row.position, 0.5), world);
        } else {
            assert_eq!(cache.batches().count(), 1);
            let batch = cache.batches().next().unwrap();
            let mesh = ground(&batch.kind, true).unwrap();
            assert!(ptr::eq(mesh, one));
            let local = mesh.ground_local(0.5);
            assert_eq!(batch.instances.len(), MAX_ITEMS);
            for row in &batch.instances {
                assert_eq!(Mat4::from_translation(row.position.into()) * local, world);
            }
        }
        assert_eq!(
            remains().world(cache.remains()[0].position, 0.5),
            Mat4::from_translation(position.into())
        );
    }
}

#[test]
fn old_drop_and_public_bag_keep_world_scale_and_orientation() {
    let old = ground("exa:stone", false).unwrap();
    let bag = remains();
    for m in [old, bag] {
        validate(m);
        assert!(m.wrist(true).is_none());
        for t in [0., 0.3, 9.] {
            let at = vec3(7., 4., -5.);
            assert_eq!(m.world(at.into(), t), Mat4::from_translation(at));
        }
    }
    assert!(held("exa:crowbar", false).is_none());
    assert!(ptr::eq(old, ground("future:x", false).unwrap()));
    assert_eq!(old.key, Key::Legacy);
    assert_eq!(old.indices.len(), 72);
    near(old.bounds.min, vec3(-0.19, 0.04, -0.16));
    near(old.bounds.max, vec3(0.19, 0.44, 0.16));
    assert!(old.vertices[..36]
        .iter()
        .all(|v| v.pattern == 1 && v.srgb == [0.74, 0.59, 0.32]));
    assert!(old.vertices[36..]
        .iter()
        .all(|v| v.pattern == 0 && v.srgb == [0.40, 0.32, 0.22]));
    assert_eq!(bag.key, Key::Remains);
    assert_eq!(bag.indices.len(), 7 * 36);
    near(bag.bounds.min, vec3(-0.27, 0.005, -0.2));
    near(bag.bounds.max, vec3(0.27, 0.395, 0.2));
    assert!(
        REMAINS_LABEL.text == "公共遗物包",
        "Wrong public relic label"
    );
    assert_eq!(REMAINS_LABEL.visibility_end, 7.);
    near(REMAINS_LABEL.anchor, vec3(0., 0.62, 0.));
}
