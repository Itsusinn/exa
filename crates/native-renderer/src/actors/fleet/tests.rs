use super::render::Finish;
use super::*;
#[cfg(feature = "gpu")]
use exa_native_client::Frame;
use exa_protocol::{frontier::PublicScene, vehicle::VehicleTarget};
use glam::{vec3, Mat4};
use std::collections::BTreeMap;

#[cfg(feature = "gpu")]
mod hardware;

#[test]
fn fleet_culls_before_rigging_and_retires_unseen_rows() {
    use super::super::Source;
    let mut scene = Actors::new(true, true);
    let source = Source {
        generation: 1,
        connection: Some(2),
        player: 7,
        life: None,
    };
    scene.begin(source);
    for id in 1..=4096 {
        let mut car = state(0);
        car.anchor.z = 3. * id as f32;
        scene.place(id, car);
    }
    let mut visible = state(1);
    visible.anchor.z = -32.;
    scene.place(4097, visible);
    scene.finish();
    let p = crate::Projection::new(
        exa_native_client::controller::Camera {
            eye: [0., 1., 0.],
            view: exa_native_client::input::View { yaw: 0., pitch: 0. },
            fov_degrees: 75.,
        },
        [1280, 800],
    )
    .unwrap();
    assert_eq!(scene.vehicle_count(), 4097);
    let mut keys = Vec::new();
    let stats = scene.visit_fleet(p.eye, |b| p.intersects(b), |key, _| keys.push(key));
    assert_eq!(
        (stats.vehicles, stats.occupied, stats.riders, stats.parts),
        (1, 1, 1, 26)
    );
    assert_eq!(keys.len(), 26);
    assert!(keys.contains(&Key::Driver(1)));
    scene.begin(source);
    scene.finish();
    assert_eq!(scene.vehicle_count(), 0);
    assert_eq!(
        scene.visit_fleet(p.eye, |b| p.intersects(b), |_, _| unreachable!()),
        FleetDraws::default()
    );
}

#[test]
fn gaze_wrap_limits_and_seat_visibility() {
    let mut s = state(1);
    s.yaw = PI - 0.1;
    s.driver = Some(Driver {
        player_id: 1,
        yaw: -PI + 0.1,
        pitch: 1.3,
    });
    let cart = Cart::new(s, true);
    let parts = |viewer| {
        let mut all = Vec::new();
        cart.visit(Vec3::ZERO, viewer, &mut |k, m| all.push((k, m)));
        all
    };
    let local = parts(1);
    assert_eq!(local.len(), 13);
    assert!(local.iter().all(|(key, _)| !matches!(key, Key::Driver(_))));
    let remote = parts(2);
    assert_eq!(remote.len(), 26);
    let head = remote.iter().find(|(k, _)| *k == Key::Driver(1)).unwrap().1;
    assert!(head.z_axis.abs_diff_eq(
        (Mat4::from_rotation_y(-s.yaw - 0.2) * Mat4::from_rotation_x(0.24)).z_axis,
        1e-5
    ));
    let rear = rider::pose(
        Driver {
            player_id: 1,
            yaw: PI,
            pitch: 0.,
        },
        0.,
        [
            -render::THROW + render::SPINDLE,
            render::THROW + render::SPINDLE,
        ],
    );
    assert!(rear[1].x_axis.abs_diff_eq(Mat4::IDENTITY.x_axis, 1e-5));
}

#[cfg(feature = "gpu")]
#[test]
fn published_seats_replace_walkers_and_use_local_camera_interpolation() {
    use crate::ground::fixture::{World, BODY};
    let mut world = World::new(34, 7);
    let mut mine = row(7);
    mine.anchor = [BODY[0], BODY[1] - 0.30, BODY[2]];
    let mut other = row(8);
    other.target.id = 2;
    other.anchor = [7., 3.7, 5.];
    world.peers.push(exa_protocol::Actor3d {
        id: 8,
        kind: 0,
        position: [7., 4., 5.],
        yaw: 0.,
        hp: 100,
        max_hp: 100,
    });
    world.scene = PublicScene::new(vec![mine, other], vec![]).unwrap();
    world.inline(&[]);
    assert!(world.model.online().unwrap().prediction().is_some());
    let mut actors = Actors::new(true, true);
    let mut frame = world.frame();
    frame.render_position = [BODY[0], BODY[1], BODY[2] - 0.1];
    actors.update(&frame.render(), BODY, 0.05);
    assert_eq!(actors.vehicle_count(), 2);
    assert_eq!(actors.counts().total(), 0);
    assert!(actors.fleet[&1]
        .state
        .anchor
        .abs_diff_eq(Vec3::from(mine.anchor) - 0.1 * Vec3::Z, 1e-5));
    assert_eq!(actors.fleet[&2].state.anchor, Vec3::from(other.anchor));
    // Only the peer dismounts. A local dismount requires a matching receipt.
    world.scene = PublicScene::new(vec![mine], vec![]).unwrap();
    world.inline(&[]);
    actors.update(&world.frame().render(), BODY, 0.05);
    assert_eq!(actors.vehicle_count(), 1);
    assert_eq!(actors.counts().players, 1);
    actors.update(
        &Frame {
            connected: false,
            ..world.frame()
        }
        .render(),
        BODY,
        0.05,
    );
    assert_eq!(actors.vehicle_count(), 0);
    assert_eq!(actors.counts().total(), 0);
}

fn state(driver: u32) -> State {
    State {
        anchor: Vec3::ZERO,
        yaw: 0.,
        hp: [Some(100); 5],
        driver: (driver != 0).then_some(Driver {
            player_id: driver,
            yaw: 0.,
            pitch: 0.,
        }),
    }
}

fn row(driver: u32) -> VehicleSnapshot {
    let s = state(driver);
    VehicleSnapshot {
        target: VehicleTarget { id: 1, revision: 1 },
        anchor: [0.; 3],
        yaw: 0.,
        durability: s.hp,
        fuel_millijoules: 0,
        driver: s.driver,
        speed_mm_s: 0,
    }
}

#[test]
fn invalid_rows_are_rejected_before_display() {
    let mut car = row(1);
    assert!(PublicScene::new(vec![car], vec![]).is_ok());
    for i in 0..9 {
        car = row(1);
        match i {
            0 => car.target.id = 0,
            1 => car.durability[2] = None,
            2 => car.durability[0] = None,
            3 => car.durability[2] = Some(0),
            4 => car.durability[1] = Some(101),
            5 => car.yaw = f32::NAN,
            6 => car.anchor[1] = f32::INFINITY,
            7 => car.driver.as_mut().unwrap().pitch = 1.6,
            _ => car.driver.as_mut().unwrap().player_id = 0,
        }
        assert!(PublicScene::new(vec![car], vec![]).is_err());
    }
}

#[test]
fn all_slot_combinations_and_damage_stay_in_bounds() {
    let models = Key::catalog()
        .map(|k| (k, k.mesh()))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(models.len(), 36);
    for m in models.values() {
        assert!(!m.indices.is_empty() && m.indices.len().is_multiple_of(3));
        for tri in m.indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| m.vertices[usize::from(i)]);
            let origin = Vec3::from(a.position);
            let face = (Vec3::from(b.position) - origin)
                .cross(Vec3::from(c.position) - origin)
                .normalize();
            assert!(face.dot(a.normal.into()) > 0.95);
        }
    }
    for mask in 0..32 {
        for hp in [100, 85, 0] {
            let mut s = state(0);
            s.hp = std::array::from_fn(|i| (mask & (1 << i) != 0).then_some(hp));
            let mut triangles = 0;
            let mut parts = Vec::new();
            Cart::new(s, true).visit(Vec3::ZERO, 1, &mut |k, m| {
                let mesh = &models[&k];
                parts.push(k);
                triangles += mesh.indices.len() / 3;
                for v in &mesh.vertices {
                    let p = m.transform_point3(v.position.into());
                    assert!(
                        p.x.abs() <= 0.70001
                            && p.z.abs() <= 1.10001
                            && (-0.00001..=1.25001).contains(&p.y),
                        "{k:?} {p:?}"
                    );
                }
                let min = mesh.bounds().min.y + m.w_axis.y;
                match k {
                    Key::Stands => assert!(min.abs() < 1e-6),
                    Key::Wheel(_) => assert!(min.abs() < 0.002),
                    Key::Cargo(_) | Key::Seat(_) | Key::Engine(_) => {
                        assert!((min - 0.30).abs() < 1e-6)
                    }
                    _ => {}
                }
            });
            assert!(triangles < 9500);
            let wheels = parts.iter().filter(|p| matches!(p, Key::Wheel(_))).count();
            assert_eq!(wheels, (mask as u32 & 3).count_ones() as usize * 2);
            assert_eq!(
                parts.len(),
                3 + wheels + (mask as u32 >> 2).count_ones() as usize
            );
        }
    }
    for piece in [Key::Cargo, Key::Seat, Key::Wheel, Key::Engine] {
        let sound = &models[&piece(Finish::Sound)];
        let worn = &models[&piece(Finish::Worn)];
        assert_eq!(sound.indices, worn.indices);
        assert_ne!(sound.vertices[0].srgb, worn.vertices[0].srgb);
        assert_ne!(
            sound.indices.len(),
            models[&piece(Finish::Broken)].indices.len()
        );
    }
}

#[test]
fn signed_travel_axle_refit_driver_change_and_teleport() {
    let mut s = state(1);
    let mut c = Cart::new(s, true);
    s.anchor.z = -0.25;
    c.update(s, false);
    assert_eq!(c.wheels, [-1.; 2]);
    assert!((c.crank + 0.05 * TAU).abs() < 1e-6);
    s.anchor.y = 0.3;
    c.update(s, true);
    assert_eq!(c.wheels, [-1.; 2]);
    s.driver = state(2).driver;
    s.anchor.z += 0.125;
    c.update(s, true);
    assert_eq!(c.wheels, [-0.5; 2]);
    assert_eq!(c.crank, 0.);
    s.driver = None;
    s.hp[0] = None;
    c.update(s, true);
    s.hp[0] = Some(85);
    s.hp[1] = Some(0);
    c.update(s, true);
    assert_eq!(c.wheels, [0., -0.5]);
    s.anchor.z += 2.01;
    s.yaw = PI - 0.02;
    c.update(s, true);
    assert_eq!(c.wheels, [0.; 2]);
    s.yaw = -PI + 0.02;
    s.anchor.z += 0.25;
    c.update(s, true);
    assert!((c.wheels[0] + 1.).abs() < 1e-5);
}

#[test]
fn hands_and_feet_contact_over_one_revolution() {
    let mut s = state(2);
    let mut cart = Cart::new(s, true);
    let deck = Key::Frame.mesh().bounds().max.y;
    let engine = Key::Engine(Finish::Sound).mesh().bounds().max.z - 0.74;
    let shoe = rider::mesh(10).bounds();
    let crank = Key::Crank(Finish::Sound).mesh();
    let plate = Key::Pedal(Finish::Sound).mesh().bounds();
    for step in 0..=120 {
        s.anchor.z = -5. * step as f32 / 120.;
        cart.update(s, true);
        let mut joints = [Mat4::IDENTITY; rider::JOINTS];
        let mut feet = Vec::new();
        let mut shaft = Mat4::IDENTITY;
        cart.visit(s.anchor, 1, &mut |key, m| match key {
            Key::Pedal(_) => feet.push(m.w_axis.truncate()),
            Key::Driver(i) => joints[i] = m,
            Key::Crank(_) => shaft = m,
            _ => {}
        });
        assert_eq!(feet.len(), 2);
        assert!((feet[0] + feet[1]).abs_diff_eq(vec3(0., 0.84, -0.62), 1e-5));
        assert!(joints.iter().all(|m| (m.determinant() - 1.).abs() < 1e-5));
        for (i, side) in [-1., 1.].into_iter().enumerate() {
            let hand = joints[6 + i].transform_point3(Vec3::NEG_Y * 0.29);
            assert!(hand.abs_diff_eq(vec3(side * 0.26, 1.13, -0.42), 1e-5));
            let heel = joints[8 + i].transform_point3(Vec3::NEG_Y * 0.25);
            assert!(heel.abs_diff_eq(feet[i] + rider::ANKLE, 1e-5));
            assert!(joints[10 + i].abs_diff_eq(Mat4::from_translation(heel), 1e-5));
            let bottom = heel + shoe.min;
            let top = heel + shoe.max;
            assert!((bottom.y - feet[i].y - plate.max.y).abs() < 1e-5);
            assert!(bottom.y > deck && bottom.z > engine);
            for axis in [0, 2] {
                assert!(
                    bottom[axis] < feet[i][axis] + plate.min[axis]
                        && top[axis] > feet[i][axis] + plate.max[axis]
                );
            }
            for vertex in &crank.vertices {
                let p = shaft.transform_point3(vertex.position.into());
                if side * p.x >= 0.07 {
                    assert!(bottom.y > p.y);
                } else if side * p.x >= 0. {
                    assert!(bottom.x.abs().min(top.x.abs()) > p.x.abs());
                }
            }
        }
    }
}
