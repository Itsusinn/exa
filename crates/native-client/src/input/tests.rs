use super::*;
use Command::*;
use Direction::*;
use Key::*;

fn context() -> Context {
    Context {
        focused: true,
        world: Some(World {
            generation: 1,
            life_generation: 2,
            ..World::default()
        }),
        body_available: true,
        craft_available: true,
        frontier_available: true,
        ..Context::default()
    }
}

fn keyboard(physical: Key, logical: Key, edge: Edge) -> Event<'static> {
    Event::Key {
        physical,
        logical,
        edge,
        modifiers: Modifiers::default(),
    }
}

fn press(input: &mut Input, key: Key) -> Output<'static> {
    input.event(keyboard(key, key, Edge::Press), false)
}

fn tap(input: &mut Input, key: Key) -> Option<Command<'static>> {
    let out = press(input, key);
    assert_eq!(
        input.event(keyboard(key, key, Edge::Release), false),
        Output::default()
    );
    out.command
}

fn shift(input: &mut Input, key: Key) -> Option<Command<'static>> {
    let event = Event::Key {
        physical: key,
        logical: key,
        edge: Edge::Press,
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    };
    let out = input.event(event, false);
    let _ = input.event(keyboard(key, key, Edge::Release), true);
    out.command
}

fn click(input: &mut Input, button: Button) -> Output<'static> {
    let out = input.event(Event::Button(button, Edge::Press), false);
    assert_eq!(
        input.event(Event::Button(button, Edge::Release), true),
        Output::default()
    );
    out
}

fn playing() -> Input {
    let mut input = Input::new(Mode::Virtual);
    assert_eq!(input.sync(context()), Output::default());
    assert_eq!(input.capture(), Capture::Free);
    assert_eq!(click(&mut input, Button::Left), Output::default());
    assert_eq!(input.capture(), Capture::Captured);
    input
}

#[test]
fn custom_keys_move_and_act_only_in_the_world() {
    use Key::*;
    let mut input = playing();
    let mut bindings = Bindings::default();
    for (old, next) in [(W, Q), (F, X), (E, T), (Space, W)] {
        let action = ACTIONS.into_iter().find(|a| a.default == old).unwrap();
        bindings.assign(action, next).unwrap();
    }
    assert_eq!(
        bindings.hint("WASD · E 查看设备 · F 近战，Space 跳跃"),
        "QASD · T 查看设备 · X 近战，W 跳跃"
    );
    input.set_bindings(bindings);
    assert_eq!(tap(&mut input, E), None);
    assert_eq!(tap(&mut input, T), Some(Command::Interact));
    assert_eq!(tap(&mut input, F), None);
    neutral(&mut input);
    let _ = press(&mut input, Q);
    let _ = press(&mut input, W);
    let _ = press(&mut input, X);
    let step = input.take_frame().unwrap();
    assert!(step.attack && step.jump && step.forward == 1.);
    assert!(!input.take_frame().unwrap().attack);
    input.set_bindings(Bindings::default());
    neutral(&mut input);
    let mut ctx = context();
    ctx.panel = Panel::Inventory;
    let _ = input.sync(ctx);
    input.set_bindings(bindings);
    assert_eq!(tap(&mut input, T), Some(Command::Open(Panel::Tasks)));
    ctx.panel = Panel::Journal;
    ctx.focus = Focus::Chat;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, T), None);
    assert_eq!(
        input.event(Event::Text("t"), false).command,
        Some(Command::Text("t"))
    );
}

fn neutral(input: &mut Input) {
    let View { yaw, pitch } = input.view();
    assert_eq!(
        input.take_frame(),
        Some(FrameInput {
            yaw,
            pitch,
            ..FrameInput::default()
        })
    );
}

#[test]
fn native_first_click_waits_for_confirmation_and_retries_only_on_new_press() {
    let mut input = Input::new(Mode::Native);
    assert_eq!(click(&mut input, Button::Left), Output::default());
    let _ = input.sync(context());
    assert_eq!(click(&mut input, Button::Right), Output::default());
    let left = Event::Button(Button::Left, Edge::Press);
    assert_eq!(input.event(left, true), Output::default());
    assert_eq!(input.capture(), Capture::Free);
    let _ = input.event(Event::Button(Button::Left, Edge::Release), true);
    assert_eq!(input.event(left, false).cursor, Some(Cursor::Request(1)));
    assert_eq!(input.capture(), Capture::Pending(1));
    assert_eq!(input.event(left, false), Output::default());
    assert_eq!(input.capture_result(1, false), Output::default());
    assert_eq!(input.capture(), Capture::Free);
    assert_eq!(input.event(left, false), Output::default());
    let _ = input.event(Event::Button(Button::Left, Edge::Release), true);
    assert_eq!(input.event(left, false).cursor, Some(Cursor::Request(2)));
    let _ = press(&mut input, W);
    let _ = press(&mut input, F);
    assert_eq!(click(&mut input, Button::Right), Output::default());
    assert_eq!(input.capture_result(2, true), Output::default());
    assert_eq!(input.capture(), Capture::Captured);
    neutral(&mut input);
    assert_eq!(input.event(left, false), Output::default());
    let _ = input.event(Event::Button(Button::Left, Edge::Release), false);
    assert_eq!(click(&mut input, Button::Left).command, Some(Mine));
    assert_eq!(click(&mut input, Button::Right).command, Some(Place));
    assert_eq!(press(&mut input, Tab).cursor, Some(Cursor::Release(2)));
    neutral(&mut input);
}

#[test]
fn late_capture_success_cannot_revive_or_release_new_control() {
    let mut input = Input::new(Mode::Native);
    let mut ctx = context();
    let _ = input.sync(ctx);
    let _ = click(&mut input, Button::Left);
    ctx.focused = false;
    assert_eq!(input.sync(ctx).cursor, Some(Cursor::Release(1)));
    assert_eq!(click(&mut input, Button::Left), Output::default());
    ctx.focused = true;
    let _ = input.sync(ctx);
    assert_eq!(input.capture(), Capture::Free);
    assert_eq!(
        click(&mut input, Button::Left).cursor,
        Some(Cursor::Request(2))
    );
    assert_eq!(
        input.capture_result(1, true).cursor,
        Some(Cursor::Release(1))
    );
    assert_eq!(input.capture(), Capture::Pending(2));
    let _ = input.capture_result(2, true);
    assert_eq!(input.capture_result(2, true), Output::default());
    assert_eq!(input.capture_result(1, false), Output::default());
    assert_eq!(input.capture(), Capture::Captured);
    assert_eq!(input.release().cursor, Some(Cursor::Release(2)));
    assert_eq!(input.release(), Output::default());
}

#[test]
fn physical_movement_aliases_modifiers_and_consumed_releases() {
    let mut input = playing();
    for key in [
        W,
        Arrow(Up),
        A,
        Arrow(Right),
        Space,
        ShiftLeft,
        ShiftRight,
        CtrlRight,
    ] {
        assert_eq!(press(&mut input, key), Output::default());
    }
    let step = input.take_frame().unwrap();
    assert_eq!((step.forward, step.strafe), (1.0, 0.0));
    assert!(step.jump && step.descend && step.sprint);
    assert!(input.shift_held());
    for key in [W, A, ShiftRight, Space, CtrlRight] {
        let _ = input.event(keyboard(key, key, Edge::Release), true);
    }
    let step = input.take_frame().unwrap();
    assert_eq!((step.forward, step.strafe), (1.0, 1.0));
    assert!(!step.jump && step.descend && !step.sprint);
    assert!(input.shift_held());
    let _ = input.event(keyboard(ShiftLeft, ShiftLeft, Edge::Release), true);
    assert!(!input.shift_held() && !input.take_frame().unwrap().descend);
    let _ = press(&mut input, S);
    assert_eq!(input.take_frame().unwrap().forward, 0.0);
    let _ = input.event(keyboard(Arrow(Up), Arrow(Up), Edge::Release), false);
    assert_eq!(input.take_frame().unwrap().forward, -1.0);
}

#[test]
fn physical_edges_latch_until_one_frame_and_logical_shortcuts_win() {
    let mut input = playing();
    let _ = input.event(keyboard(Other(0), F, Edge::Press), false);
    let _ = input.event(keyboard(G, G, Edge::Press), true);
    neutral(&mut input);
    let _ = input.event(keyboard(F, Other(7), Edge::Press), false);
    assert_eq!(tap(&mut input, G), None);
    let step = input.take_frame().unwrap();
    assert!(step.attack && step.pickup);
    let _ = press(&mut input, F);
    let _ = input.event(keyboard(G, G, Edge::Repeat), false);
    neutral(&mut input);
    let _ = input.event(keyboard(F, Other(7), Edge::Release), true);
    assert_eq!(
        input.event(keyboard(F, R, Edge::Press), false).command,
        Some(Rotate)
    );
    assert_eq!(
        input.event(keyboard(W, E, Edge::Press), false).command,
        Some(Interact)
    );
    neutral(&mut input);
}

#[test]
fn immediate_turn_uses_raw_deltas_wraps_and_rejects_invalid_values() {
    let mut input = playing();
    let turn = Event::Motion { dx: 80.0, dy: 40.0 };
    let _ = input.event(turn, true);
    assert_eq!(input.view(), View::default());
    let _ = input.event(turn, false);
    assert_eq!(
        input.view(),
        View {
            yaw: 0.2,
            pitch: -0.2
        }
    );
    input.set_sensitivity(9.0);
    input.set_sensitivity(f64::NAN);
    let _ = input.event(
        Event::Motion {
            dx: -80.0,
            dy: -1000.0,
        },
        false,
    );
    let view = input.view();
    assert!((view.yaw - (std::f32::consts::TAU - 0.2)).abs() < 1e-6);
    assert_eq!(view.pitch, 1.45);
    let _ = input.event(
        Event::Motion {
            dx: f64::INFINITY,
            dy: 4.0,
        },
        false,
    );
    assert_eq!(input.view(), view);
    input.set_sensitivity(0.0);
    let _ = input.event(
        Event::Motion {
            dx: 400.0,
            dy: 5000.0,
        },
        false,
    );
    assert!((input.view().yaw - 0.3).abs() < 1e-6);
    assert_eq!(input.view().pitch, -1.45);
    neutral(&mut input);
}

#[test]
fn hotbar_accumulates_wheel_and_routes_suppress_edits() {
    let mut input = playing();
    let mut ctx = context();
    ctx.route_active = true;
    let _ = input.sync(ctx);
    assert_eq!(click(&mut input, Button::Left), Output::default());
    assert_eq!(click(&mut input, Button::Right).command, Some(PipePoint));
    assert_eq!(input.event(Event::Wheel(1.0), true), Output::default());
    assert_eq!(
        input.event(Event::Wheel(f64::NAN), false),
        Output::default()
    );
    assert_eq!(input.event(Event::Wheel(0.5), false), Output::default());
    let out = input.event(Event::Wheel(0.5), false);
    assert!(out.cancel_route);
    assert_eq!(out.command, Some(SelectSlot(8)));
    ctx.route_active = false;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, U), Some(UseSlot(8)));
    assert_eq!(
        input.event(Event::Wheel(-2.0), false).command,
        Some(SelectSlot(1))
    );
    for digit in 1..=9 {
        assert_eq!(tap(&mut input, Digit(digit)), Some(SelectSlot(digit - 1)));
    }
    assert_eq!(tap(&mut input, Digit(0)), None);
    assert_eq!(tap(&mut input, Digit(10)), None);
    assert_eq!(
        input.event(keyboard(Digit(1), Digit(1), Edge::Repeat), false),
        Output::default()
    );
}

#[test]
fn survival_and_demo_shortcuts_respect_availability() {
    let mut input = playing();
    for (key, command) in [
        (E, Interact),
        (R, Rotate),
        (P, TogglePipe),
        (J, Open(Panel::Design)),
        (B, Open(Panel::Build)),
        (K, ClaimProvisions),
        (Z, ToggleRest),
        (H, Gather),
        (U, UseSlot(0)),
    ] {
        assert_eq!(tap(&mut input, key), Some(command));
    }
    assert_eq!(input.capture(), Capture::Captured);
    let mut ctx = context();
    ctx.world.as_mut().unwrap().life_generation = 0;
    ctx.frontier_available = false;
    let _ = input.sync(ctx);
    let _ = click(&mut input, Button::Left);
    for key in [K, Z, U, H, V] {
        assert_eq!(tap(&mut input, key), None);
    }
    ctx.world.as_mut().unwrap().demo = true;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, J), None);
    assert_eq!(tap(&mut input, Slash), None);
    assert_eq!(tap(&mut input, Tab), Some(Open(Panel::Inventory)));
}

#[test]
fn blur_seat_death_and_source_changes_drop_unconsumed_actions_and_holds() {
    let mut ctx = context();
    for boundary in 0..7 {
        let mut input = playing();
        for key in [W, CtrlLeft, ShiftRight, Space, F, G] {
            let _ = press(&mut input, key);
        }
        let mut next = ctx;
        match boundary {
            0 => next.focused = false,
            1 => next.world.as_mut().unwrap().seat_pending = true,
            2 => next.world.as_mut().unwrap().dead = true,
            3 => next.world = None,
            4 => next.world.as_mut().unwrap().generation += 1,
            5 => next.world.as_mut().unwrap().life_generation += 1,
            _ => next.focus = Focus::Text,
        }
        let out = input.sync(next);
        assert!(!input.shift_held());
        assert!(out.release_controls);
        assert_eq!(out.cursor, None);
        assert_eq!(input.capture(), Capture::Free);
        if (1..=3).contains(&boundary) {
            assert_eq!(input.take_frame(), None);
            assert_eq!(tap(&mut input, Tab), None);
        } else {
            neutral(&mut input);
        }
        if !next.can_capture() {
            assert_eq!(click(&mut input, Button::Left), Output::default());
            assert_eq!(tap(&mut input, F), None);
            assert_eq!(tap(&mut input, Digit(9)), None);
        }
        let _ = input.sync(ctx);
        assert_eq!(input.capture(), Capture::Free);
        let _ = click(&mut input, Button::Left);
        let _ = input.event(keyboard(W, W, Edge::Repeat), false);
        neutral(&mut input);
        assert_eq!(input.capture_result(1, true), Output::default());
        let out = input.release();
        assert!(out.release_controls);
        assert_eq!(out.cursor, None);
    }
    ctx.world.as_mut().unwrap().selected_slot = 6;
    ctx.world.as_mut().unwrap().spawn = View {
        yaw: 2.0,
        pitch: 0.3,
    };
    ctx.world.as_mut().unwrap().generation += 1;
    let mut input = playing();
    let _ = input.sync(ctx);
    assert_eq!(input.view(), ctx.world.unwrap().spawn);
    let _ = click(&mut input, Button::Left);
    assert_eq!(tap(&mut input, U), Some(UseSlot(6)));
    let _ = input.event(Event::Motion { dx: 124.0, dy: 0.0 }, false);
    let view = input.view();
    ctx.world.as_mut().unwrap().seat_pending = true;
    let _ = input.sync(ctx);
    ctx.world.as_mut().unwrap().seat_pending = false;
    let _ = input.sync(ctx);
    assert_eq!(input.view(), view);
    assert_eq!(input.capture(), Capture::Free);
}

#[test]
fn inventory_navigation_selection_body_craft_and_chat_are_exclusive() {
    let mut input = playing();
    let mut ctx = context();
    let _ = press(&mut input, W);
    let _ = press(&mut input, G);
    assert_eq!(tap(&mut input, Tab), Some(Open(Panel::Inventory)));
    assert_eq!(input.capture(), Capture::Free);
    neutral(&mut input);
    ctx.panel = Panel::Inventory;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, Arrow(Up)), Some(FocusHotbar));
    ctx.focus = Focus::Slot;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, Arrow(Left)), Some(Navigate(Left)));
    assert_eq!(
        shift(&mut input, Enter),
        Some(ActivateSlot {
            secondary: false,
            quick: true
        })
    );
    assert_eq!(
        tap(&mut input, Space),
        Some(ActivateSlot {
            secondary: true,
            quick: false
        })
    );
    ctx.item_selected = true;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, Escape), Some(ClearSelection));
    ctx.item_selected = false;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, B), Some(Open(Panel::Body)));
    ctx.panel = Panel::Body;
    ctx.focus = Focus::Control;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, C), Some(Open(Panel::Craft)));
    assert_eq!(tap(&mut input, T), Some(Open(Panel::Tasks)));
    assert_eq!(tap(&mut input, Arrow(Down)), Some(Navigate(Down)));
    assert_eq!(tap(&mut input, NumpadEnter), Some(Treat));
    assert_eq!(tap(&mut input, B), Some(Open(Panel::Inventory)));
    ctx.panel = Panel::Inventory;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, C), Some(Open(Panel::Craft)));
    ctx.panel = Panel::Craft;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, B), None);
    assert_eq!(tap(&mut input, F6), Some(Cycle { backwards: false }));
    assert_eq!(shift(&mut input, F6), Some(Cycle { backwards: true }));
    assert_eq!(tap(&mut input, C), Some(Open(Panel::Inventory)));
    assert_eq!(tap(&mut input, Slash), Some(StartCommand));
    ctx.panel = Panel::Journal;
    ctx.focus = Focus::Chat;
    let _ = input.sync(ctx);
    assert!(
        input.event(Event::Text("输入 9 /"), false).command == Some(Text("输入 9 /")),
        "Text input changed in transit"
    );
    assert!(
        input.event(Event::Text("重复"), true) == Output::default(),
        "Repeated text generated an action"
    );
    for key in [W, F, G, B, C, Space, Slash, Digit(9), H, K] {
        assert_eq!(tap(&mut input, key), None);
    }
    assert_eq!(tap(&mut input, PageDown), Some(Page { backwards: false }));
    assert_eq!(tap(&mut input, Enter), Some(SubmitChat));
    assert_eq!(tap(&mut input, Tab), Some(Close(Panel::Journal)));
    assert_eq!(tap(&mut input, Escape), Some(Close(Panel::Journal)));
    let _ = input.sync(context());
    assert_eq!(input.capture(), Capture::Free);
    assert_eq!(input.event(Event::Text("w"), false), Output::default());
    neutral(&mut input);
}

#[test]
fn menus_and_panel_focus_do_not_leak_to_the_world() {
    let mut input = playing();
    let mut ctx = context();
    assert_eq!(tap(&mut input, Escape), Some(Open(Panel::Pause)));
    ctx.panel = Panel::Pause;
    ctx.focus = Focus::Control;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, Escape), Some(Close(Panel::Pause)));
    ctx.world = None;
    ctx.panel = Panel::Home;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, Arrow(Down)), Some(Navigate(Down)));
    assert_eq!(tap(&mut input, Enter), Some(Activate));
    assert_eq!(tap(&mut input, Escape), None);
    ctx.panel = Panel::Multiplayer;
    ctx.focus = Focus::Text;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, Digit(1)), None);
    assert_eq!(
        input.event(Event::Text("127.0.0.1"), false).command,
        Some(Text("127.0.0.1"))
    );
    assert_eq!(tap(&mut input, Tab), Some(Cycle { backwards: false }));
    assert_eq!(tap(&mut input, Escape), Some(Close(Panel::Multiplayer)));
    ctx.panel = Panel::Settings;
    let _ = input.sync(ctx);
    assert_eq!(tap(&mut input, PageUp), Some(Page { backwards: true }));
    assert_eq!(tap(&mut input, Enter), Some(Activate));
}

#[test]
fn inspection_build_and_design_keep_distinct_focus_keys_and_cancel_on_blur() {
    let mut input = playing();
    for panel in [
        Panel::Inspection,
        Panel::Build,
        Panel::Design,
        Panel::Craft,
        Panel::RequestingChest,
        Panel::Chest,
        Panel::Frontier,
    ] {
        let mut ctx = context();
        ctx.panel = panel;
        let _ = input.sync(ctx);
        assert_eq!(input.capture(), Capture::Free);
        assert_eq!(click(&mut input, Button::Left), Output::default());
        assert_eq!(click(&mut input, Button::Right), Output::default());
        assert_eq!(input.event(Event::Wheel(-1.0), false), Output::default());
        for key in [G, F, Digit(1), H, K, E, R, P, J] {
            assert_eq!(tap(&mut input, key), None);
        }
        match panel {
            Panel::Inspection => {
                assert_eq!(tap(&mut input, Tab), Some(Cycle { backwards: false }));
                assert_eq!(shift(&mut input, Tab), Some(Cycle { backwards: true }));
                assert_eq!(tap(&mut input, F6), None);
            }
            Panel::Build | Panel::Design => {
                assert_eq!(shift(&mut input, F6), Some(Cycle { backwards: true }));
                assert_eq!(tap(&mut input, Tab), Some(Open(Panel::Inventory)));
            }
            Panel::Frontier => {
                assert_eq!(tap(&mut input, V), Some(Close(panel)));
                assert_eq!(tap(&mut input, Tab), Some(Cycle { backwards: false }));
            }
            _ => {}
        }
        if matches!(panel, Panel::Inspection | Panel::Design | Panel::Craft) {
            assert_eq!(tap(&mut input, PageDown), Some(Page { backwards: false }));
        }
        assert_eq!(tap(&mut input, Escape), Some(Close(panel)));
        ctx.focused = false;
        assert_eq!(input.sync(ctx).command, Some(Close(panel)));
        assert_eq!(tap(&mut input, R), None);
        let _ = input.sync(context());
        assert_eq!(input.capture(), Capture::Free);
        let _ = click(&mut input, Button::Left);
        neutral(&mut input);
    }
}

#[test]
fn pipe_escape_precedes_pause_and_frontier_releases_immediately() {
    let mut input = playing();
    let mut ctx = context();
    ctx.route_active = true;
    let _ = input.sync(ctx);
    let out = press(&mut input, Escape);
    assert!(out.cancel_route && out.command.is_none());
    assert_eq!(input.capture(), Capture::Captured);
    let _ = input.event(keyboard(Escape, Escape, Edge::Release), true);
    assert_eq!(
        input.event(keyboard(V, V, Edge::Press), true),
        Output::default()
    );
    assert_eq!(input.capture(), Capture::Captured);
    let _ = input.event(keyboard(V, V, Edge::Release), true);
    let out = press(&mut input, V);
    assert!(out.cancel_route);
    assert!(out.release_controls);
    assert_eq!(out.command, Some(Open(Panel::Frontier)));
    assert_eq!(out.cursor, None);
    assert_eq!(input.capture(), Capture::Free);
    let _ = input.sync(context());
    let _ = click(&mut input, Button::Left);
    let _ = input.sync(ctx);
    ctx.focused = false;
    assert!(input.sync(ctx).cancel_route);
    assert_eq!(input.capture(), Capture::Free);
}

#[test]
fn blur_and_recapture_between_display_frames_signal_host_before_next_sample() {
    let mut input = playing();
    let _ = press(&mut input, W);
    let _ = tap(&mut input, F);
    let _ = tap(&mut input, G);
    let frame = input.take_frame().unwrap();
    assert!(frame.attack && frame.pickup && frame.forward == 1.0);
    // A fixed step may still be pending. Clear stale edges even if the pointer was recaptured by next frame.
    let mut ctx = context();
    ctx.focused = false;
    let blur = input.sync(ctx);
    assert!(blur.release_controls);
    assert_eq!(blur.cursor, None);
    assert_eq!(input.sync(context()), Output::default());
    assert_eq!(click(&mut input, Button::Left), Output::default());
    assert_eq!(input.capture(), Capture::Captured);
    neutral(&mut input);
    let _ = press(&mut input, D);
    let _ = tap(&mut input, F);
    assert!(input.take_frame().unwrap().attack);
    let next = input.take_frame().unwrap();
    assert!(!next.attack && !next.pickup);
    assert_eq!(next.strafe, 1.0);
    let journal = press(&mut input, Slash);
    assert_eq!(journal.command, Some(StartCommand));
    assert!(journal.release_controls);
    neutral(&mut input);
}

#[test]
fn seat_wait_allows_closing_frontier_without_resuming_controls() {
    let mut input = playing();
    let mut ctx = context();
    ctx.panel = Panel::Frontier;
    ctx.world.as_mut().unwrap().seat_pending = true;
    assert!(input.sync(ctx).release_controls);
    assert_eq!(tap(&mut input, V), Some(Close(Panel::Frontier)));
    assert_eq!(tap(&mut input, Escape), Some(Close(Panel::Frontier)));
    ctx.panel = Panel::None;
    let _ = input.sync(ctx);
    assert_eq!(click(&mut input, Button::Left), Output::default());
    assert_eq!(tap(&mut input, V), None);
    assert_eq!(input.take_frame(), None);
    let _ = input.sync(context());
    assert_eq!(input.capture(), Capture::Free);
    neutral(&mut input);
}
