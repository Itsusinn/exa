use super::*;
#[cfg(feature = "gpu")]
use exa_native_client::Frame;

#[cfg(feature = "gpu")]
mod hardware;

#[cfg(feature = "gpu")]
#[test]
fn publication_filters_local_and_invalidates_on_connection_change() {
    use crate::ground::fixture::World;
    let mut world = World::new(12, 7);
    world.inline(&[]);
    let mut actors = Actors::new(true, true);
    for (id, kind) in [(8, 0), (1_000_001, 1)] {
        let hp = if kind == 0 { 100 } else { 30 };
        world.model.actors.push(exa_protocol::Actor3d {
            id,
            kind,
            hp,
            max_hp: hp,
            position: [0., 0., -3.],
            yaw: 0.,
        });
    }
    actors.update(&world.frame().render(), [0.; 3], 0.1);
    assert_eq!(
        actors.counts(),
        Counts {
            players: 1,
            zombies: 1,
            ..Default::default()
        }
    );
    actors.update(
        &Frame {
            frontier_source: Some(13),
            ..world.frame()
        }
        .render(),
        [0.; 3],
        0.1,
    );
    assert!(!actors.published());
    assert_eq!(actors.counts().total(), 0);
    actors.update(&world.frame().render(), [0.; 3], 0.1);
    world.model.actors.truncate(1);
    actors.update(&world.frame().render(), [0.; 3], 0.1);
    assert!(actors.published());
    assert_eq!(actors.counts().total(), 0);
    actors.update(
        &Frame {
            connected: false,
            ..world.frame()
        }
        .render(),
        [0.; 3],
        0.1,
    );
    assert!(!actors.published());
}

#[test]
fn subtract_eye_before_composing_joint_offsets() {
    let pose = |offset| {
        let mut s = sample(Kind::Player);
        s.feet = vec3(offset, 1., -offset);
        let m = Motion::new(7, s, true);
        let mut out = [Mat4::IDENTITY; 10];
        m.pose(vec3(offset, 2., 4. - offset), true, &mut out);
        out
    };
    assert_eq!(pose(0.), pose(1_000_000.));
}

fn source() -> Source {
    Source {
        generation: 1,
        connection: Some(2),
        player: 7,
        life: None,
    }
}

fn camera() -> crate::Projection {
    crate::Projection::new(
        exa_native_client::controller::Camera {
            eye: [0., 1., 0.],
            view: exa_native_client::input::View { yaw: 0., pitch: 0. },
            fov_degrees: 75.,
        },
        [1280, 800],
    )
    .unwrap()
}

#[test]
fn same_numeric_id_in_two_namespaces_and_scope_retirement() {
    let mut actors = Actors::new(true, true);
    let p = camera();
    for step in 0..3 {
        actors.begin(Source {
            generation: if step < 2 { 1 } else { 2 },
            ..source()
        });
        let mut s = sample(Kind::Player);
        s.feet = vec3(0., 0., -3. - step as f32 * 0.2);
        actors.track(Identity::Actor(8), s, p.eye, 0.05);
        if step == 0 {
            s.kind = Kind::Crew;
            actors.track(Identity::Resident(8), s, p.eye, 0.05);
        }
        actors.finish();
        let mut n = 0;
        let stats = actors.visit(
            p.eye,
            |b| p.intersects(b),
            |rig, parts| {
                n += 1;
                assert_eq!(parts.len(), 10);
                assert!(matches!(rig, Rig::Worker | Rig::Mechanic));
            },
        );
        assert_eq!(stats.total(), n);
        assert_eq!(stats.residents, usize::from(step == 0));
        assert_eq!(actors.people[&Identity::Actor(8)].phase > 0., step == 1);
    }
    actors.clear();
    assert_eq!(actors.counts().total(), 0);
}

#[test]
fn cull_behind_camera_and_preserve_fallbacks() {
    let p = camera();
    for (v6, v11, expected) in [
        (true, true, Rig::Undead),
        (true, false, Rig::SimpleEnemy),
        (false, true, Rig::LegacyEnemy),
    ] {
        let mut scene = Actors::new(v6, v11);
        scene.begin(source());
        for (id, z) in [(8, -4.), (9, 12.), (10, -34.)] {
            let mut s = sample(Kind::Zombie);
            s.feet.z = z;
            scene.track(Identity::Actor(id), s, p.eye, 0.01);
        }
        scene.finish();
        let mut rigs = Vec::new();
        let stats = scene.visit(p.eye, |b| p.intersects(b), |r, _| rigs.push(r));
        assert_eq!(scene.counts().zombies, 3);
        assert_eq!(stats.zombies, 2);
        assert_eq!(stats.distant, usize::from(v6));
        assert!(rigs.contains(&expected));
        assert_eq!(rigs.contains(&Rig::FarEnemy), v6);
    }
}
use glam::{vec3, Mat4};

fn sample(kind: Kind) -> Sample {
    Sample {
        kind,
        feet: Vec3::ZERO,
        yaw: 0.,
        hp: 100,
        greeting: false,
    }
}

#[test]
fn joint_triangles_face_outward_and_share_a_rigid_pose() {
    for rig in Rig::ALL {
        for part in 0..rig.count() {
            let mesh = rig.mesh(part);
            assert!(!mesh.indices.is_empty());
            assert_eq!(mesh.indices.len() % 36, 0);
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = t.map(|idx| mesh.vertices[usize::from(idx)]);
                let p = Vec3::from(a.position);
                let normal = (Vec3::from(b.position) - p)
                    .cross(Vec3::from(c.position) - p)
                    .normalize();
                assert!(normal.abs_diff_eq(a.normal.into(), 1e-5));
                assert!(a.srgb.iter().all(|v| (0.0..=1.).contains(v)));
            }
        }
    }
}

#[test]
fn raised_sleeve_and_jacket_share_an_interior_point() {
    let contains = |mesh: &Mesh, p: Vec3| {
        mesh.vertices.as_chunks::<24>().0.iter().any(|cube| {
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = -lo;
            for v in cube {
                lo = lo.min(v.position.into());
                hi = hi.max(v.position.into());
            }
            p.cmpgt(lo).all() && p.cmplt(hi).all()
        })
    };
    for (kind, rig) in [(Kind::Aid, Rig::Medic), (Kind::Crew, Rig::Mechanic)] {
        let mut m = Motion::new(7, sample(kind), true);
        let jacket = rig.mesh(0);
        let sleeve = rig.mesh(3);
        for i in 0..=100 {
            m.wave = i as f32 * 0.01;
            let mut pose = [Mat4::IDENTITY; 10];
            m.pose(Vec3::ZERO, true, &mut pose);
            let p = vec3(0.31, 0.63, 0.);
            assert!(contains(&jacket, p));
            let local = pose[3].inverse() * pose[0];
            assert!(contains(&sleeve, local.transform_point3(p)));
        }
    }
}

#[test]
fn planted_sole_and_lift_follow_the_local_ground_plane() {
    let mut motion = Motion::new(7, sample(Kind::Player), true);
    motion.stride = 1.;
    let mut pose = [Mat4::IDENTITY; 10];
    let boot = Rig::Worker.mesh(8);
    for i in 0..120 {
        motion.phase = std::f32::consts::TAU * i as f32 / 120.;
        motion.pose(Vec3::ZERO, true, &mut pose);
        for (joint, sign) in [(8, 1.), (9, -1.)] {
            let low = boot
                .vertices
                .iter()
                .map(|v| pose[joint].transform_point3(v.position.into()).y)
                .fold(f32::INFINITY, f32::min);
            assert!((low - 0.078 * (motion.phase.cos() * sign).max(0.)).abs() < 1e-5);
        }
        for matrix in pose {
            assert!((matrix.determinant() - 1.).abs() < 1e-5);
        }
    }
}

#[test]
fn displacement_hurt_and_detail_transitions() {
    let mut s = sample(Kind::Zombie);
    let mut m = Motion::new(1, s, true);
    s.feet.y = 1.;
    m.advance(1, s, Vec3::ZERO, 0.1, true, true);
    assert_eq!(m.phase, 0.);
    s.feet.x = 0.35;
    s.hp -= 1;
    m.advance(1, s, Vec3::ZERO, 0.05, true, true);
    assert!(m.phase > 0. && m.hurt > 0.);
    for _ in 0..60 {
        m.advance(1, s, Vec3::ZERO, 0.02, true, true);
    }
    assert_eq!(m.hurt, 0.);
    assert!((m.phase - 0.35 * std::f32::consts::TAU / 1.65).abs() < 1e-5);
    s.feet.z = 2.;
    m.advance(1, s, Vec3::ZERO, 0.016, true, true);
    assert_eq!(m.phase, 0.);
    for (meters, far) in [(28., false), (29., true), (25., true), (24., false)] {
        m.advance(1, s, s.feet + Vec3::Z * meters, 0.1, true, true);
        assert_eq!(m.far, far);
    }
}

#[test]
fn resident_greets_once_and_never_walks_in_place() {
    let mut s = sample(Kind::Aid);
    s.greeting = true;
    let mut m = Motion::new(4, s, true);
    for _ in 0..6 {
        m.advance(4, s, Vec3::ZERO, 0.1, false, false);
    }
    assert!(m.wave > 0.95);
    for _ in 0..30 {
        m.advance(4, s, Vec3::ZERO, 0.1, false, false);
    }
    assert_eq!(m.wave, 0.);
    s.greeting = false;
    s.feet = vec3(0.2, 0., 0.);
    m.advance(4, s, Vec3::ZERO, 0.1, false, false);
    assert_eq!(m.phase, 0.);
    s.feet.z -= 0.1;
    m.advance(4, s, Vec3::ZERO, 0.1, false, false);
    assert!(m.phase > 0.);
    s.feet.z -= 0.5;
    m.advance(4, s, Vec3::ZERO, 0.1, false, false);
    assert_eq!(m.phase, 0.);
}
