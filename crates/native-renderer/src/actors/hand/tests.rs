use super::*;
use crate::{Bounds, NEAR};
#[cfg(feature = "gpu")]
use exa_native_client::Frame;
use exa_native_client::{controller::Camera, input::View};
use std::f32::consts::PI;

#[cfg(feature = "gpu")]
mod hardware;

fn camera(fov_degrees: f32) -> Camera {
    Camera {
        eye: [0.; 3],
        view: View { yaw: 0., pitch: 0. },
        fov_degrees,
    }
}

const ACTIONS: [Gesture; 4] = [
    Gesture::Melee,
    Gesture::Mine,
    Gesture::Place,
    Gesture::Pickup,
];

#[test]
fn grip_and_retrigger_preserve_the_wrist_socket() {
    let mut m = motion::Motion::default();
    m.step(0.09, Vec3::ZERO, true, false, Some(Gesture::Melee), true);
    let windup = m.joints(true);
    assert!(windup[0].w_axis.z > 0. && windup[0].y_axis.z > 0.);
    m.step(0., Vec3::ZERO, true, false, Some(Gesture::Mine), true);
    assert_eq!(windup, m.joints(true));
    m.step(0.16, Vec3::ZERO, true, false, None, true);
    let [w, s] = m.joints(true);
    assert!(w.w_axis.z < -1. && w.y_axis.z < 0.);
    assert!(w
        .transform_point3(HEEL)
        .abs_diff_eq(s.transform_point3(HEEL), 1e-6));
    for detailed in [true, false] {
        for g in ACTIONS {
            m.step(
                motion::duration(g) * 0.5,
                Vec3::ZERO,
                true,
                false,
                Some(g),
                detailed,
            );
            assert!(m.joints(detailed)[0].w_axis.z < -0.5);
            m.step(0.5, Vec3::ZERO, true, false, None, detailed);
            assert!(m.action.is_none());
            assert_eq!(m.joints(detailed), [Mat4::IDENTITY; 2]);
        }
    }
}

#[test]
fn fall_recovery_ignores_interrupted_flight() {
    let mut m = motion::Motion::default();
    m.step(0.05, Vec3::Y * 0.2, false, false, None, true);
    assert!(m.joints(true)[0].w_axis.y < 0.);
    m.step(0.1, Vec3::ZERO, true, false, None, true);
    assert!(m.joints(true)[0].w_axis.y < -0.15);
    let mut m = motion::Motion::default();
    m.step(0.01, Vec3::ZERO, false, false, None, true);
    m.step(0.01, Vec3::ZERO, true, true, None, true);
    m.step(0.05, Vec3::ZERO, true, false, None, true);
    assert_eq!(m.joints(true), [Mat4::IDENTITY; 2]);
    m.equip();
    m.step(0.05, Vec3::ZERO, true, false, None, true);
    assert!(m.joints(true)[0].w_axis.y < -0.3);
}

#[test]
fn walking_gestures_keep_all_models_inside_depth_band_and_off_center() {
    let mut session = exa_client::session::Session::default();
    session.load_demo();
    let registry = session.model.item_registry.as_ref().unwrap();
    let mut nearest = 1f32;
    let mut deepest = 0f32;
    let mut margin = 1f32;
    for detailed in [true, false] {
        let mut a = Actors::new(true, detailed);
        a.hand.previous = Some(Vec3::ZERO);
        let gloves = Glove::ALL.map(|g| g.mesh(detailed).bounds());
        for id in registry
            .iter()
            .map(|e| e.id.as_str())
            .chain(["", "unknown"])
        {
            a.hand.model = miniatures::held(id, true);
            for g in ACTIONS {
                let mut m = motion::Motion::default();
                for i in 0..25 {
                    m.step(
                        1. / 60.,
                        Vec3::X * 0.05,
                        true,
                        false,
                        (i == 0).then_some(g),
                        detailed,
                    );
                    a.hand.joints = m.joints(detailed);
                    for [w, h] in [[600, 800], [800, 800], [1280, 800], [1920, 800]] {
                        for fov in [55., 72., 100.] {
                            let view = a.assembly(camera(fov), [w, h]).unwrap();
                            assert_eq!(view.detailed, detailed);
                            let mut check = |b: Bounds, t: Mat4| {
                                let mid = t.transform_point3((b.max + b.min) * 0.5);
                                let r = glam::Mat3::from_mat4(t).abs() * ((b.max - b.min) * 0.5);
                                let depth = -mid.z + r.z;
                                let x = (mid.x - r.x)
                                    / (depth * (w as f32 / h as f32) * (fov * PI / 360.).tan());
                                nearest = nearest.min(-mid.z - r.z);
                                deepest = deepest.max(depth);
                                margin = margin.min(x);
                                assert!(-mid.z-r.z>NEAR && depth<0.18 && x>0.05,"{id} {detailed} {g:?} {i} {w} {fov} near={} far={depth} margin={x}",-mid.z-r.z);
                            };
                            check(gloves[view.glove as usize], view.wrist);
                            check(gloves[Glove::Sleeve as usize], view.sleeve);
                            if let Some((model, t)) = view.item {
                                assert_eq!(view.glove == Glove::Grip, model.grip.is_some());
                                check(model.bounds, t);
                            } else {
                                assert_eq!(view.glove, Glove::Relaxed);
                            }
                        }
                    }
                }
            }
        }
    }
    eprintln!("hand bounds near={nearest} far={deepest} margin={margin}");
}

#[cfg(feature = "gpu")]
#[test]
fn publication_resets_when_dead_free_teleported_or_replaced() {
    use crate::ground::fixture::World;
    let mut w = World::new(12, 7);
    w.inline(&[]);
    w.model.inventory.selected = 0;
    w.model.inventory.slots[0] = Some(exa_protocol::InventoryEntry {
        item_id: "exa:crowbar".into(),
        quantity: 1,
        instance: None,
    });
    let mut a = Actors::new(true, true);
    let update = |a: &mut Actors, f: &Frame<'_>| {
        a.update_view(&f.render(), [0.; 3], 0.05, true, Some(Gesture::Mine))
    };
    update(&mut a, &w.frame());
    assert!(a.hand_visible() && a.gesture().is_none());
    assert_eq!(a.held_item(), Some(miniatures::Key::Item("exa:crowbar")));
    update(&mut a, &w.frame());
    assert_eq!(a.gesture(), Some(Gesture::Mine));
    update(
        &mut a,
        &Frame {
            render_position: [64., 0., 0.],
            ..w.frame()
        },
    );
    assert!(a.gesture().is_none());
    update(
        &mut a,
        &Frame {
            render_position: [64., 0., 0.],
            generation: 13,
            ..w.frame()
        },
    );
    assert!(a.gesture().is_none());
    w.model.inventory.slots[0].as_mut().unwrap().quantity = 0;
    update(&mut a, &w.frame());
    assert!(a.hand_visible() && a.held_item().is_none());
    a.update(&w.frame().render(), [0.; 3], 0.05);
    assert!(!a.hand_visible());
    update(&mut a, &w.frame());
    assert!(a.hand_visible());
    update(
        &mut a,
        &Frame {
            seat_pending: true,
            ..w.frame()
        },
    );
    assert!(!a.hand_visible());
    let mut disabled = Actors::new(false, true);
    update(&mut disabled, &w.frame());
    assert!(!disabled.hand_visible());
    w.life.died_at = Some(exa_protocol::WorldClock::default());
    w.inline(&[]);
    update(&mut a, &w.frame());
    assert!(!a.hand_visible());
}
