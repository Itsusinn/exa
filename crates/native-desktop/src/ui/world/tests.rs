//! Reuse desktop input and Controller for layout only. Run the single-player construction loopback explicitly.
#[cfg(feature = "window-check")]
mod station;

use super::*;
use crate::ui::tests::{Driver, Forbidden};
use exa_native_client::{
    input::{Edge, Event, Key},
    CommandError,
};
use exa_native_ui::egui;
use winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, Ime},
    keyboard::{Key as Logical, ModifiersState, NamedKey},
};

pub(super) fn label(out: &Output, expected: &str) -> Option<egui::Pos2> {
    out.full.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(t) if t.galley.text().contains(expected) => {
            Some(t.pos + t.galley.size() * 0.5)
        }
        _ => None,
    })
}

fn point(d: &mut Driver, p: egui::Pos2, scale: f32) {
    d.window(WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(f64::from(p.x * scale), f64::from(p.y * scale)),
    });
}

fn edge(c: &mut Controls, key: Key, edge: Edge) {
    c.send(
        Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: Default::default(),
        },
        c.ui.consumes(),
        &Forbidden,
    );
}

#[test]
fn scaled_hud_blocks_capture_only_under_a_free_pointer() {
    let mut d = Driver::new(&["--demo"]);
    let c = &mut d.controls;
    let (mut out, request) = c.ui.layout(&mut c.game, [2560, 1600], 2.);
    assert!(request.is_none());
    assert_eq!(out.full.pixels_per_point, 2.);
    let badge = label(&out, "离线漫游 · 只读").unwrap();
    out.full.textures_delta.clear();
    d.finish(out);
    #[cfg(feature = "mcp")]
    {
        use crate::ui::UiAction::{Click, Inspect};
        let c = &mut d.controls;
        let view = c.ui.virtual_ui(&c.game, [2560, 1600], 2., Inspect).unwrap();
        assert!(view["targets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["text"].as_str().unwrap().contains("离线漫游 · 只读")));
        assert!(c
            .ui
            .virtual_ui(&c.game, [2560, 1600], 2., Click(egui::pos2(600., 600.)))
            .is_err());
    }
    point(&mut d, badge, 2.);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    point(&mut d, egui::pos2(300., 300.), 2.);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    point(&mut d, badge, 2.);
    let press = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state: winit::event::ElementState::Pressed,
        button: winit::event::MouseButton::Left,
    };
    assert!(d.controls.ui.hit(&press, Capture::Free));
    assert!(!d.controls.ui.hit(&press, d.controls.game.capture()));
}

#[test]
fn read_only_journal_releases_play_and_owns_the_last_batch() {
    let mut d = Driver::new(&["--demo"]);
    d.click();
    edge(&mut d.controls, Key::W, Edge::Press);
    edge(&mut d.controls, Key::Tab, Edge::Press);
    edge(&mut d.controls, Key::Tab, Edge::Release);
    assert_eq!(d.controls.game.capture(), Capture::Free);
    assert!(d.controls.ui.modal() && !d.controls.ui.editing());
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
    let bag = d.layout();
    assert!(label(&bag, "背包和快捷栏始终为空").is_some());
    d.finish(bag);
    d.choose("行动记录");
    let out = d.layout();
    assert!(
        label(&out, "离线漫游不可发送消息").is_some(),
        "Missing offline chat warning"
    );
    let back = label(&out, "返回背包").unwrap();
    let scale = out.full.pixels_per_point;
    d.finish(out);
    for key in [NamedKey::Enter, NamedKey::PageUp, NamedKey::PageDown] {
        d.key(key);
        assert!(d.controls.ui.modal());
    }
    edge(&mut d.controls, Key::W, Edge::Release);
    #[cfg(feature = "mcp")]
    {
        let c = &mut d.controls;
        let click = crate::ui::UiAction::Click((back.to_vec2() * scale).to_pos2());
        c.ui.virtual_ui(&c.game, [1280, 800], 1., click).unwrap();
    }
    #[cfg(not(feature = "mcp"))]
    {
        point(&mut d, back, scale);
        d.click();
    }
    d.idle();
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
    d.tap(Key::Tab);
    assert!(!d.controls.ui.modal());
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Free);
    d.idle();
    d.click();
    assert_eq!(d.controls.game.capture(), Capture::Captured);
    let c = &mut d.controls;
    // Initial settling adjusts height slightly. W only affects horizontal motion.
    let horizontal = |c: &Controls| {
        let [x, _, z] = c.game.frame().world.body.position;
        [x, z]
    };
    let step = |c: &mut Controls| {
        let effects = c.game.tick(0.08);
        c.apply(effects, &Forbidden);
        horizontal(c)
    };
    let at = horizontal(c);
    assert_eq!(step(c), at);
    edge(c, Key::W, Edge::Press);
    let moved = step(c);
    assert_ne!(moved, at);
    edge(c, Key::W, Edge::Release);
    assert_eq!(step(c), moved);
    edge(c, Key::Tab, Edge::Press);
    edge(c, Key::Tab, Edge::Release);
    d.idle();
    d.tap(Key::Escape);
    assert!(!d.controls.ui.modal() && !d.controls.ui.menu.visible());
    d.idle();
    edge(&mut d.controls, Key::Escape, Edge::Press);
    edge(&mut d.controls, Key::Escape, Edge::Release);
    let pause = d.layout();
    assert_eq!(d.controls.ui.menu.panel(), Panel::Pause);
    assert!(label(&pause, "继续漫游").is_some());
    assert!(label(&pause, "「单人游戏」或「多人游戏」").is_some());
    assert!(label(&pause, "世界仍在运行").is_none());
    d.finish(pause);
    d.key(NamedKey::Enter);
    let play = d.layout();
    assert!(label(&play, "左击画面控制视角").is_some());
    d.finish(play);
}

#[test]
fn leaving_roaming_restores_home_and_both_play_modes_without_a_connection_warning() {
    let mut d = Driver::new(&["--demo"]);
    let frame = d.controls.game.frame();
    assert!(frame.demo && !frame.connected && !frame.local_running);
    assert!(frame.status.contains("离线漫游"));
    d.click();
    d.tap(Key::Escape);
    d.choose("返回主菜单");
    let frame = d.controls.game.frame();
    assert_eq!(frame.flow, Flow::Home);
    assert!(!frame.demo && !frame.world.ready && frame.status.is_empty());
    assert_eq!(d.controls.game.capture(), Capture::Free);
    let home = d.layout();
    for text in ["离线漫游", "左击画面控制视角", "Disconnected"] {
        assert!(label(&home, text).is_none());
    }
    d.finish(home);
    d.choose("单人游戏");
    assert_eq!(d.controls.ui.menu.panel(), Panel::SinglePlayer);
    d.key(NamedKey::Escape);
    d.choose("多人游戏");
    assert_eq!(d.controls.ui.menu.panel(), Panel::Multiplayer);
    assert_eq!(d.controls.game.frame().flow, Flow::Home);
}

#[test]
fn closing_the_journal_blocks_tab_until_the_next_world_layout() {
    let mut d = Driver::new(&["--demo"]);
    let c = &mut d.controls;
    c.journal(c.game.frame().scope, Open::Journal, &Forbidden);
    d.idle();
    assert!(d.controls.ui.modal());
    d.key(NamedKey::Escape);
    assert!(!d.controls.ui.modal() && d.controls.ui.consumes());
    d.tap(Key::Tab);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::None);
    assert!(!d.controls.ui.consumes());
    d.tap(Key::Tab);
    assert_eq!(d.controls.ui.world.ui.panel, Panel::Inventory);
}

#[test]
fn blur_and_disconnect_clear_the_modal_without_a_layout() {
    let mut d = Driver::new(&["--demo"]);
    let c = &mut d.controls;
    let old = c.game.frame().scope;
    c.journal(old, Open::Journal, &Forbidden);
    assert!(c.ui.modal());
    c.focus(false, &Forbidden);
    assert!(!c.ui.modal());
    c.focus(true, &Forbidden);
    d.idle();
    let c = &mut d.controls;
    c.journal(old, Open::Journal, &Forbidden);
    assert!(!c.ui.modal());
    c.journal(c.game.frame().scope, Open::Journal, &Forbidden);
    assert!(c.ui.modal());
    let effects = c.game.disconnect();
    c.apply(effects, &Forbidden);
    c.sync_ui(&Forbidden);
    assert!(!c.ui.modal() && !c.ui.editing());
    assert_eq!(c.ui.menu.panel(), Panel::Home);
}

// A read-only connection flag allows offline input layout. Controller stays offline and cannot send.
fn connected(game: &Controller, source: u64) -> Frame<'_> {
    Frame {
        demo: false,
        connected: true,
        frontier_source: Some(source),
        ..game.frame()
    }
}

#[test]
fn short_pause_keeps_roaming_controls_visible_and_uses_the_current_world_mode() {
    let mut d = Driver::new(&["--demo"]);
    d.tap(Key::Escape);
    let c = &mut d.controls;
    let out = c.ui.run(&c.game.frame(), [640, 400], 2.);
    for label in ["离线漫游", "只读场景 · 不联机，不存档", "继续漫游"] {
        let (rect, clip) = out
            .full
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some((t.galley.rect.translate(t.pos.to_vec2()), s.clip_rect))
                }
                _ => None,
            })
            .unwrap();
        assert!(
            clip.expand(0.51).contains_rect(rect),
            "{rect:?} exceeds {clip:?}"
        );
    }
    out.full.drop_without_applying_deltas();
    for local_running in [false, true] {
        let frame = Frame {
            local_running,
            ..connected(&c.game, 1)
        };
        let out = c.ui.run(&frame, [1280, 800], 1.);
        for text in ["世界仍在运行", "继续游戏", "返回主菜单"] {
            assert!(label(&out, text).is_some());
        }
        assert!(label(&out, "漫游").is_none());
        out.full.drop_without_applying_deltas();
    }
}

fn chat(c: &mut Controls) -> (Output, Option<Request>) {
    let frame = connected(&c.game, 10);
    assert!(c.ui.sync_world(&frame).is_none());
    let raw = c.ui.raw([1280, 800], 1.);
    let (mut output, request) = c.ui.world_pass(&c.game, &frame, raw, None);
    output.full.textures_delta.clear();
    (output, request)
}

#[test]
fn blank_journal_shows_each_ime_batch_before_send() {
    let mut d = Driver::new(&["--demo"]);
    let c = &mut d.controls;
    let f = connected(&c.game, 10);
    assert!(c.ui.sync_world(&f).is_none());
    let ui = c.ui.open(&f, f.scope, Open::Journal).unwrap();
    let effects = c.game.set_ui(ui);
    c.apply(effects, &Forbidden);
    let scope = c.game.frame().scope;
    let slot = c.game.frame().world.inventory.selected;
    let [x, _, z] = c.game.frame().world.body.position;

    let key = |c: &mut Controls, physical, edge, text: Option<&str>| {
        let logical = match text {
            Some(s) => Logical::Character(s.into()),
            None => Logical::Named(NamedKey::Enter),
        };
        let consumed = c.ui.consumes();
        assert!(consumed && c.ui.editing());
        c.ui.input.key(
            &logical,
            text,
            edge == Edge::Press,
            false,
            c.ui.editing(),
            &c.ui.platform,
        );
        assert!(c.translated(
            Event::Key {
                physical,
                logical: physical,
                edge,
                modifiers: Default::default(),
            },
            consumed,
            false,
            &Forbidden
        ));
    };
    let stroke = |c: &mut Controls, k, text: Option<&str>| {
        key(c, k, Edge::Press, text);
        key(c, k, Edge::Release, text);
    };
    let ime = |c: &mut Controls, event| {
        assert!(c.ui.event(&WindowEvent::Ime(event), c.game.capture()));
    };

    const HINT: &str = "输入消息或 /help";
    let pass = |c: &mut Controls, want: &str, send: bool| {
        let frame = connected(&c.game, 10);
        assert_eq!(frame.scope, scope);
        assert_eq!(frame.world.inventory.selected, slot);
        let [px, _, pz] = frame.world.body.position;
        assert_eq!([px, pz], [x, z]);
        assert_eq!(c.game.capture(), Capture::Free);
        assert!(c.ui.sync_world(&frame).is_none());
        assert!(c.ui.editing() && c.ui.consumes());
        let raw = c.ui.raw([1280, 800], 1.25);
        if want == "河" {
            assert!(
                matches!(raw.events.as_slice(),
                [egui::Event::Ime(egui::ImeEvent::Preedit { text, active_range_chars })]
                if text == "河" && *active_range_chars == Some(0..1)),
                "Wrong preedit text or range"
            );
        }
        #[cfg(feature = "window-check")]
        let before = (c.ui.check_panel(), c.ui.editing(), c.ui.consumes());
        let (mut out, request) = c.ui.world_pass(&c.game, &frame, raw, None);
        out.full.textures_delta.clear();
        assert_eq!(out.full.pixels_per_point, 1.25);
        match request {
            Some(Request::Hud(_)) => assert!(send),
            None => assert!(!send),
            _ => panic!("Chat must not submit item or craft requests"),
        }

        // Show preedit in empty fields before the next commit batch. Check actual drawing and clipping.
        let painted: Vec<_> = out
            .full
            .shapes
            .iter()
            .filter_map(|s| {
                let egui::Shape::Text(t) = &s.shape else {
                    return None;
                };
                let text = t.galley.text();
                let center = t.pos + t.galley.size() * 0.5;
                (s.clip_rect.contains(center) && (text == HINT || text.starts_with('河')))
                    .then_some(text)
            })
            .collect();
        assert_eq!(painted, [want]);
        #[cfg(feature = "window-check")]
        {
            let (panel, editing, consumes) = before;
            let layout = crate::check::world::Layout::inspect(
                &out,
                panel,
                editing,
                consumes,
                frame.world.player_id,
            );
            assert!(layout.matches(Panel::Journal));
            if want != HINT {
                assert!(layout.has(want));
            }
        }
    };

    pass(c, HINT, false);
    ime(c, Ime::Preedit("河".into(), Some((0, 3))));
    pass(c, "河", false);
    ime(c, Ime::Commit("河谷".into()));
    stroke(c, Key::Other(0), Some("河谷"));
    pass(c, "河谷", false);
    key(c, Key::W, Edge::Press, Some("w"));
    let effects = c.game.tick(0.08);
    c.apply(effects, &Forbidden);
    pass(c, "河谷w", false);
    key(c, Key::W, Edge::Release, Some("w"));
    stroke(c, Key::Digit(7), Some("7"));
    pass(c, "河谷w7", false);
    stroke(c, Key::Enter, None);
    pass(c, "河谷w7", true);
    pass(c, HINT, false);
}

#[test]
fn seat_wait_discards_unpainted_text_and_ime_before_reopening() {
    let mut d = Driver::new(&["--demo"]);
    let open = |c: &mut Controls| {
        let f = connected(&c.game, 10);
        assert!(c.ui.sync_world(&f).is_none());
        let ui = c.ui.open(&f, f.scope, Open::Journal).unwrap();
        let effects = c.game.set_ui(ui);
        c.apply(effects, &Forbidden);
        let (out, request) = chat(c);
        assert!(
            request.is_none() && label(&out, "输入消息").is_some(),
            "Unexpected chat request or missing placeholder"
        );
    };
    open(&mut d.controls);
    d.stroke(
        Logical::Character("x".into()),
        Some("x"),
        ModifiersState::empty(),
    );
    let c = &mut d.controls;
    let ime = WindowEvent::Ime(Ime::Preedit("lin".into(), None));
    assert!(c.ui.event(&ime, c.game.capture()));
    assert!(c.ui.input.composition.active);
    let pending = Frame {
        seat_pending: true,
        ..connected(&c.game, 10)
    };
    let close = c.ui.sync_world(&pending).unwrap();
    assert!(c.ui.open(&pending, pending.scope, Open::Journal).is_none());
    assert!(!c.ui.input.composition.active && !c.ui.editing());
    let effects = c.game.set_ui(close);
    c.apply(effects, &Forbidden);
    open(c);
}

#[test]
fn chat_ime_and_shortcuts_stay_local_and_old_request_expires() {
    let mut d = Driver::new(&["--demo"]);
    let c = &mut d.controls;
    let f = connected(&c.game, 10);
    assert!(c.ui.sync_world(&f).is_none());
    let ui = c.ui.open(&f, f.scope, Open::Slash).unwrap();
    let effects = c.game.set_ui(ui);
    c.apply(effects, &Forbidden);
    assert!(c.ui.editing() && c.ui.consumes());
    // Keep text entered between opening and the first frame.
    assert!(c.ui.sync_world(&connected(&c.game, 10)).is_none());
    let slot = c.game.frame().world.inventory.selected;
    let plain = ModifiersState::empty();
    for (name, key) in [
        ("w", Key::W),
        ("a", Key::A),
        ("s", Key::S),
        ("d", Key::D),
        ("3", Key::Digit(3)),
        (" ", Key::Space),
        ("g", Key::G),
    ] {
        d.stroke(Logical::Character(name.into()), Some(name), plain);
        edge(&mut d.controls, key, Edge::Press);
        edge(&mut d.controls, key, Edge::Release);
    }
    let c = &mut d.controls;
    assert_eq!(c.game.frame().world.inventory.selected, slot);
    let (out, request) = chat(c);
    assert!(request.is_none() && label(&out, "/wasd3 g").is_some());
    assert!(label(&out, "//").is_none());
    let ime = |c: &mut Controls, event| {
        assert!(c.ui.event(&WindowEvent::Ime(event), c.game.capture()));
    };
    ime(c, Ime::Preedit("lin".into(), Some((3, 3))));
    let (out, request) = chat(c);
    assert!(request.is_none() && label(&out, "/wasd3 glin").is_some());
    ime(c, Ime::Commit("林".into()));
    d.stroke(Logical::Character("林".into()), Some("林"), plain);
    d.stroke(Logical::Named(NamedKey::Enter), None, plain);
    let (out, request) = chat(&mut d.controls);
    assert!(
        request.is_none() && label(&out, "/wasd3 g林").is_some(),
        "Draft was submitted or lost"
    );
    assert!(
        label(&out, "//").is_none() && label(&out, "林林").is_none(),
        "Duplicate slash or IME text"
    );
    d.stroke(Logical::Named(NamedKey::PageUp), None, plain);
    d.stroke(Logical::Named(NamedKey::Enter), None, plain);
    let c = &mut d.controls;
    c.ui.context.on_end_pass(
        "Chat relayout",
        std::sync::Arc::new(|ui| {
            if ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        }),
    );
    let (out, request) = chat(c);
    assert_eq!(out.full.platform_output.num_completed_passes, 2);
    let request = request.unwrap();
    let close = c.ui.sync_world(&connected(&c.game, 11)).unwrap();
    let effects = c.game.set_ui(close);
    c.apply(effects, &Forbidden);
    assert!(!c.ui.editing() && !c.ui.modal());
    let effects = request.dispatch(&mut c.ui, &mut c.game);
    assert_eq!(effects.dispatch, Some(Err(CommandError::Stale)));
    c.apply(effects, &Forbidden);
    assert!(!c.game.frame().connected);
}
