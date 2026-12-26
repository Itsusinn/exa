//! Start isolated single-player through Controller with the default seed. Keep window, audio and pointer virtual.
use super::*;
use exa_protocol::{Profession, TICKS_PER_SECOND};
use std::{
    thread,
    time::{Duration, Instant},
};

const PINE: &str = "exa:pine_wood";
const SAW: &str = "exa:plank_from_pine_log";

fn wait(g: &mut Controller, done: impl Fn(&Controller) -> bool) {
    let until = Instant::now() + Duration::from_secs(45);
    loop {
        let _ = g.tick(0.);
        if done(g) {
            return;
        }
        let f = g.frame();
        assert!(
            Instant::now() < until
                && !matches!(f.flow, Flow::Home | Flow::Exited)
                && !f.world.dead(),
            "Session wait failed: {f:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn count(g: &Controller, id: &str) -> u32 {
    g.frame()
        .world
        .inventory
        .iter()
        .filter(|e| e.item_id == id)
        .map(|e| e.quantity)
        .sum()
}

// Follow the M2f spawn route to the pine and harvest one block.
fn harvest(g: &mut Controller) {
    let _ = g.event(
        input::Event::Button(input::Button::Left, Edge::Press),
        false,
    );
    let _ = g.event(
        input::Event::Button(input::Button::Left, Edge::Release),
        true,
    );
    let yaw = g.camera().unwrap().view.yaw;
    let _ = g.event(
        input::Event::Motion {
            dx: -f64::from(yaw) / 0.0025,
            dy: 0.,
        },
        false,
    );
    for key in [Key::W, Key::D] {
        let event = |edge| input::Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: Default::default(),
        };
        let _ = g.event(event(Edge::Press), false);
        for _ in 0..14 {
            let _ = g.tick(1. / TICKS_PER_SECOND as f32);
            thread::sleep(Duration::from_millis(36));
        }
        let _ = g.event(event(Edge::Release), true);
    }
    let _ = g.tick(1. / TICKS_PER_SECOND as f32);
    pine_log(g, 1);
}

fn pine_log(g: &mut Controller, n: u32) {
    let [x, eye, z] = g.camera().unwrap().eye;
    let (dx, dz) = (40.01 - x, 26.5 - z);
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let ready = tick(g) + 6;
    wait(g, |g| tick(g) >= ready);
    let result = g.dispatch(
        g.frame().scope,
        Command::EditBlock {
            yaw: dx.atan2(-dz),
            pitch: (24.5 + n as f32 - eye).atan2(dx.hypot(dz)),
            place: false,
        },
    );
    assert_eq!(result.dispatch, Some(Ok(())));
    wait(g, |g| {
        count(g, PINE) == n
            && matches!(
                g.action_notice(),
                Some((_, controller::ActionNotice::Inventory(_)))
            )
    });
    eprintln!("gathered pine at {:?}", g.frame().world.body.position);
}

fn receipt(g: &mut Controller, id: u64, event: Event) {
    wait(g, |g| {
        let v = g.craft_state();
        v.pending_id.is_none()
            && v.event == Some(event)
            && v.owner.unwrap().result.as_ref().unwrap().request_id == id
    });
    eprintln!(
        "receipt #{id} {event:?}, inventory revision {}, skills {:?}",
        g.frame().world.inventory.revision,
        g.craft_state().owner.unwrap().progression
    );
}

impl Driver {
    fn open_craft(&mut self) {
        assert_eq!(
            tap(&mut self.game, Key::Tab, false).command,
            input::Command::Open(Panel::Inventory)
        );
        let _ = self.game.set_ui(controller::Ui {
            panel: Panel::Inventory,
            ..Default::default()
        });
        let mut bag = crate::inventory::State::default();
        let intent = tap(&mut self.game, Key::C, false);
        assert!(bag.intent(Panel::Inventory, intent).is_none());
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            ..Default::default()
        };
        let frame = self.game.frame();
        let mut pass = bag.begin(&self.game, Panel::Inventory, &mut raw, true);
        let view = hud::View::new(&self.game, pass.panel(), &self.settings);
        let mut overlay = self.hud.begin(&self.ctx, &frame, &mut raw, view);
        let output = self.menu.run_with(&self.ctx, raw, &frame, |ui| {
            let area = overlay.show(ui).unwrap();
            pass.show(ui, area, &overlay);
        });
        output.full.drop_without_applying_deltas();
        assert!(!overlay.finish(&self.ctx).consumed);
        let out = pass.finish();
        assert_eq!(out.scope, frame.scope);
        assert_eq!(out.ui.unwrap().panel, Panel::Craft);
        let _ = self.game.set_ui(Crafting::ui());
        self.idle();
    }

    fn submit(&mut self, key: Button) {
        let out = self.click(key);
        let effects = out
            .request
            .unwrap()
            .dispatch(&mut self.page, &mut self.game);
        assert_eq!(effects.dispatch, Some(Ok(())));
        self.idle();
    }

    fn prepare_plank(&mut self) -> Action {
        let rows = self.game.craft_catalog().unwrap();
        let index = rows.iter().position(|r| r.id == SAW).unwrap();
        let prepare = rows[index].prepare.unwrap();
        let row = Button::Row(index);
        for _ in 0..48 {
            if self.rect(row).height() > 18. {
                break;
            }
            let _ = self.key(Key::F6, false, egui::Key::F6);
            self.idle();
        }
        let _ = self.click(row);
        self.idle();
        self.submit(Button::Prepare(prepare));
        let v = self.game.craft_state();
        assert_eq!(v.pending_id, None);
        let selection = v.selection.unwrap();
        assert_eq!(selection.recipe_id, SAW);
        selection.start
    }
}

fn survival() -> Driver {
    let root = PathBuf::from(
        std::env::var_os("EXA_HOST_TEST_DIR").expect("set a fresh isolated directory"),
    );
    assert!(root.is_absolute());
    let mut d = Driver::new(&["--singleplayer", "--survival"]);
    for _ in 0..2 {
        let output = d.menu.run(&d.ctx, RawInput::default(), &d.game.frame());
        output.full.drop_without_applying_deltas();
        let _ = d.game.menu_presented();
    }
    wait(&mut d.game, |g| {
        let f = g.frame();
        f.flow == Flow::World
            && f.connected
            && f.local_running
            && f.world.body.grounded
            && g.craft_state().owner.is_some()
    });
    d
}

#[test]
#[ignore = "requires a fresh EXA_HOST_TEST_DIR and exclusive IPv4 TLS QUIC loopback"]
fn craft_confirmation_tracks_inventory_and_focus() {
    let mut d = survival();
    harvest(&mut d.game);
    d.open_craft();
    let rows = d.game.craft_catalog().unwrap();
    assert_eq!(rows.len(), 38);
    assert_eq!(rows.iter().filter(|r| Tab::of(r) == Tab::Make).count(), 28);
    let pine = rows.iter().position(|r| r.id == SAW).unwrap();
    assert_eq!(d.page.row, Some(pine));
    assert!(d.rect(Button::Row(pine)).height() > 30.);
    let repair = rows
        .iter()
        .find(|r| r.id == "exa:repair_crowbar_small")
        .unwrap();
    assert!(repair.targets[0].prepare.is_err());
    assert!(rows.iter().find(|r| r.id == SAW).unwrap().prepare.is_some());
    let _ = d.click(Button::Tab(Tab::Skills));
    d.idle();
    let choose = d.game.craft_state().skills[0].select.unwrap();
    let out = d.click(Button::Choose(choose));
    assert!(out.request.is_none());
    d.idle();
    assert_eq!(d.game.craft_state().pending_id, None);
    assert_eq!(d.page.controls.focus, Some(Button::Undo));
    let _ = d.click(Button::Undo);
    d.idle();
    let _ = d.click(Button::Choose(choose));
    d.idle();
    d.submit(Button::Confirm(choose));
    let id = d.game.craft_state().pending_id.unwrap();
    receipt(&mut d.game, id, Event::Profession);
    let v = d.game.craft_state();
    assert_eq!(
        v.owner.unwrap().progression.profession(),
        Some(Profession::Carpenter)
    );
    assert_eq!(v.skills[0].xp, 10);
    assert!(v.skills.iter().all(|s| s.select.is_none()));
    d.idle();
    let _ = d.click(Button::Tab(Tab::Make));
    d.idle();

    let _ = d.prepare_plank();
    let undo = d.game.craft_state().selection.unwrap().clear;
    d.submit(Button::Clear(undo));
    assert!(d.game.craft_state().selection.is_none());
    // Simulate an inventory change between frames. Releasing a stale button cannot affect the refreshed page.
    let start = d.prepare_plank();
    let point = d.press(Button::Confirm(start));
    let revision = d.game.frame().world.inventory.revision;
    let quick = d
        .game
        .inventory()
        .unwrap()
        .click(
            exa_client_runtime::inventory::Slot::Player(0),
            exa_client_runtime::inventory::Click::Quick,
        )
        .unwrap();
    let change = d
        .game
        .dispatch(d.game.frame().scope, Command::Inventory(quick));
    assert_eq!(change.dispatch, Some(Ok(())));
    wait(&mut d.game, |g| {
        g.frame().world.inventory.revision > revision
    });
    let released = d.draw(vec![pointer(point, false)]);
    assert!(released.request.is_none() && released.cue.is_none());
    assert!(d.game.craft_state().selection.is_none());
    d.idle();
    let start = d.prepare_plank();
    let old = d.click(Button::Confirm(start)).request.unwrap();
    let _ = d.game.focus(false);
    d.page.reset();
    let _ = d.game.set_ui(controller::Ui::default());
    let _ = d.game.focus(true);
    d.open_craft();
    assert_eq!(
        old.dispatch(&mut d.page, &mut d.game).dispatch,
        Some(Err(CommandError::Stale))
    );
    assert_eq!(d.game.craft_state().pending_id, None);

    let start = d.prepare_plank();
    d.submit(Button::Confirm(start));
    let id = d.game.craft_state().pending_id.unwrap();
    receipt(&mut d.game, id, Event::Started);
    d.idle();
    let cancel = d.game.craft_state().cancel.unwrap();
    d.submit(Button::Cancel(cancel));
    let id = d.game.craft_state().pending_id.unwrap();
    receipt(&mut d.game, id, Event::Interrupted);
    assert_eq!(count(&d.game, PINE), 1);
    d.idle();
    let again = d.game.craft_catalog().unwrap()[pine].prepare.unwrap();
    d.submit(Button::Again(pine, again));
    let retried = d.game.craft_state().selection.unwrap();
    assert_ne!(retried.start, start);
    assert_eq!(retried.recipe_id, SAW);
    d.submit(Button::Clear(retried.clear));
    let slash = d.key(Key::Slash, false, egui::Key::Slash);
    assert_eq!(slash.slash, Some(d.game.frame().scope));
    assert!(slash.cue.is_none() && slash.request.is_none());
    let journal = d
        .hud
        .open(&d.game.frame(), slash.scope, hud::Open::Slash)
        .unwrap();
    assert_eq!(journal.panel, Panel::Journal);
    let _ = d.game.set_ui(journal);
    let _ = d.game.request_exit();
    wait(&mut d.game, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
}

#[test]
#[ignore = "requires a fresh EXA_HOST_TEST_DIR and exclusive IPv4 TLS QUIC loopback"]
fn batch_uses_new_tickets_and_stops_at_shortage() {
    let mut d = survival();
    harvest(&mut d.game);
    pine_log(&mut d.game, 2);
    d.open_craft();
    let pine = d.page.row.unwrap();
    let prepare = d.game.craft_catalog().unwrap()[pine].prepare.unwrap();
    for _ in 1..batch::LIMIT {
        let _ = d.click(Button::More);
        d.idle();
    }
    assert_eq!(d.page.extra + 1, batch::LIMIT);
    assert!(!d
        .page
        .controls
        .hits
        .iter()
        .any(|(key, _)| *key == Button::More));
    for _ in 3..batch::LIMIT {
        let _ = d.click(Button::Less);
        d.idle();
    }
    d.submit(Button::Prepare(prepare));
    let start = d.game.craft_state().selection.unwrap().start;
    assert!(d.page.batch.is_none() && d.game.craft_state().pending_id.is_none());
    d.submit(Button::Confirm(start));
    let first = d.game.craft_state().pending_id.unwrap();
    assert_eq!(d.page.extra, 0);
    let mut ticket = prepare;
    for i in 0..2 {
        let id = first + i;
        receipt(&mut d.game, id, Event::Started);
        d.idle();
        d.idle();
        assert_eq!(d.page.batch.as_ref().unwrap().request, id);
        receipt(&mut d.game, id, Event::Completed);
        assert_eq!(count(&d.game, "exa:plank"), (i as u32 + 1) * 4);
        if i < 1 {
            let next = d
                .draw(vec![])
                .request
                .expect("Missing continuation after settlement");
            assert_ne!(next.action(), ticket);
            ticket = next.action();
            assert_eq!(
                next.dispatch(&mut d.page, &mut d.game).dispatch,
                Some(Ok(()))
            );
            assert_eq!(d.game.craft_state().pending_id, Some(id + 1));
        } else {
            d.idle();
            d.idle();
            assert!(d.page.batch.is_none() && d.page.notice.contains("已完成 2 / 3 次"));
            assert_eq!(d.game.craft_state().owner.unwrap().request_id, id);
        }
    }
    let _ = d.game.request_exit();
    wait(&mut d.game, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
}

#[test]
#[ignore = "requires a fresh EXA_HOST_TEST_DIR and exclusive IPv4 TLS QUIC loopback"]
fn browser_restore_and_batch_stop() {
    let mut d = survival();
    harvest(&mut d.game);
    d.open_craft();
    let pine = d.page.row.unwrap();
    d.size = vec2(430., 370.);
    d.idle();
    assert!(d.rect(Button::Row(pine)).height() > 30.);
    let _ = d.click(Button::Row(pine));
    d.idle();
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    d.idle();
    let prepare = d.game.craft_catalog().unwrap()[pine].prepare.unwrap();
    assert!(d.rect(Button::Prepare(prepare)).height() >= 30.);
    d.submit(Button::Prepare(prepare));
    let clear = d.game.craft_state().selection.unwrap().clear;
    d.submit(Button::Clear(clear));
    let _ = d.click(Button::List);
    d.size = vec2(1120., 850.);
    d.idle();
    let _ = d.click(Button::Filter(Category::Vehicles));
    d.idle();
    assert_eq!(
        d.page
            .controls
            .hits
            .iter()
            .filter(|(b, _)| matches!(b, Button::Row(_)))
            .count(),
        5
    );
    let _ = d.click(Button::Reset);
    d.idle();
    let _ = d.key(Key::PageDown, false, egui::Key::PageDown);
    d.idle();
    let other = d
        .page
        .controls
        .hits
        .iter()
        .find_map(|(b, r)| match b {
            Button::Row(i) if *i != pine && r.height() >= 30. => Some(*i),
            _ => None,
        })
        .unwrap();
    let _ = d.click(Button::Row(other));
    d.idle();
    let y = d.page.controls.offsets[1];
    assert!(y > 0.);
    let close = d.key(Key::Tab, false, egui::Key::Tab).ui.unwrap();
    let _ = d.game.set_ui(close);
    d.open_craft();
    assert_eq!(d.page.row, Some(other));
    assert!((d.page.controls.offsets[1] - y).abs() < 1.);
    let _ = d.click(Button::Row(other));
    d.idle();
    let _ = d.key(Key::PageUp, false, egui::Key::PageUp);
    d.idle();
    let _ = d.click(Button::Reset);
    d.idle();
    for stop in 0..4 {
        let _ = d.click(Button::More);
        d.idle();
        let prepare = d.game.craft_catalog().unwrap()[pine].prepare.unwrap();
        d.submit(Button::Prepare(prepare));
        let start = d.game.craft_state().selection.unwrap().start;
        d.submit(Button::Confirm(start));
        assert!(d.page.batch.is_some());
        match stop {
            0 => {
                let _ = d.click(Button::Stop);
            }
            1 => {
                let _ = d.click(Button::Tab(Tab::Repair));
            }
            2 => {
                let close = d.key(Key::Tab, false, egui::Key::Tab).ui.unwrap();
                let _ = d.game.set_ui(close);
                d.open_craft();
            }
            _ => {
                let _ = d.game.focus(false);
                d.page.reset();
                let _ = d.game.set_ui(controller::Ui::default());
                let _ = d.game.focus(true);
                d.open_craft();
            }
        }
        assert!(d.page.batch.is_none());
        d.idle();
        let cancel = d.game.craft_state().cancel.unwrap();
        d.submit(Button::Cancel(cancel));
        let id = d.game.craft_state().pending_id.unwrap();
        receipt(&mut d.game, id, Event::Interrupted);
        d.idle();
        assert_eq!(count(&d.game, PINE), 1);
        let _ = d.click(Button::Tab(Tab::Make));
        d.idle();
    }
    let _ = d.game.request_exit();
    wait(&mut d.game, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires isolated Vulkan hardware, CJK fonts and IPv4 TLS QUIC loopback"]
fn opening_goals_pixels() -> anyhow::Result<()> {
    use crate::{painter::Probe, theme};
    use exa_client_session::session::Model;
    let mut probe = pollster::block_on(Probe::isolated("goals"))?;
    let ctx = Context::default();
    theme::fonts::install_for_test(&ctx)?;
    let mut d = survival();
    let mut weather = exa_client_runtime::weather::Driver::default();
    let mut capture = |d: &mut Driver,
                       panel: Panel,
                       name: &str,
                       size: [u32; 2],
                       expected: &str,
                       fixture: Option<&Model>|
     -> anyhow::Result<()> {
        let ratio = if panel == Panel::Tasks && size == [430, 370] {
            1.25
        } else if panel == Panel::None {
            let dpi = if size == [1280, 800] { 1.5 } else { 1.25 };
            theme::pixels_per_point(exa_client_runtime::settings::UiScale::Percent125, size, dpi)
        } else {
            1.
        };
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(size[0] as f32, size[1] as f32) / ratio,
            )),
            focused: true,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&raw.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(ratio);
        if name == "review" {
            raw.events.extend([true, false].map(|pressed| Raw::Key {
                key: egui::Key::F1,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }));
        }
        let mut frame = d.game.frame();
        if let Some(world) = fixture {
            frame.world = world;
        }
        let mut inventory = crate::inventory::State::default();
        let mut bag = matches!(panel, Panel::Inventory | Panel::Body | Panel::Tasks)
            .then(|| inventory.begin(&d.game, panel, &mut raw, false));
        if name == "risk-craft" {
            d.page.reset();
        }
        let mut craft = (panel == Panel::Craft).then(|| d.page.begin(&d.game, &mut raw, false));
        let mut view = hud::View::new(&d.game, panel, &d.settings);
        let options = exa_client_runtime::weather::Options {
            settings: &d.settings,
            focused: true,
            menu_visible: false,
            gi_ready: false,
        };
        if frame.world.calendar == d.game.frame().world.calendar {
            view.weather = weather
                .present(&d.game, options, 0., None)
                .map(|p| p.weather);
        }
        let mut pass = d.hud.begin(&ctx, &frame, &mut raw, view);
        let mut output = d.menu.run_with(&ctx, raw, &frame, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0, theme::SURFACE);
            if let Some(body) = pass.show(ui) {
                if let Some(craft) = &mut craft {
                    craft.show(ui, body);
                }
                if let Some(bag) = &mut bag {
                    bag.show(ui, body, &pass);
                }
            }
        });
        assert!(!pass.finish(&ctx).consumed);
        if let Some(craft) = craft {
            assert!(craft.finish(&ctx).request.is_none());
        }
        if let Some(bag) = bag {
            assert!(bag.finish().request.is_none());
        }
        let visible = |expected: &str| {
            output.full.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Text(t)
            if t.galley.text().contains(expected) && !t.galley.elided
                && s.clip_rect.expand(0.51).contains_rect(t.galley.rect.translate(t.pos.to_vec2())))
            })
        };
        let mut ok = visible(expected);
        ok &= match name {
            "spawn" => visible("晴") && !visible("°C") && !visible("耐久"),
            "berries" | "berries-small" => visible("采果还需") && !visible("H 采野果"),
            "wait" | "wait-small" => {
                visible("个人采果还需") && visible("含个人冷却") && !visible("H 采野果")
            }
            "water" | "water-small" => {
                visible("水分 +") && !visible("U 饮水") && !visible("H 饮水")
            }
            "bottle" => visible("饮用一份") && visible("水分 +"),
            "tasks" => {
                visible("已完成")
                    && visible("待完成")
                    && visible("下一步")
                    && visible("制作石刀")
                    && visible("委托追踪")
            }
            "tasks-small" => visible("开局目标") && visible("下一步") && visible("状态"),
            "body" | "body-small" => {
                visible("个人采果还需") && visible("快捷栏 饮用水") && visible("溢出")
            }
            "pine" => visible("采集 · 背包 松木 +1"),
            "pending" => visible("制作请求已提交") && !visible("已完成"),
            "working" => visible("制作中 · 剩余") && !visible("已完成"),
            "done" | "narrow" => visible("已完成 · 木板 ×4"),
            "knife" => !visible("向树") && !visible("做石刀"),
            "review" | "review-small" => visible("开局目标 5/5") && visible("F1 收起"),
            "evening" => visible("傍晚") && visible("仅遮顶") && !visible("Z 短休"),
            "night" => visible("夜间") && visible("庇护") && !visible("天亮了"),
            "night-small" => visible("夜间") && visible("仅遮顶") && visible("体温下降"),
            "night-danger" => visible("流血") && !visible("三面墙") && !visible("制板"),
            "dawn" => visible("天亮了") && visible("道路与村庄"),
            _ => true,
        };
        if name.starts_with("risk-") {
            ok &= visible("失温 · 2 秒后扣血 · 找庇护") && visible("2 处流血 · 最高 3 级");
            ok &= match panel {
                Panel::Inventory => !visible("开局") && visible("背包") && visible("任务"),
                Panel::Craft => !visible("开局") && visible("随身制作"),
                _ => visible("开局") && visible("水分 <1%"),
            };
        }
        probe.capture(
            &ctx,
            &mut output.full,
            name,
            size,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )?;
        anyhow::ensure!(ok, "Missing or clipped HUD text in {name}");
        Ok(())
    };
    capture(
        &mut d,
        Panel::None,
        "spawn",
        [1280, 800],
        "开局目标 0/5",
        None,
    )?;
    harvest(&mut d.game);
    capture(
        &mut d,
        Panel::None,
        "pine",
        [800, 500],
        "按 Tab 打开背包",
        None,
    )?;
    // A virtual right-click with the starting crowbar reaches the server but cannot place a block.
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let ready = tick(&d.game) + 7;
    wait(&mut d.game, |g| tick(g) >= ready);
    let _ = d
        .game
        .event(input::Event::Motion { dx: 0., dy: 700. }, false);
    let click = |g: &mut Controller, button| {
        let result = g.event(input::Event::Button(button, Edge::Press), false);
        let _ = g.event(input::Event::Button(button, Edge::Release), true);
        result.dispatch
    };
    assert_eq!(click(&mut d.game, input::Button::Right), Some(Ok(())));
    capture(
        &mut d,
        Panel::None,
        "placing",
        [430, 370],
        "放置已提交",
        None,
    )?;
    wait(&mut d.game, |g| !g.frame().world.container_error.is_empty());
    capture(
        &mut d,
        Panel::None,
        "rejected",
        [430, 370],
        "按 1–9 选择方块",
        None,
    )?;
    let _ = tap(&mut d.game, Key::E, false);
    capture(
        &mut d,
        Panel::None,
        "interact",
        [430, 370],
        "靠近并瞄准容器或设备",
        None,
    )?;
    d.open_craft();
    capture(
        &mut d,
        Panel::Craft,
        "recipe",
        [1280, 800],
        "选「木板 ×4 · 松木」",
        None,
    )?;
    capture(
        &mut d,
        Panel::Craft,
        "recipe-small",
        [430, 370],
        "松木  ·  可准备",
        None,
    )?;
    d.idle();
    let _ = d.click(Button::More);
    d.idle();
    d.submit(Button::Prepare(
        d.game.craft_catalog().unwrap()[d.page.row.unwrap()]
            .prepare
            .unwrap(),
    ));
    capture(
        &mut d,
        Panel::Craft,
        "confirm-batch",
        [1280, 800],
        "确认连续制作 2 次",
        None,
    )?;
    d.idle();
    d.submit(Button::Clear(d.game.craft_state().selection.unwrap().clear));
    let start = d.prepare_plank();
    d.submit(Button::Confirm(start));
    let id = d.game.craft_state().pending_id.unwrap();
    let _ = d.game.set_ui(controller::Ui::default());
    capture(&mut d, Panel::None, "pending", [800, 500], "等待制作", None)?;
    receipt(&mut d.game, id, Event::Started);
    capture(
        &mut d,
        Panel::None,
        "working",
        [1280, 800],
        "站稳等候",
        None,
    )?;
    receipt(&mut d.game, id, Event::Completed);
    assert_eq!((count(&d.game, PINE), count(&d.game, "exa:plank")), (0, 4));
    capture(
        &mut d,
        Panel::None,
        "done",
        [1280, 800],
        "开局目标 4/5",
        None,
    )?;
    capture(&mut d, Panel::None, "narrow", [430, 370], "采集石块", None)?;
    // Select the actual output slot and place one board beside the player.
    assert_eq!(click(&mut d.game, input::Button::Left), None);
    let f = d.game.frame();
    let slot = f
        .world
        .inventory
        .slots
        .iter()
        .position(|s| s.as_ref().is_some_and(|i| i.item_id == "exa:plank"))
        .unwrap() as u8;
    let scope = f.scope;
    assert_eq!(
        d.game.dispatch(scope, Command::SelectSlot(slot)).dispatch,
        Some(Ok(()))
    );
    wait(&mut d.game, |g| g.frame().world.inventory.selected == slot);
    let view = d.game.camera().unwrap().view;
    let _ = d.game.event(
        input::Event::Motion {
            dx: f64::from(-std::f32::consts::FRAC_PI_2 - view.yaw) / 0.0025,
            dy: f64::from(view.pitch + 1.0) / 0.0025,
        },
        false,
    );
    assert_eq!(click(&mut d.game, input::Button::Right), Some(Ok(())));
    wait(&mut d.game, |g| {
        count(g, "exa:plank") == 3
            && g.action_notice()
                .is_some_and(|(_, n)| matches!(n, controller::ActionNotice::Inventory(_)))
    });
    capture(
        &mut d,
        Panel::None,
        "placed",
        [430, 370],
        "放置 · 背包 木板 −1",
        None,
    )?;
    // Overlay a read-only risk fixture on the live panels without mutating the session.
    let source = d.game.frame().world;
    let mut risk = Model::default();
    risk.ready = true;
    risk.player_id = source.player_id;
    risk.calendar = source.calendar;
    risk.item_registry = source.item_registry.clone();
    risk.inventory = source.inventory.clone();
    risk.survival = source.survival.clone();
    risk.hp = 2;
    let n = &mut risk.survival.as_mut().unwrap().needs;
    n.water = 1;
    n.food = 6001;
    n.fatigue = 9100;
    n.melee_ticks = 30;
    n.thermal.shelter = exa_protocol::Shelter::Open;
    n.thermal.temperature = 3299;
    n.thermal.change = -2;
    n.thermal.cold = exa_protocol::Cold::Severe;
    n.thermal.damage_in = 2;
    n.wounds[1].damage = 64;
    n.wounds[1].bleeding = 3;
    n.wounds[4].damage = 16;
    n.wounds[4].bleeding = 1;
    for (panel, name, expected) in [
        (Panel::None, "risk-hud", "流血 · Tab → 状态 B"),
        (Panel::None, "risk-scaled", "流血 · Tab → 状态 B"),
        (Panel::Inventory, "risk-bag", "流血 · B 状态 → 包扎"),
        (Panel::Craft, "risk-craft", "流血 · C 返回背包 → B"),
    ] {
        let _ = d.game.set_ui(controller::Ui {
            panel,
            ..Default::default()
        });
        let size = if name == "risk-scaled" {
            [1280, 800]
        } else {
            [430, 370]
        };
        capture(&mut d, panel, name, size, expected, Some(&risk))?;
    }
    // Read-only held tool fixture. The desktop natural_crafting route checks actual settlement.
    let _ = d.game.set_ui(controller::Ui::default());
    let source = d.game.frame().world;
    let mut knife = Model::default();
    knife.ready = true;
    knife.player_id = source.player_id;
    knife.calendar = source.calendar;
    knife.hp = source.hp;
    knife.item_registry = source.item_registry.clone();
    knife.survival = source.survival.clone();
    knife.inventory = source.inventory.clone();
    knife.inventory.slots[usize::from(knife.inventory.selected)] =
        Some(exa_protocol::InventoryEntry {
            item_id: "exa:craft/stone_knife".into(),
            quantity: 1,
            instance: Some(exa_protocol::ItemInstance {
                uuid: [4; 16],
                durability: 24,
            }),
        });
    d.hud = hud::Hud::default();
    capture(
        &mut d,
        Panel::None,
        "knife",
        [1280, 800],
        "F1 开局回顾",
        Some(&knife),
    )?;
    capture(
        &mut d,
        Panel::None,
        "knife-small",
        [430, 370],
        "F1 开局回顾",
        Some(&knife),
    )?;
    capture(
        &mut d,
        Panel::None,
        "review",
        [1280, 800],
        "食物 2  饮用水 2  绷带 2",
        Some(&knife),
    )?;
    capture(
        &mut d,
        Panel::None,
        "review-small",
        [430, 370],
        "食物 2  饮用水 2  绷带 2",
        Some(&knife),
    )?;
    // Controlled calendar and thermal readings. The server continues at normal speed.
    knife.inventory = d.game.frame().world.inventory.clone();
    assert_eq!(click(&mut d.game, input::Button::Left), None);
    let mut clock = exa_protocol::WorldClock::default();
    let dawn = 22 * 3600 * TICKS_PER_SECOND;
    for (ticks, shelter, name, size, expected) in [
        (
            11 * 3600 * TICKS_PER_SECOND - 1,
            exa_protocol::Shelter::Covered,
            "evening",
            [430, 370],
            "三面墙",
        ),
        (
            11 * 3600 * TICKS_PER_SECOND,
            exa_protocol::Shelter::Covered,
            "night-small",
            [430, 370],
            "三面墙",
        ),
        (
            dawn - 1,
            exa_protocol::Shelter::Enclosed,
            "night",
            [1280, 800],
            "站稳按 Z 短休",
        ),
        (
            dawn,
            exa_protocol::Shelter::Enclosed,
            "dawn",
            [430, 370],
            "规划供水",
        ),
    ] {
        while clock.elapsed_ticks() < ticks {
            clock.advance_tick();
        }
        knife.calendar.as_mut().unwrap().1 = clock;
        let t = &mut knife.survival.as_mut().unwrap().needs.thermal;
        t.shelter = shelter;
        t.night = !(6..19).contains(&clock.calendar().1);
        t.change = if name == "night-small" { -1 } else { 0 };
        t.snow = name == "night-small";
        t.temperature = if t.snow { 3660 } else { 3680 };
        capture(&mut d, Panel::None, name, size, expected, Some(&knife))?;
        if name == "night-small" {
            risk.calendar = knife.calendar;
            risk.survival.as_mut().unwrap().needs.thermal.night = true;
        }
    }
    capture(
        &mut d,
        Panel::None,
        "night-danger",
        [430, 370],
        "失温 · 2 秒后扣血",
        Some(&risk),
    )?;
    // Aim at a real forage surface in the same world. Observe one server receipt at both scales.
    d.hud = hud::Hud::default();
    let scope = d.game.frame().scope;
    assert_eq!(
        d.game.dispatch(scope, Command::SelectSlot(0)).dispatch,
        Some(Ok(()))
    );
    wait(&mut d.game, |g| g.frame().world.inventory.selected == 0);
    let mut found = false;
    'aim: for pitch in [-1.4, -1., -0.8, -0.6] {
        for i in 0..16 {
            let view = d.game.camera().unwrap().view;
            let _ = d.game.event(
                input::Event::Motion {
                    dx: f64::from(std::f32::consts::TAU * i as f32 / 16. - view.yaw) / 0.0025,
                    dy: f64::from(view.pitch - pitch) / 0.0025,
                },
                false,
            );
            if d.game.inventory().unwrap().gather_hint()
                == Some(exa_client_runtime::inventory::Gather::Berries)
            {
                found = true;
                break 'aim;
            }
        }
    }
    assert!(found, "No natural berry surface");
    capture(&mut d, Panel::None, "forage", [1280, 800], "H 采野果", None)?;
    let gather = d.game.inventory().unwrap().gather().unwrap();
    assert_eq!(
        d.game.dispatch(scope, Command::Inventory(gather)).dispatch,
        Some(Ok(()))
    );
    wait(&mut d.game, |g| count(g, "exa:berries") == 1);
    for (name, size) in [("berries", [1280, 800]), ("berries-small", [430, 370])] {
        capture(&mut d, Panel::None, name, size, "采得一份野果", None)?;
    }
    let again = d.game.inventory().unwrap().gather().unwrap();
    assert_eq!(
        d.game.dispatch(scope, Command::Inventory(again)).dispatch,
        Some(Ok(()))
    );
    wait(&mut d.game, |g| {
        g.inventory()
            .unwrap()
            .body()
            .unwrap()
            .needs
            .feedback
            .starts_with("此处还需等待")
    });
    for (name, size) in [("wait", [1280, 800]), ("wait-small", [430, 370])] {
        capture(&mut d, Panel::None, name, size, "上次采集点", None)?;
    }
    let claim = d.game.inventory().unwrap().claim().unwrap();
    assert_eq!(
        d.game.dispatch(scope, Command::Inventory(claim)).dispatch,
        Some(Ok(()))
    );
    wait(&mut d.game, |g| {
        g.inventory().unwrap().body().unwrap().needs.claim_in > 0
    });
    assert_eq!(
        d.game.dispatch(scope, Command::SelectSlot(2)).dispatch,
        Some(Ok(()))
    );
    wait(&mut d.game, |g| g.frame().world.inventory.selected == 2);
    for (name, size) in [("water", [1280, 800]), ("water-small", [430, 370])] {
        capture(&mut d, Panel::None, name, size, "溢出", None)?;
    }
    for (panel, name, size, marker) in [
        (Panel::Inventory, "bottle", [1280, 800], "溢出"),
        (Panel::Tasks, "tasks", [1280, 800], "任务"),
        (Panel::Tasks, "tasks-small", [430, 370], "任务"),
        (Panel::Body, "body", [1280, 800], "出生区 K 应急补给还需"),
        (
            Panel::Body,
            "body-small",
            [430, 370],
            "出生区 K 应急补给还需",
        ),
    ] {
        let _ = d.game.set_ui(controller::Ui {
            panel,
            ..Default::default()
        });
        capture(&mut d, panel, name, size, marker, None)?;
    }
    let _ = d.game.request_exit();
    wait(&mut d.game, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
    Ok(())
}
