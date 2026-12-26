use super::*;
use exa_client_runtime::input::View;

#[cfg(feature = "gpu")]
mod hardware;
#[cfg(feature = "gpu")]
mod live;

fn cam() -> Camera {
    Camera {
        eye: [0.5, 0.5, 1.5],
        view: View { yaw: 0., pitch: 0. },
        fov_degrees: 72.,
    }
}

fn spawn(a: &mut Actors) {
    a.debris.step(Vec3::ZERO, 0.);
    a.debris
        .burst(Vec3::NEG_Z, tint("exa:stone"), 9, 0.079, Burst::Impact);
}

#[test]
fn gravity_rotation_and_expiry_are_independent_of_frame_rate() {
    let mut a = Actors::default();
    let mut b = Actors::default();
    spawn(&mut a);
    spawn(&mut b);
    a.debris.step(Vec3::ZERO, 0.2);
    for _ in 0..24 {
        b.debris.step(Vec3::ZERO, 1. / 120.);
    }
    for (first, second) in a.debris.pieces.iter().zip(&b.debris.pieces) {
        assert!((first.center().y - first.velocity.y * 0.2 + 0.196).abs() < 1e-5);
        let (p, c) = first.pose(Vec3::ZERO);
        let (q, d) = second.pose(Vec3::ZERO);
        assert!(p.abs_diff_eq(q, 1e-5) && c.abs_diff_eq(d, 1e-5));
        assert!(p.determinant() > 0.);
    }
    a.debris.step(Vec3::ZERO, 0.15);
    assert!((1..9).contains(&a.particle_count()));
    for piece in &a.debris.pieces {
        let alpha = piece.pose(Vec3::ZERO).1.w;
        assert!(alpha > 0. && alpha < 1.);
    }
    a.debris.step(Vec3::ZERO, 0.12);
    assert_eq!(a.particle_count(), 0);
}

#[test]
fn pool_saturates_culls_sorts_and_resets_on_teleport() {
    let mut a = Actors::default();
    for _ in 0..100 {
        spawn(&mut a);
    }
    assert_eq!(a.particle_count(), LIMIT);
    a.debris.step(Vec3::ZERO, 0.1);
    let mut count = 0;
    let mut z = f32::NEG_INFINITY;
    a.visit_particles(&Projection::new(cam(), [1280, 800]).unwrap(), |pose, _| {
        count += 1;
        assert!(pose.w_axis.z >= z);
        z = pose.w_axis.z;
    });
    assert_eq!(count, LIMIT);
    let mut rear = cam();
    rear.view.yaw = TAU / 2.;
    a.visit_particles(&Projection::new(rear, [1280, 800]).unwrap(), |_, _| {
        panic!("unculled particle")
    });
    let cap = a.debris.pieces.capacity();
    a.debris.step(Vec3::ZERO, 1.);
    spawn(&mut a);
    assert_eq!(a.particle_count(), 9);
    assert_eq!(a.debris.pieces.capacity(), cap);
    a.debris.step(Vec3::X * 2.1, 0.);
    assert_eq!(a.particle_count(), 0);
}

#[cfg(feature = "gpu")]
fn published() -> Actors {
    let mut w = crate::ground::fixture::World::new(19, 4);
    w.inline(&[]);
    let mut a = Actors::default();
    a.update_view(&w.frame().render(), cam().eye, 0., true, None);
    a.debris.step(Vec3::ZERO, 0.);
    a
}

#[cfg(feature = "gpu")]
#[test]
fn confirmed_contacts_select_motion_and_an_inactive_view_suppresses_feedback() {
    let add = |a: &mut Actors| {
        a.feedback(
            cam(),
            Feedback {
                contact: Some(Contact::Pickup {
                    position: [0., 0., -1.],
                }),
                hurt: true,
            },
        )
    };
    let mut a = published();
    add(&mut a);
    assert_eq!(a.particle_count(), 10);
    let eye = Vec3::from(cam().eye);
    assert_eq!(a.debris.pieces[0].start, eye + v(0.19, -0.12, -0.46));
    for p in &a.debris.pieces[5..] {
        assert!(p.velocity.y > 2. && p.velocity.with_y(0.).dot(p.start + Vec3::Z) < 0.);
    }
    a.feedback(
        cam(),
        Feedback {
            contact: Some(Contact::Place {
                cell: [-3, 8, 6],
                item: "exa:wood".into(),
            }),
            hurt: false,
        },
    );
    assert_eq!(a.particle_count(), 15);
    for p in &a.debris.pieces[10..] {
        let radius = p.start - v(-2.5, 9.02, 6.5);
        assert!(
            (radius.length() - 0.32).abs() < 0.001
                && p.velocity.y < 0.8
                && p.velocity.dot(radius) > 0.
        );
    }
    a.clear();
    add(&mut a);
    assert_eq!(a.particle_count(), 0);
}

#[cfg(feature = "gpu")]
#[test]
fn reduced_motion_discards_existing_and_new_bursts_but_keeps_the_static_guide() {
    let mut a = published();
    spawn(&mut a);
    let aim = Some(exa_client_runtime::industry::BlockHint {
        block: exa_protocol::STONE,
        ..Default::default()
    });
    a.interactions(
        cam(),
        aim,
        Feedback {
            contact: Some(Contact::Mine {
                cell: [0; 3],
                item: "exa:stone".into(),
            }),
            hurt: false,
        },
        false,
    );
    assert_eq!(a.aim, aim);
    assert_eq!(a.particle_count(), 0);
    a.clear();
    a.interactions(cam(), aim, Feedback::default(), true);
    assert!(a.aim.is_none() && a.particle_count() == 0);
}
