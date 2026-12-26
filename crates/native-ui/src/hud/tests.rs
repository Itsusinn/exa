//! Use an offline Controller for scope and a read-only model fixture for online fields.
//! Run input and clipping checks without system fonts. Missing-glyph boxes cannot verify Chinese rendering.
use super::*;
use crate::{theme, Menu};
use egui::{emath::GuiRounding, vec2, Event, ImeEvent, Key, Modifiers, PointerButton};
use exa_client::session::Model;
use exa_native_client::{
    industry::{BlockHint, Harvest},
    input::{self, Button, Edge},
    settings::{Startup, UiScale},
};
use exa_protocol::{
    Cold, DeathCause, GameMode, InventoryEntry, ItemInstance, LogEntry, NeedsView, RestView,
    Shelter, SurvivalSnapshot, WorldClock, CROWBAR, RATION,
};
use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

mod goals;
mod risks;
mod scales;

struct Driver {
    game: Controller,
    menu: Menu,
    hud: Hud,
    ctx: Context,
    world: Model,
    settings: Settings,
    demo: bool,
    generation: u64,
    focused: bool,
    time: f64,
    pixels: [u32; 2],
    dpi: f32,
    redraw: bool,
    panel: Panel,
    block: Option<exa_native_client::industry::BlockHint>,
    actor: Option<ActorHint>,
    target: Option<Target>,
    content: Option<Rect>,
    labels: String,
}

fn frame<'a>(game: &'a Controller, world: &'a Model, demo: bool, generation: u64) -> Frame<'a> {
    let base = game.frame();
    if demo {
        base
    } else {
        Frame {
            world,
            demo: false,
            connected: true,
            generation,
            status: "服务端状态",
            ..base
        }
    }
}

fn key(key: Key) -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key,
            physical_key: None,
            modifiers: Modifiers::NONE,
            pressed,
            repeat: false,
        })
        .to_vec()
}

impl Driver {
    fn aim(&mut self, block: u8, harvest: Harvest) {
        let cell = [1, if harvest == Harvest::Floor { 0 } else { 2 }, 3];
        self.world
            .terrain
            .apply_chunk([0; 3], &[exa_protocol::AIR; 4096]);
        self.world.terrain.set(cell, block);
        self.block = Some(BlockHint {
            cell,
            block,
            harvest: Some(harvest),
            place: None,
        });
    }

    fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("m6a-ui-{}-{stamp}", std::process::id()));
        let startup = Startup::resolve(["--demo"], &root, Some(&root), |key| {
            (key == "EXA_SAVE_PATH").then(|| root.join("world.bin").into_os_string())
        })
        .unwrap();
        let (mut game, file) = Controller::open(&startup, input::Mode::Virtual).unwrap();
        let _ = game.focus(true);
        let ctx = Context::default();
        theme::style(&ctx);
        let mut world = Model::default();
        world.ready = true;
        world.hp = 100;
        world.player_id = 27;
        world.item_registry = game.frame().world.item_registry.clone();
        world.calendar = Some((GameMode::Survival, WorldClock::default()));
        world.survival = Some(Box::new(SurvivalSnapshot {
            craft: None,
            utility: None,
            death_cause: None,
            life: Default::default(),
            needs: NeedsView {
                food: 9800,
                water: 9600,
                ..Default::default()
            },
            remains: vec![],
        }));
        let mut d = Self {
            game,
            menu: Menu::new(&startup, &file.values),
            hud: Hud::default(),
            ctx,
            world,
            settings: file.values,
            demo: false,
            generation: 72,
            focused: true,
            time: 10.,
            pixels: [1280, 800],
            dpi: 1.,
            redraw: false,
            panel: Panel::None,
            block: None,
            actor: None,
            target: None,
            content: None,
            labels: String::new(),
        };
        d.settings.ui_sound = true;
        d.idle();
        d
    }

    fn send(&mut self, events: Vec<Event>) -> Output {
        self.layout(events, None, |_| {})
    }

    fn layout(
        &mut self,
        events: Vec<Event>,
        preview: Option<(Hint<'_>, Option<Utility>)>,
        check: impl FnOnce(&egui::FullOutput),
    ) -> Output {
        self.time += 0.04;
        let ratio = theme::pixels_per_point(self.settings.scale, self.pixels, self.dpi);
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            vec2(self.pixels[0] as f32, self.pixels[1] as f32) / ratio,
        );
        let mut raw = RawInput {
            focused: self.focused,
            time: Some(self.time),
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&raw.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(ratio);
        let f = frame(&self.game, &self.world, self.demo, self.generation);
        let mut view = View::new(&self.game, self.panel, &self.settings);
        view.actor = self.actor;
        view.target = self.target;
        if let Some(block) = self.block {
            view.block = Some(block);
        }
        if let Some((hint, utility)) = preview {
            view.hint = Some(hint);
            view.utility = utility;
        }
        let mut pass = self.hud.begin(&self.ctx, &f, &mut raw, view);
        let mut menu = self.menu.run_with(&self.ctx, raw, &f, |ui| {
            self.content = pass.show(ui);
            if self.redraw && ui.ctx().current_pass_index() == 0 {
                ui.ctx().request_discard("Check repeated layout");
            }
        });
        let out = pass.finish(&self.ctx);
        if self.redraw {
            assert!(menu.full.platform_output.num_completed_passes >= 2);
        }
        if self.focused {
            assert!(!menu.full.shapes.is_empty());
        }
        self.labels.clear();
        for shape in &menu.full.shapes {
            if let egui::Shape::Text(t) = &shape.shape {
                self.labels.push_str(t.galley.text());
                self.labels.push('\n');
            }
        }
        check(&menu.full);
        menu.full.textures_delta.clear();
        menu.full.drop_without_applying_deltas();
        if let Some(ui) = out.ui {
            self.panel = ui.panel;
            let _ = self.game.set_ui(ui);
        }
        for (i, a) in self.hud.regions.iter().enumerate() {
            assert!(
                screen.round_ui().contains_rect(*a),
                "{a:?} outside {screen:?}"
            );
            for b in &self.hud.regions[..i] {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
            }
        }
        out
    }

    fn idle(&mut self) {
        assert!(self.send(vec![]).request.is_none());
    }

    fn open(&mut self, how: Open) {
        let f = frame(&self.game, &self.world, self.demo, self.generation);
        let ui = self.hud.open(&f, f.scope, how).unwrap();
        assert_eq!(ui.focus, if self.demo { Focus::None } else { Focus::Chat });
        self.panel = ui.panel;
        let _ = self.game.set_ui(ui);
        self.idle();
    }

    fn button(&mut self, index: usize, pressed: bool) -> Output {
        let pos = self.hud.journal.buttons[index].center();
        assert!(self.hud.consumes(Some(pos)));
        self.send(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ])
    }

    fn click(&mut self, index: usize) -> Output {
        assert!(self.button(index, true).request.is_none());
        self.button(index, false)
    }
}

#[test]
fn block_actions_yield_to_special_tools_panels_blur_and_offline_play() {
    let mut d = Driver::new();
    d.aim(exa_protocol::BIRCH_WOOD, Harvest::Available);
    d.block = Some(exa_native_client::industry::BlockHint {
        place: Some(exa_native_client::industry::Placement {
            cell: [0; 3],
            block: exa_protocol::PLANK,
            blocked: None,
        }),
        ..d.block.unwrap()
    });
    d.idle();
    assert!(d.labels.contains("首击不采集") && d.labels.contains("Esc 释放鼠标"));
    assert!(!d.labels.contains("左键采集"));
    for edge in [Edge::Press, Edge::Release] {
        let _ = d
            .game
            .event(input::Event::Button(Button::Left, edge), false);
    }
    assert_eq!(d.game.capture(), Capture::Captured);
    assert!(
        d.game.block_hint().is_none(),
        "Offline controller offered an edit"
    );
    d.idle();
    assert!(d.labels.contains("左键采集    右键放置木板（消耗 1）"));
    assert_eq!(d.labels.matches("白桦原木").count(), 1);
    assert!(d.labels.contains("可采集 ×1"));
    for text in [
        "铺管 · 右键选起点",
        "储罐 · 位置被占用",
        "V 检查车辆",
        "E 查看泵 #5",
    ] {
        let hint = Hint {
            text,
            invalid: text.contains("占用"),
        };
        let _ = d.layout(vec![], Some((hint, None)), |_| {});
        assert!(d.labels.contains(text));
        assert!(!d.labels.contains("白桦原木"));
        assert!(!d.labels.contains("左键采集") && !d.labels.contains("右键放置"));
    }
    d.panel = Panel::Inventory;
    d.idle();
    assert!(!d.labels.contains("右键放置") && !d.labels.contains("白桦原木"));
    d.panel = Panel::None;
    d.focused = false;
    d.idle();
    assert!(!d.labels.contains("左键采集"));
    d.focused = true;
    d.demo = true;
    d.idle();
    assert!(!d.labels.contains("白桦原木"));
    assert!(!d.labels.contains("左键采集") && !d.labels.contains("右键放置"));
}

#[test]
fn container_and_supplies_use_actual_names_and_survival_state() {
    let mut d = Driver::new();
    let pos = [1, 2, 3];
    assert!(d
        .world
        .terrain
        .apply_chunk([0; 3], &[exa_protocol::AIR; 4096]));
    d.world.terrain.set(pos, exa_protocol::CHEST);
    let hint = |d: &Driver| {
        let f = frame(&d.game, &d.world, false, 1);
        let mut v = View::new(&d.game, d.panel, &d.settings);
        v.target = Some(Target::Container(pos));
        readings::interaction(&f, &v)
    };
    d.world.inventory.slots[0] = Some(InventoryEntry {
        item_id: RATION.into(),
        instance: None,
        quantity: 1,
    });
    assert_eq!(hint(&d), "E 打开箱子");
    d.world.survival.as_mut().unwrap().needs.food = 5500;
    assert_eq!(hint(&d), "E 打开箱子    U 进食（口粮）+45.00%");
    d.world.survival.as_mut().unwrap().needs.food = 10_000;
    assert_eq!(hint(&d), "E 打开箱子");
    d.world.inventory.slots[0].as_mut().unwrap().item_id = "exa:drinking_water".into();
    d.world.survival.as_mut().unwrap().needs.water = 9997;
    assert_eq!(hint(&d), "E 打开箱子");
    d.world.survival.as_mut().unwrap().needs.water = 6000;
    assert_eq!(
        hint(&d),
        "E 打开箱子    U 饮水（饮用水）+40.00% · 溢出 10.00%"
    );
    d.world.calendar.as_mut().unwrap().0 = GameMode::Sandbox;
    assert_eq!(hint(&d), "E 打开箱子");
}

#[test]
fn portion_uses_login_effect_and_distinguishes_a_single_unit_from_full() {
    use crate::vitals::{preview, recommend};
    let mut d = Driver::new();
    let mut rows: Vec<_> = d
        .world
        .item_registry
        .take()
        .unwrap()
        .iter()
        .cloned()
        .collect();
    rows.iter_mut().find(|i| i.id == RATION).unwrap().effect =
        Some(exa_protocol::UseEffect::Food(1234));
    d.world.item_registry = Some(rows.try_into().unwrap());
    d.world.inventory.slots[0] = Some(InventoryEntry {
        item_id: RATION.into(),
        quantity: 1,
        instance: None,
    });
    let f = frame(&d.game, &d.world, false, 1);
    let s = readings::stack(&f, 0).unwrap();
    for (food, label, show) in [
        (10000, "饱食已满 · 不消耗", false),
        (9999, "饱食 +0.01% · 溢出 12.33%", false),
        (8767, "饱食 +12.33% · 溢出 0.01%", false),
        (8766, "饱食 +12.34%", true),
        (0, "饱食 +12.34%", true),
    ] {
        let p = s
            .portion(&NeedsView {
                food,
                water: 10000,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(preview(p), label);
        assert_eq!(recommend(p), show);
    }
}

#[test]
fn cooldown_receipts_are_historical_and_never_rearm_on_repeated_snapshots() {
    use crate::vitals::{duration, receipt};
    for (s, label) in [
        (1, "1 秒"),
        (59, "59 秒"),
        (60, "1 分钟"),
        (61, "1 分 1 秒"),
        (1800, "30 分钟"),
    ] {
        assert_eq!(duration(s), label);
    }
    assert_eq!(
        receipt("还需 1799 秒才能领取。"),
        "出生区 K 补给 · 申请时还需 29 分 59 秒"
    );
    assert_eq!(
        receipt("此处还需等待 ? 秒才能采果。"),
        "此处还需等待 ? 秒才能采果。"
    );
    let mut d = Driver::new();
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.request_id = 1;
    n.feedback = "此处还需等待 600 秒才能采果。".into();
    n.forage_in = 299;
    d.idle();
    assert!(d
        .labels
        .contains("上次采集点 · 当时需等 10 分钟（含个人冷却）"));
    d.world.body.position[0] += 16.;
    let mut view = View::new(&d.game, d.panel, &d.settings);
    view.gather = Some(Gather::Berries);
    for (left, expected) in [
        (299, "个人采果还需 4 分 59 秒"),
        (1, "个人采果还需 1 秒"),
        (0, "H 采野果"),
    ] {
        d.world.survival.as_mut().unwrap().needs.forage_in = left;
        let f = frame(&d.game, &d.world, false, 1);
        assert_eq!(readings::interaction(&f, &view), expected);
    }
    d.time += 3.;
    d.idle();
    assert!(!d.labels.contains("上次采集点"));
}

#[test]
fn gathering_distinguishes_surface_targets_and_personal_cooldown() {
    let mut d = Driver::new();
    let hint = |d: &Driver, gather, target| {
        let f = frame(&d.game, &d.world, false, 1);
        let mut v = View::new(&d.game, d.panel, &d.settings);
        v.gather = gather;
        v.target = target;
        readings::interaction(&f, &v)
    };
    let water = Some(Gather::Drink);
    let berries = Some(Gather::Berries);
    for level in [10_000, 9997, 9501] {
        d.world.survival.as_mut().unwrap().needs.water = level;
        assert!(!hint(&d, water, None).contains("H 饮水"));
    }
    d.world.survival.as_mut().unwrap().needs.water = 9500;
    assert!(
        hint(&d, water, None).contains("水面 · H 饮水"),
        "Missing surface target"
    );
    let chest = hint(&d, water, Some(Target::Container([1, 2, 3])));
    assert!(
        chest.contains("E 打开容器") && !chest.contains("水面"),
        "Container lost priority"
    );
    assert!(
        hint(&d, berries, None).contains("H 采野果"),
        "Missing forage shortcut"
    );
    d.world.survival.as_mut().unwrap().needs.forage_in = 12;
    let cooldown = hint(&d, berries, None);
    assert!(
        cooldown.contains("采果还需 12 秒") && !cooldown.contains("H 采野果"),
        "Stale forage shortcut"
    );
    assert!(!hint(&d, None, None).contains("采果"), "Stale forage timer");
}

#[test]
fn public_bag_hint_uses_only_the_first_reachable_marker() {
    let mut d = Driver::new();
    let marker = |id, stacks, reachable| exa_protocol::RemainsView {
        id,
        position: [1., 2., 3.],
        stacks,
        reachable,
    };
    d.world.survival.as_mut().unwrap().remains =
        vec![marker(1, 4, false), marker(2, 9, true), marker(3, 12, true)];
    let text = |d: &Driver| {
        let f = frame(&d.game, &d.world, false, 1);
        readings::interaction(&f, &View::new(&d.game, d.panel, &d.settings))
    };
    assert!(
        text(&d) == "G 拾取遗物包 · 9 格",
        "Expected nine occupied relic slots"
    );
    d.world.survival.as_mut().unwrap().remains.remove(1);
    assert!(
        text(&d) == "G 拾取遗物包 · 12 格",
        "Expected twelve occupied relic slots"
    );
    d.world.survival.as_mut().unwrap().remains.pop();
    assert!(text(&d).is_empty());
}

#[test]
fn session_warning_expires_without_replaying_after_panels_or_blur() {
    let mut d = Driver::new();
    let warning = "设备中仍有物料，不能拆除";
    d.redraw = true;
    d.world.container_error = warning.into();
    d.idle();
    assert_eq!(d.labels.matches(warning).count(), 1);
    d.time += 3.1;
    d.idle();
    assert!(!d.labels.contains(warning));
    d.world.container_error.clear();
    d.idle();
    d.world.container_error = warning.into();
    d.idle();
    assert!(d.labels.contains(warning));
    d.focused = false;
    d.idle();
    d.focused = true;
    d.idle();
    assert!(!d.labels.contains(warning));
    d.panel = Panel::Inspection;
    d.world.container_error = "Rejected in panel".into();
    d.idle();
    d.panel = Panel::None;
    d.idle();
    assert!(!d.labels.contains("Rejected in panel"));
    d.world.container_error = warning.into();
    d.idle();
    assert!(d.labels.contains(warning));
    d.generation += 1;
    d.idle();
    assert!(!d.labels.contains(warning));
}

#[test]
fn first_text_replaces_the_hint_immediately_and_sends_once() {
    for event in [
        Event::Text("w7".into()),
        Event::Paste("w7".into()),
        Event::Ime(ImeEvent::Commit("w7".into())),
    ] {
        let mut d = Driver::new();
        d.open(Open::Journal);
        assert!(
            d.labels.contains("输入消息或 /help"),
            "Missing chat placeholder"
        );
        assert!(d.send(vec![event]).request.is_none());
        assert!(d.labels.lines().any(|line| line == "w7"));
        assert!(
            !d.labels.contains("输入消息或 /help"),
            "Unexpected chat placeholder"
        );
        assert_eq!(d.hud.journal.draft, "w7");
        assert!(d.labels.contains("玩家 27 · 生存 第 1 代"));
        assert!(d.ctx.memory(|m| m.has_focus(d.hud.edit_id())));
        d.redraw = true;
        let request = d.send(key(Key::Enter)).request.unwrap();
        assert!(matches!(request.action, Action::Chat(t) if t == "w7"));
        d.idle();
        assert!(
            d.labels.contains("输入消息或 /help"),
            "Chat placeholder did not return"
        );
    }
}

#[test]
fn slash_ime_and_enter_emit_one_scoped_request_even_on_relayout() {
    let mut d = Driver::new();
    d.open(Open::Slash);
    assert_eq!(d.hud.journal.draft, "/");
    let mut events = key(Key::W);
    events.extend(key(Key::Num3));
    events.push(Event::Text("wasd3".into()));
    events.push(Event::Ime(ImeEvent::Preedit {
        text: "pin".into(),
        active_range_chars: None,
    }));
    assert!(d.send(events).request.is_none());
    assert!(d.hud.journal.composing);
    let mut commit = vec![Event::Ime(ImeEvent::Commit("林间".into()))];
    commit.extend(key(Key::Enter));
    assert!(d.send(commit).request.is_none());
    assert!(
        d.hud.journal.draft == "/wasd3林间",
        "Draft lost mixed input"
    );
    assert!(d.ctx.memory(|m| m.has_focus(d.hud.edit_id())));
    d.redraw = true;
    let expected = d.game.frame().scope;
    let out = d.send(key(Key::Enter));
    assert_eq!(out.cue, Some(Cue::Click));
    let request = out.request.unwrap();
    assert_eq!(request.scope, expected);
    assert!(
        matches!(&request.action, Action::Chat(t) if t == "/wasd3林间"),
        "Chat action did not preserve mixed input"
    );
    assert!(d.hud.journal.draft.is_empty());
    assert!(d.world.log.is_empty());
    assert!(!d.hud.notice.contains("成功"), "Premature success notice");
    assert_eq!(d.send(key(Key::Enter)).cue, None);
    let _ = d.game.focus(false);
    assert_eq!(
        request.dispatch(&mut d.hud, &mut d.game).dispatch,
        Some(Err(CommandError::Stale))
    );
}

#[test]
fn command_boundary_and_scope_change_during_pointer_press() {
    let mut d = Driver::new();
    d.open(Open::Slash);
    let mut batch = vec![Event::Text("help".into())];
    batch.extend(key(Key::Enter));
    batch.push(Event::Text("下一条".into()));
    let req = d.send(batch).request.unwrap();
    assert!(matches!(req.action, Action::Chat(t) if t == "/help"));
    d.idle();
    assert!(d.hud.journal.draft == "下一条", "New draft was overwritten");
    assert!(d.button(3, true).request.is_none());
    let _ = d.game.set_ui(controller::Ui::default());
    let stale = d.button(3, false);
    assert!(stale.consumed && stale.request.is_none());
    assert!(d.hud.journal.draft.is_empty());
}

#[test]
fn live_overlay_reserves_warnings_and_pause_owns_escape() {
    let mut d = Driver::new();
    d.world.hp = 2;
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.thermal.damage_in = 2;
    n.wounds[0].bleeding = 1;
    d.pixels = [960, 600];
    d.dpi = 2.;
    for panel in [Panel::Inventory, Panel::Body, Panel::Chest, Panel::Craft] {
        d.panel = panel;
        d.idle();
        let body = d.content.unwrap();
        assert!(!d.hud.regions[0].intersects(body));
        assert!(d.labels.contains("HP 2/100"));
        assert!(
            d.labels.contains("失温") && d.labels.contains("流血"),
            "Missing cold or bleeding alert"
        );
    }
    d.panel = Panel::None;
    let _ = d.game.set_ui(d.menu.pause().unwrap());
    let out = d.send(key(Key::Escape));
    assert!(out.ui.is_none() && out.request.is_none() && out.cue.is_none());
    assert!(!d.menu.visible());
    assert!(d.hud.regions.is_empty());
}

#[test]
fn log_pages_preserve_draft_and_close_consumes_last_click() {
    let mut d = Driver::new();
    d.pixels = [960, 600];
    d.dpi = 2.;
    d.settings.scale = UiScale::Percent125;
    d.world.log = (0..8)
        .map(|turn| LogEntry {
            text: "这是一条很长的行动记录".repeat(12),
            color: 0xBEC9B2,
            turn,
        })
        .collect();
    d.open(Open::Journal);
    d.idle();
    let _ = d.send(vec![Event::Text("WASD 9".into())]);
    let bottom = d.hud.journal.offset;
    assert!(bottom > 0.);
    let _ = d.send(key(Key::PageUp));
    assert!(d.hud.journal.offset < bottom);
    let up = d.hud.journal.offset;
    d.idle();
    assert_eq!(d.hud.journal.offset, up);
    let _ = d.send(key(Key::PageDown));
    assert!(d.hud.journal.offset > up);
    assert_eq!(d.hud.journal.draft, "WASD 9");
    let b = &d.hud.journal.buttons;
    assert!(b[4].bottom() < b[2].top() && b[2].right() < b[3].left());
    let out = d.click(0);
    assert!(out.consumed);
    assert_eq!(out.ui.unwrap().panel, Panel::Inventory);
    assert!(!d.ctx.memory(|m| m.has_focus(d.hud.edit_id())));
    d.open(Open::Journal);
    assert_eq!(d.hud.journal.draft, "WASD 9");
    d.settings.ui_sound = false;
    let sent = d.click(3);
    assert!(matches!(sent.request.unwrap().action, Action::Chat(t) if t == "WASD 9"));
    assert_eq!(sent.cue, None);
    let out = d.send(key(Key::Escape));
    assert!(out.consumed);
    assert_eq!(out.ui.unwrap().panel, Panel::None);
    let click = input::Event::Button(Button::Left, Edge::Press);
    assert_eq!(d.game.event(click, out.consumed), Effects::default());
    assert_eq!(d.game.capture(), Capture::Free);
}

#[test]
fn utf8_limit_blur_and_reconnect_discard_private_input() {
    let mut d = Driver::new();
    d.open(Open::Journal);
    let _ = d.send(vec![Event::Text("   ".into())]);
    assert!(d.send(key(Key::Enter)).request.is_none());
    let _ = d.send(vec![Event::Text("字".repeat(171))]);
    assert!(!d.hud.journal.valid());
    assert!(d.click(3).request.is_none());
    assert!(d.send(key(Key::Enter)).request.is_none());
    let id = d.hud.edit_id();
    d.focused = false;
    let _ = d.game.focus(false);
    assert_eq!(d.send(key(Key::Enter)).ui.unwrap().panel, Panel::None);
    assert!(d.hud.journal.draft.is_empty());
    assert!(!d.ctx.memory(|m| m.has_focus(id)));
    d.focused = true;
    let _ = d.game.focus(true);
    d.idle();
    d.open(Open::Journal);
    let _ = d.send(vec![Event::Text("私密".into())]);
    d.generation += 1;
    assert!(d.send(key(Key::Enter)).request.is_none());
    assert!(!d.hud.journal.open && d.hud.journal.draft.is_empty());
    d.open(Open::Journal);
    let _ = d.send(vec![Event::Text("新连接".into())]);
    d.world.player_id += 1;
    d.idle();
    assert!(d.hud.journal.draft.is_empty());
    let _ = d.game.disconnect();
    let _ = d.hud.sync(&d.ctx, &d.game.frame(), true);
    assert!(d.hud.owner.is_none() && d.hud.regions.is_empty());
}

#[test]
fn successor_needs_a_fresh_click_and_an_authoritative_life_change() {
    let mut d = Driver::new();
    d.open(Open::Journal);
    let _ = d.send(vec![Event::Text("旧消息".into())]);
    let s = d.world.survival.as_mut().unwrap();
    s.death_cause = Some(DeathCause::Dehydration);
    s.life.died_at = Some(WorldClock::default());
    d.world.hp = 0;
    assert!(d.send(key(Key::Enter)).request.is_none());
    assert!(d.hud.journal.draft.is_empty() && d.hud.regions.is_empty());
    assert!(
        d.labels.contains("第 1 代结束 · 脱水"),
        "Missing cause of death"
    );
    assert!(
        d.labels.contains("第 1 天 08:00") && d.labels.contains("流血 0 处"),
        "Wrong initial clock or wound count"
    );
    d.redraw = true;
    let out = d.click(0);
    assert_eq!(out.cue, Some(Cue::Click));
    let req = out.request.unwrap();
    assert!(matches!(req.action, Action::Successor));
    assert!(
        d.world.dead() && d.hud.notice.contains("等待"),
        "Dead player missing wait notice"
    );
    assert!(d.click(0).request.is_none());
    d.time += 4.;
    d.world.container_error = "出生点暂时被占用，请稍后重试。".into();
    d.idle();
    assert!(d.labels.contains(&d.world.container_error));
    assert!(d.button(0, true).request.is_none());
    d.world.survival.as_mut().unwrap().life.generation += 1;
    assert!(d.button(0, false).request.is_none());
    assert_eq!(
        req.dispatch(&mut d.hud, &mut d.game).dispatch,
        Some(Err(CommandError::Stale))
    );
    assert!(matches!(d.click(1).request.unwrap().action, Action::Home));
    d.world.survival.as_mut().unwrap().life.died_at = None;
    d.world.hp = 100;
    d.idle();
    assert!(!d.hud.consumes(None));
    assert!(d.hud.notice.is_empty());
}

#[test]
fn demo_journal_is_read_only_and_hud_does_not_capture() {
    let mut d = Driver::new();
    d.demo = true;
    d.idle();
    let f = d.game.frame();
    assert!(d.hud.open(&f, f.scope, Open::Slash).is_none());
    assert!(d.hud.open(&f, Scope::default(), Open::Journal).is_none());
    let hit = d.hud.regions[0].center();
    let click = input::Event::Button(Button::Left, Edge::Press);
    let _ = d.game.event(click, d.hud.consumes(Some(hit)));
    assert_eq!(d.game.capture(), Capture::Free);
    assert_eq!(d.game.event(click, false), Effects::default());
    assert_eq!(d.game.capture(), Capture::Captured);
    d.open(Open::Journal);
    assert_eq!(d.game.capture(), Capture::Free);
    let _ = d.send(vec![Event::Text("123".into())]);
    assert!(d.send(key(Key::Enter)).request.is_none());
    assert!(d.hud.journal.draft.is_empty());
    assert!(d.send(key(Key::Tab)).consumed);
}

#[test]
fn danger_order_temperature_and_recovery_follow_owner() {
    let mut d = Driver::new();
    let mut n = NeedsView {
        food: 7200,
        water: 0,
        damage_in: 5,
        ..Default::default()
    };
    n.thermal.temperature = 3299;
    n.thermal.cold = Cold::Severe;
    n.thermal.damage_in = 1;
    n.thermal.change = -2;
    n.thermal.shelter = Shelter::Enclosed;
    n.wounds[0].bleeding = 2;
    n.rest = Some(RestView {
        action_id: 1,
        remaining_seconds: 158,
        healing_blocked: true,
        heal_in: 0,
    });
    d.world.hp = 1;
    d.world.survival.as_mut().unwrap().needs = n.clone();
    assert!(
        d.alerts()
            == [
                "失温 · 1 秒后扣血    脱水 · 5 秒后扣血",
                "流血 · 先结束短休"
            ],
        "Wrong cold and bleeding alert order"
    );
    d.world.survival.as_mut().unwrap().needs.damage_in = 1;
    assert!(
        d.alerts()[0].starts_with("脱水"),
        "Expected dehydration first"
    );
    d.world.hp = 30;
    assert!(
        d.alerts()
            == [
                "流血 · 先结束短休",
                "脱水 · 1 秒后扣血    失温 · 1 秒后扣血"
            ],
        "Wrong bleeding and low health alert order"
    );
    assert!(
        readings::thermal(&n) == "32°C ↓ 严重失温  庇护",
        "Wrong temperature, trend or shelter status"
    );
    n.thermal.change = 1;
    assert!(readings::thermal(&n).contains('↑'));
    d.idle();
    assert!(
        d.labels.contains("暂停回血"),
        "Missing recovery pause notice"
    );
}

#[test]
fn free_hint_leaves_the_view_center_and_meter_clear() {
    let mut d = Driver::new();
    let _ = theme::fonts::install_windows(&d.ctx);
    d.redraw = true;
    for (pixels, dpi) in [
        ([1920, 1080], 1.),
        ([1280, 800], 1.),
        ([1280, 800], 1.25),
        ([1280, 800], 1.5),
        ([960, 600], 2.),
        ([720, 480], 1.5),
    ] {
        d.pixels = pixels;
        d.dpi = dpi;
        let mut hint = None;
        let _ = d.layout(vec![], None, |out| {
            for shape in &out.shapes {
                if let egui::Shape::Text(t) = &shape.shape {
                    if t.galley.text().starts_with("左键开始控制视角") {
                        assert!(!t.galley.elided);
                        assert!(hint.replace(shape.clip_rect).is_none());
                    }
                }
            }
        });
        let hint = hint.expect("Missing free camera shortcut");
        let center = Pos2::new(pixels[0] as f32, pixels[1] as f32) / (2. * dpi);
        assert!(!d.hud.consumes(Some(center)));
        assert!(hint.top() > center.y && d.hud.consumes(Some(hint.center())));
        if pixels == [1280, 800] && dpi <= 1.25 {
            assert!(hint.top() * dpi > 525.);
        }
    }
}

#[test]
fn hotbar_hover_preserves_hit_regions_and_the_selected_worn_warning() {
    let mut d = Driver::new();
    d.settings.scale = UiScale::Percent125;
    d.world.inventory.slots[0] = Some(InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [1; 16],
            durability: 12,
        }),
    });
    d.world.inventory.slots[8] = Some(InventoryEntry {
        item_id: RATION.into(),
        quantity: 2,
        instance: None,
    });
    for pixels in [[1280, 800], [961, 601]] {
        d.pixels = pixels;
        d.idle();
        d.time += 3.;
        d.idle();
        let regions = d.hud.regions.clone();
        let bar = *regions.iter().find(|r| r.width() == 610.).unwrap();
        let last = bar.right_center() - vec2(bar.width() / 18., 0.);
        assert!(d.hud.consumes(Some(last)));
        let mut rows = Vec::new();
        let out = d.layout(vec![Event::PointerMoved(last)], None, |output| {
            for shape in &output.shapes {
                if let egui::Shape::Text(t) = &shape.shape {
                    let label = t.galley.text();
                    if label.starts_with("左键开始控制视角")
                        || label.contains("耐久 12/60")
                        || label.contains("口粮  ·  ×2")
                    {
                        rows.push(shape.clip_rect);
                    }
                }
            }
        });
        assert_eq!(rows.len(), 3);
        rows.sort_by(|a, b| a.top().total_cmp(&b.top()));
        assert!(rows.windows(2).all(|pair| pair[0].bottom() < pair[1].top()));
        assert!(rows[2].bottom() < bar.top());
        assert!(out.request.is_none() && out.ui.is_none() && out.cue.is_none());
        assert_eq!(d.hud.regions, regions);
        assert!(d.labels.contains("耐久 12/60"), "Missing hotbar durability");
        assert!(d.labels.contains("口粮  ·  ×2"), "Missing ration count");
        assert_eq!(d.world.inventory.selected, 0);
    }
}

#[test]
fn worn_threshold_long_names_and_feedback_on_small_scaled_screens() {
    let mut d = Driver::new();
    let _ = theme::fonts::install_windows(&d.ctx);
    d.world.inventory.slots[0] = Some(InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [4; 16],
            durability: 1,
        }),
    });
    d.world.inventory.slots[1] = Some(InventoryEntry {
        item_id: "遗留物品".repeat(30),
        quantity: 64,
        instance: None,
    });
    d.world.inventory.slots[8] = Some(InventoryEntry {
        item_id: RATION.into(),
        quantity: 2,
        instance: None,
    });
    let f = frame(&d.game, &d.world, false, d.generation);
    assert!(
        readings::heading(&f, None) == "第 1 天  08:00",
        "Wrong clock"
    );
    let cap = readings::stack(&f, 0)
        .unwrap()
        .definition
        .unwrap()
        .durability_max
        .unwrap();
    d.world.inventory.slots[0]
        .as_mut()
        .unwrap()
        .instance
        .as_mut()
        .unwrap()
        .durability = cap / 5;
    let f = frame(&d.game, &d.world, false, d.generation);
    assert!(readings::stack(&f, 0).unwrap().worn());
    d.world.hp = 1;
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.feedback = "使用补给".repeat(64);
    n.request_id = 123;
    n.near_spawn = true;
    n.wounds[0].bleeding = 3;
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    for (pixels, dpi) in [([1280, 800], 1.), ([960, 600], 2.), ([720, 480], 1.5)] {
        d.pixels = pixels;
        d.dpi = dpi;
        d.settings.scale = UiScale::Percent125;
        assert_eq!(d.send(vec![]).cue, None);
        assert!(d.hud.feedback.hurt_until > d.time);
        assert!(!d.hud.consumes(Some(Pos2::new(0., 0.))));
    }
    d.time += 4.;
    d.idle();
    assert!(d.labels.contains("耐久"), "Missing durability label");
    assert!(!d.labels.contains("使用补给"), "Unexpected supply shortcut");
    let mut warning = None;
    let _ = d.layout(vec![], None, |out| {
        warning = out.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text().contains("耐久") => {
                Some(shape.clip_rect.center())
            }
            _ => None,
        });
    });
    assert!(d.hud.consumes(warning));
    assert!(d.hud.feedback.held_until < d.time && d.hud.feedback.hurt_until < d.time);
    d.world.inventory.selected = 8;
    d.idle();
    assert!(d.labels.contains("饱食 +2.00% · 溢出 43.00%"));
    assert!(!d.labels.contains("U 进食"));
    d.world.survival.as_mut().unwrap().needs.food = 4000;
    d.time += 2.;
    d.idle();
    assert!(!d.hud.consumes(warning));
    assert!(!d.labels.contains("耐久") && d.labels.contains("U 进食"));
}

#[test]
fn utility_requires_a_live_survival_player_and_matching_unblocked_slot() {
    use exa_protocol::EquipmentKind::*;
    for kind in [Pump, Generator, Cable, WaterIntake, WaterPurifier] {
        assert!(utility::candidate(Some(kind), kind, None));
        assert!(
            !utility::candidate(Some(kind), kind, Some("占用")),
            "Blocked placement offered utility advice"
        );
        assert!(!utility::candidate(Some(Tank), kind, None));
        assert!(!utility::candidate(None, kind, None));
    }
    for kind in [Tank, Pipe, Valve] {
        assert!(!utility::candidate(Some(kind), kind, None));
    }
    let mut d = Driver::new();
    let mut f = frame(&d.game, &d.world, false, d.generation);
    assert!(utility::eligible(&f));
    f.connected = false;
    assert!(!utility::eligible(&f));
    f.connected = true;
    f.demo = true;
    assert!(!utility::eligible(&f));
    f.demo = false;
    f.seat_pending = true;
    assert!(!utility::eligible(&f));
    let live = |d: &Driver| utility::eligible(&frame(&d.game, &d.world, false, d.generation));
    d.world.ready = false;
    assert!(!live(&d));
    d.world.ready = true;
    d.world.calendar.as_mut().unwrap().0 = GameMode::Sandbox;
    assert!(!live(&d));
    d.world.calendar.as_mut().unwrap().0 = GameMode::Survival;
    d.world.survival.as_mut().unwrap().life.generation = 0;
    assert!(!live(&d));
    d.world.survival.as_mut().unwrap().life.generation = 2;
    d.world.survival.as_mut().unwrap().life.died_at = Some(Default::default());
    assert!(!live(&d));
    d.world.survival.as_mut().unwrap().life.died_at = None;
    assert!(live(&d));
}

#[test]
fn utility_rows_fit_between_feedback_sight_and_held_item_and_expire() {
    const WATER: &str = "近区已邻接常压罐，未找到可用水源，请检查正下方、同层或岸边。";
    const POWER: &str = "近区推断（范围外接线未知，以服务端为准）· 相邻电缆 2 段，同网可见 4 台发电机，开启且有燃料 2 台。";
    let mut d = Driver::new();
    let fonts = theme::fonts::install_windows(&d.ctx);
    eprintln!("station HUD system fonts {fonts:?}");
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    assert_eq!(d.game.capture(), Capture::Captured);
    d.world.survival.as_mut().unwrap().needs.feedback = "已领取补给".into();
    d.redraw = true;
    let hint = || Hint {
        text: "取水机 · 右键建造",
        invalid: false,
    };
    let examples = "#18446744073709551615 开启 18446744073709551615 mJ、".repeat(3);
    let sample = || Utility {
        water: Some(WATER.into()),
        power: format!("{POWER}{examples} 等"),
    };
    for (pixels, dpi) in [
        ([1280, 800], 1.),
        ([1280, 800], 1.25),
        ([800, 500], 1.),
        ([800, 500], 1.25),
        ([720, 480], 1.5),
    ] {
        d.pixels = pixels;
        d.dpi = dpi;
        d.settings.scale = UiScale::Auto;
        let mut rows = Vec::new();
        let _ = d.layout(vec![], Some((hint(), Some(sample()))), |out| {
            for s in &out.shapes {
                let egui::Shape::Text(t) = &s.shape else {
                    continue;
                };
                let text = t.galley.text();
                if text == WATER || text.starts_with("近区推断") {
                    let r = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(s.clip_rect.contains_rect(r), "{pixels:?} {r:?}");
                    assert!(!t.galley.elided);
                    rows.push((text.to_owned(), r, t.galley.rows.len()));
                }
            }
        });
        assert!(
            d.labels.contains("已领取补给") && d.labels.contains(hint().text),
            "Supply receipt obscured the placement hint"
        );
        assert_eq!(
            rows.len(),
            2,
            "Expected both utility hints at {pixels:?}, scale {dpi}"
        );
        assert_eq!(rows[0].0, WATER);
        assert!(rows[1].0 == sample().power || rows[1].0 == format!("{POWER}…"));
        assert!(rows[0].1.bottom() <= rows[1].1.top() + 0.01);
        for (_, rect, _) in &rows {
            assert!(d.hud.regions.iter().all(|r| !r.intersects(*rect)));
        }
        if pixels == [1280, 800] {
            assert_eq!(rows[1].0, sample().power);
            assert!(rows[1].2 > 1);
        }
    }
    let cable = Utility {
        water: None,
        power: POWER.replace("2 段", "1 段"),
    };
    let _ = d.layout(vec![], Some((hint(), Some(cable))), |_| {});
    assert!(
        d.labels.contains("相邻电缆 1 段") && !d.labels.contains(WATER),
        "Wrong cable count or unexpected water hint"
    );
    d.idle();
    assert!(
        !d.labels.contains("近区"),
        "Unexpected nearby network details"
    );
    let blocked = Hint {
        text: "取水机 · 位置被占用",
        invalid: true,
    };
    let _ = d.layout(vec![], Some((blocked, None)), |_| {});
    assert!(
        d.labels.contains("位置被占用") && !d.labels.contains("近区"),
        "Missing obstruction or stale network hint"
    );
    d.focused = false;
    let _ = d.layout(vec![], Some((hint(), Some(sample()))), |_| {});
    assert!(!d.labels.contains("近区"), "Network hint remained visible");
    d.focused = true;
    d.panel = Panel::Inventory;
    let _ = d.layout(vec![], Some((hint(), Some(sample()))), |_| {});
    assert!(!d.labels.contains("近区"), "Network hint remained visible");
    d.panel = Panel::None;
    d.generation += 1;
    d.world.survival.as_mut().unwrap().life.generation += 1;
    d.idle();
    assert!(!d.labels.contains("近区"), "Network hint remained visible");
}

#[test]
fn hotbar_and_caption_use_the_same_local_name_until_the_caption_expires() {
    let mut d = Driver::new();
    let _ = theme::fonts::install_windows(&d.ctx);
    for (id, expected) in [
        ("exa:vehicle/frame", "车架"),
        ("exa:vehicle/axle", "轮轴"),
        ("exa:vehicle/seat", "驾驶座"),
        ("exa:vehicle/engine", "动力机"),
        ("exa:vehicle/cargo_box", "货箱"),
        ("exa:pump", "泵"),
        ("exa:utility/generator", "燃料发电机"),
        ("exa:utility/cable", "电缆"),
        ("exa:utility/intake", "取水机"),
        ("exa:utility/purifier", "净水器"),
        ("exa:field_supplies", "野外补给"),
        ("exa:supplies", "补给品"),
        ("legacy:Field supplies", "Field supplies"),
    ] {
        d.world.inventory.slots[0] = Some(InventoryEntry {
            item_id: id.to_owned(),
            quantity: 2,
            instance: None,
        });
        d.idle();
        let visible = |s: &str| s == expected;
        let caption = format!("{expected}  ·  ×2");
        assert!(
            d.labels.lines().any(visible),
            "Missing hotbar label for {id}"
        );
        assert!(d.labels.contains(&caption), "Missing caption for {id}");
        assert!(!d.labels.contains("U 进食") && !d.labels.contains("耐久"));
        d.time += 2.;
        d.idle();
        assert!(d.labels.lines().any(visible));
        assert!(!d.labels.contains(&caption));
    }
}

fn pit_driver() -> Driver {
    use exa_native_client::industry::{BlockHint, Blocked, Placement};
    use exa_protocol::{AIR, STONE};
    let mut d = Driver::new();
    d.world.body.position = [4.5, 2., 4.5];
    d.world.body.grounded = true;
    d.world.terrain.apply_chunk([0; 3], &[AIR; 4096]);
    d.world.terrain.set([4, 1, 4], STONE);
    for y in 2..=3 {
        for cell in [[3, y, 4], [5, y, 4], [4, y, 3], [4, y, 5]] {
            d.world.terrain.set(cell, STONE);
        }
    }
    d.block = Some(BlockHint {
        cell: [4, 1, 4],
        block: STONE,
        harvest: Some(Harvest::Available),
        place: Some(Placement {
            cell: [4, 2, 4],
            block: STONE,
            blocked: Some(Blocked::SelfCollision),
        }),
    });
    d.idle();
    assert!(!d.labels.contains("挖台阶"));
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    d.world.container_error = "不能在玩家或角色身体内放置方块。".into();
    d.world.inventory.slots[0] = Some(InventoryEntry {
        item_id: "exa:stone".into(),
        quantity: 3,
        instance: None,
    });
    d
}

#[test]
fn narrow_pit_tip_is_once_per_life_and_preserves_the_rejection() {
    let mut d = pit_driver();
    d.idle();
    assert!(
        d.labels.contains("挖台阶")
            && d.labels.contains("角色挡住了位置")
            && d.labels.contains("暂不可放"),
        "{}",
        d.labels
    );
    d.time += 9.;
    d.idle();
    assert!(!d.labels.contains("挖台阶"));
    d.generation += 1;
    d.world.hp = 20;
    d.idle();
    assert!(!d.labels.contains("挖台阶"));
    d.world.hp = 100;
    d.idle();
    assert!(d.labels.contains("挖台阶"));
}
