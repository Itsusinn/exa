use exa_client_runtime::{Command, CommandError, Destination, Flow, Host};
use exa_client_session::{movement::Movement, session::Session};
use exa_protocol::PlayerInput;
use exa_simulation::{DT, SPEED};

fn forward() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        ..Default::default()
    }
}

// Standing collisions can adjust foot height. Compare every coordinate against neutral simulation over the same interval.
fn check_neutral(host: &Host, session: &mut Session, movement: &mut Movement) {
    movement.advance(session, DT, PlayerInput::default);
    assert_eq!(host.frame().render_position, movement.position());
    assert_eq!(host.frame().world.body, session.model.body);
}

#[test]
fn demo_interpolates_completed_steps_and_focus_loss_expires_controls() {
    let mut host = Host::default();
    host.enter(Destination::Demo);
    let frame = host.frame();
    assert_eq!(frame.flow, Flow::World);
    assert!(frame.demo && frame.world.ready);
    let scope = frame.scope;
    let start = frame.world.body.position;
    assert_eq!(frame.render_position, start);
    assert_eq!(frame.world.ground_items().len(), 1);
    host.tick(DT * 0.5, Some((scope, forward())));
    assert_eq!(host.frame().world.body.position, start);
    host.tick(DT, Some((scope, forward())));
    let moved = host.frame().world.body.position;
    assert!((start[2] - moved[2] - SPEED * DT).abs() < 1e-5);
    assert!((start[2] - host.frame().render_position[2] - SPEED * DT * 0.5).abs() < 1e-5);
    let mut session = Session::default();
    session.load_demo();
    let mut movement = Movement::default();
    movement.advance(&mut session, 1.5 * DT, forward);
    host.release_controls();
    host.tick(DT, Some((scope, forward())));
    check_neutral(&host, &mut session, &mut movement);
    host.tick(DT, None);
    check_neutral(&host, &mut session, &mut movement);
    assert!(host.frame().world.pending.is_empty());
}

#[test]
fn invalid_time_or_input_cannot_poison_the_accumulator_or_camera() {
    let mut host = Host::default();
    host.enter(Destination::Demo);
    let start = host.frame().render_position;
    let rotation = host.frame().rotation;
    for (time, input) in [
        (-DT, forward()),
        (f32::NAN, forward()),
        (f32::INFINITY, forward()),
        (
            DT,
            PlayerInput {
                strafe: 1.1,
                ..forward()
            },
        ),
        (
            DT,
            PlayerInput {
                yaw: f32::NAN,
                ..forward()
            },
        ),
        (
            DT,
            PlayerInput {
                pitch: 1.6,
                ..forward()
            },
        ),
    ] {
        let scope = host.frame().scope;
        host.tick(time, Some((scope, input)));
        let frame = host.frame();
        assert_ne!(frame.scope, scope);
        assert_eq!(frame.world.body.position, start);
        assert_eq!(frame.rotation, rotation);
        assert!(
            frame.status.contains("无效"),
            "Missing invalid input warning"
        );
        let diagnostic = format!("{frame:?}");
        assert!(diagnostic.is_ascii());
        assert!(diagnostic.contains("inventory_revision"));
        assert!(!diagnostic.contains(frame.status));
    }
    host.tick(90., Some((host.frame().scope, forward())));
    let delta = start[2] - host.frame().world.body.position[2];
    assert!(delta > 0. && delta <= SPEED * 0.1 + 1e-5);
}

#[test]
fn switch_discards_fractional_step_commands_and_previous_pose() {
    let mut host = Host::default();
    host.enter(Destination::Demo);
    let old = host.frame().scope;
    let start = host.frame().render_position;
    host.tick(1.75 * DT, Some((old, forward())));
    host.enter(Destination::Demo);
    assert_eq!(host.frame().render_position, start);
    host.tick(0.5 * DT, Some((host.frame().scope, forward())));
    assert_eq!(host.frame().world.body.position, start);
    let mut session = Session::default();
    session.load_demo();
    let mut movement = Movement::default();
    movement.advance(&mut session, 0.5 * DT, forward);
    host.tick(DT, Some((old, forward())));
    check_neutral(&host, &mut session, &mut movement);
    assert_eq!(
        host.dispatch(old, Command::Chat("old".into())),
        Err(CommandError::Stale)
    );
    host.disconnect();
    assert_eq!(host.frame().flow, Flow::Home);
    assert!(!host.frame().world.ready);
    host.request_exit();
    host.enter(Destination::Demo);
    assert_eq!(host.frame().flow, Flow::Exited);
}
