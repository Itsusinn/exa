//! Exercise the R7 HUD states at each window size and user scale using virtual input.
use super::*;
use egui::{emath::GuiRounding, FullOutput, Shape};
use theme::{ACCENT, DANGER, PAPER};

mod equipment;

fn visible(out: &FullOutput, needle: &str) -> Rect {
    for s in &out.shapes {
        let Shape::Text(t) = &s.shape else { continue };
        if !t.galley.text().contains(needle) {
            continue;
        }
        let bounds = t.galley.rect.translate(t.pos.to_vec2());
        assert!(!t.galley.elided, "Truncated row in {:?}", s.clip_rect);
        assert!(
            s.clip_rect.expand(0.51).contains_rect(bounds),
            "Text {bounds:?} exceeds clip {:?}",
            s.clip_rect
        );
        return s.clip_rect;
    }
    panic!("Missing HUD label: {needle}");
}

fn shift(d: &mut Driver, edge: Edge) {
    let key = input::Key::ShiftLeft;
    let _ = d.game.event(
        input::Event::Key {
            physical: key,
            logical: key,
            edge,
            modifiers: Default::default(),
        },
        edge == Edge::Release,
    );
}

#[test]
fn cards_follow_the_surface_and_login_catalog_without_retaining_details() {
    use exa_protocol::{FurnitureFacing, FurnitureKind, CHEST, STONE};
    let mut d = Driver::new();
    d.redraw = true;
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    let mut rows: Vec<_> = d
        .world
        .item_registry
        .take()
        .unwrap()
        .iter()
        .cloned()
        .collect();
    let id = "exa:furniture/chair";
    rows.iter_mut().find(|r| r.id == id).unwrap().name = "木椅".into();
    d.world.item_registry = Some(rows.try_into().unwrap());
    for i in [1, 34] {
        d.world.inventory.slots[i] = Some(InventoryEntry {
            item_id: id.into(),
            quantity: 3,
            instance: None,
        });
    }
    d.aim(
        FurnitureKind::Chair.block(FurnitureFacing::NegX),
        Harvest::Available,
    );
    d.idle();
    assert!(d.labels.contains("木椅") && d.labels.contains("Shift 详情"));
    shift(&mut d, Edge::Press);
    d.idle();
    assert!(d.labels.contains("随身 6    坐标 1, 2, 3") && !d.labels.contains("Shift 详情"));
    for (block, harvest, name, summary) in [
        (
            FurnitureKind::MedicalCabinet.block(FurnitureFacing::PosX),
            Harvest::EmptyFirst { bag_full: true },
            "医疗柜",
            "背包已满 · 拆前须取空",
        ),
        (
            CHEST,
            Harvest::EmptyFirst { bag_full: false },
            "箱子",
            "取空后可拆回 ×1",
        ),
        (STONE, Harvest::Floor, "石块", "世界底层 · 不可采集"),
        (STONE, Harvest::Full, "石块", "背包已满 · 无法采集"),
    ] {
        d.aim(block, harvest);
        d.idle();
        assert!(d.labels.contains(name) && d.labels.contains(summary));
        assert!(d.labels.contains("随身 0") && !d.labels.contains("左键采集"));
    }
    d.block = None;
    d.idle();
    assert!(!d.labels.contains("坐标") && !d.labels.contains("石块"));
    d.aim(STONE, Harvest::Available);
    d.idle();
    assert!(d.labels.contains("坐标"));
    shift(&mut d, Edge::Release);
    d.idle();
    assert!(!d.labels.contains("坐标") && d.labels.contains("Shift 详情"));
    d.world.terrain.set([1, 2, 3], exa_protocol::AIR);
    d.idle();
    assert!(!d.labels.contains("Shift 详情") && !d.labels.contains("左键采集"));
    d.aim(STONE, Harvest::Available);
    let _ = d.game.release();
    d.idle();
    assert!(!d.labels.contains("Shift 详情") && d.labels.contains("首击不采集"));
}

#[test]
fn zombie_health_tracks_the_current_frame_and_occludes_unrelated_actions() {
    let mut d = Driver::new();
    d.redraw = true;
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    d.aim(exa_protocol::CHEST, Harvest::EmptyFirst { bag_full: false });
    for (pixels, dpi) in [
        ([1280, 800], 1.),
        ([1280, 800], 1.875),
        ([430, 370], 1.25),
        ([430, 370], 1.75),
    ] {
        d.pixels = pixels;
        d.dpi = dpi;
        for hp in [45, 9, 1] {
            d.actor = Some(ActorHint::Zombie {
                hp,
                max_hp: 45,
                distance: 4.49,
            });
            let hint = Hint {
                text: "E 查看泵 #5",
                invalid: true,
            };
            let _ = d.layout(vec![], Some((hint, None)), |out| {
                let name = visible(out, "丧尸");
                let value = visible(out, &format!("{hp}/45"));
                assert!(!name.intersects(value));
                let mut bars = out.shapes.iter().filter_map(|s| match &s.shape {
                    Shape::Rect(r) if r.rect.height() == 9. => Some(r),
                    _ => None,
                });
                let track = bars.next().unwrap();
                let fill = bars.next().unwrap();
                assert_eq!(fill.fill, DANGER);
                assert!((fill.rect.width() / track.rect.width() - hp as f32 / 45.).abs() < 1e-4);
                assert!(track.rect.right() < value.left());
                assert!(visible(out, "F 近战").top() > value.bottom());
            });
            assert!(!d.labels.contains("箱子") && !d.labels.contains("E 查看"));
            assert!(!d.labels.contains("左键采集") && !d.labels.contains("右键放置"));
            shift(&mut d, Edge::Press);
            d.idle();
            assert!(d.labels.contains("距目标表面 4.49 米") && !d.labels.contains("坐标"));
            shift(&mut d, Edge::Release);
        }
    }
    d.actor = Some(ActorHint::Obscured);
    d.idle();
    assert!(
        !d.labels.contains("丧尸") && !d.labels.contains("箱子") && !d.labels.contains("F 近战")
    );
    d.actor = Some(ActorHint::Zombie {
        hp: 9,
        max_hp: 45,
        distance: 1.,
    });
    d.panel = Panel::Inventory;
    d.idle();
    assert!(!d.labels.contains("丧尸"));
    d.panel = Panel::None;
    d.focused = false;
    d.idle();
    assert!(!d.labels.contains("丧尸"));
    d.focused = true;
    d.demo = true;
    d.idle();
    assert!(!d.labels.contains("丧尸"));
    d.demo = false;
    d.generation += 1;
    d.actor = None;
    d.idle();
    assert!(d.labels.contains("箱子") && !d.labels.contains("丧尸"));
}

fn critical(d: &mut Driver, clock: WorldClock) {
    d.world.calendar = Some((GameMode::Survival, clock));
    d.world.hp = 30;
    d.world.flying = true;
    d.world.inventory.slots[0] = Some(InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [1; 16],
            durability: 1,
        }),
    });
    let s = d.world.survival.as_mut().unwrap();
    s.life.generation = 9;
    let n = &mut s.needs;
    n.food = 0;
    n.water = 0;
    n.damage_in = 60;
    n.thermal.temperature = 3299;
    n.thermal.change = -4;
    n.thermal.cold = Cold::Severe;
    n.thermal.damage_in = 5;
    n.thermal.shelter = Shelter::Open;
    n.melee_ticks = 24;
    n.fatigue = 10000;
    n.rest = Some(RestView {
        action_id: 7,
        remaining_seconds: 158,
        healing_blocked: true,
        heal_in: 0,
    });
}

fn placement(d: &mut Driver, center: Pos2, invalid: bool) {
    let hint = Hint {
        text: if invalid {
            "储罐 · 有障碍物"
        } else {
            "储罐 · 右键建造"
        },
        invalid,
    };
    let caption = hint.text;
    let _ = d.layout(vec![], Some((hint, None)), |out| {
        assert!(visible(out, caption).top() > center.y);
        let color = if invalid { DANGER } else { ACCENT };
        let mut arms = 0;
        for s in &out.shapes {
            if let Shape::LineSegment {
                points: [a, b],
                stroke,
            } = &s.shape
            {
                if stroke.color != color {
                    continue;
                }
                let dir = *b - center;
                assert!((dir.length() - 10.).abs() < 0.1);
                if invalid {
                    assert!(a.distance(center) < 0.1 && (dir.x.abs() - dir.y.abs()).abs() < 0.1);
                } else {
                    assert!((a.distance(center) - 5.).abs() < 0.1 && (a.x == b.x || a.y == b.y));
                }
                arms += 1;
            }
        }
        assert_eq!(arms, 4);
    });
    assert_eq!(d.labels.contains("右键建造"), !invalid);
}

fn check(d: &mut Driver, clock: WorldClock) {
    critical(d, clock);
    let ratio = theme::pixels_per_point(d.settings.scale, d.pixels, d.dpi);
    let size = vec2(d.pixels[0] as f32, d.pixels[1] as f32) / ratio;
    let screen = Rect::from_min_size(Pos2::ZERO, size).round_ui();
    let center = screen.center();
    d.idle();
    d.time += 3.;
    let _ = d.layout(vec![], None, |out| {
        assert!(visible(out, "左键开始控制视角").top() > center.y);
        assert!(visible(out, "开局目标 0/5").bottom() < center.y);
        visible(out, "F1 收起");
        assert!(!out
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("WASD"))));
        for text in [
            "第 21 天  23:59",
            "HP 30/100  飞行",
            "生命垂危",
            "失温 · 5 秒后扣血",
            "32°C ↓ 严重失温",
            "短休 2 分 38 秒 · 暂停回血",
            "撬棍  ·  耐久 1/60",
        ] {
            visible(out, text);
        }
        assert!(out.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Rect(r) if r.fill == DANGER
                && (r.rect.height() - 3.).abs() < 0.01 && r.rect.width() > 50.)
        }));
    });
    assert!(!d.hud.consumes(Some(center)));
    for edge in [Edge::Press, Edge::Release] {
        let _ = d
            .game
            .event(input::Event::Button(Button::Left, edge), false);
    }
    assert_eq!(d.game.capture(), Capture::Captured);
    placement(d, center, true);
    placement(d, center, false);
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.thermal.temperature = 3550;
    n.thermal.change = 5;
    n.thermal.cold = Cold::Chilly;
    n.thermal.damage_in = 0;
    n.thermal.shelter = Shelter::Enclosed;
    let _ = d.layout(vec![], None, |out| {
        visible(out, "35°C ↑ 寒冷  庇护");
        visible(out, "脱水且饥饿 · 60 秒后扣血");
        assert!(out.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Circle(c) if c.fill == PAPER
                && c.center.distance(center) < 0.1)
        }));
    });
    d.world.hp = 1;
    let s = d.world.survival.as_mut().unwrap();
    s.needs.thermal.cold = Cold::Severe;
    s.needs.thermal.damage_in = 1;
    for w in &mut s.needs.wounds {
        w.bleeding = 3;
        w.damage = 100;
    }
    s.needs.rest = None;
    d.world.inventory.slots[8] = Some(InventoryEntry {
        item_id: exa_protocol::BANDAGE.into(),
        quantity: 1,
        instance: None,
    });
    for (panel, step) in [
        (Panel::Inventory, "B 状态 → 包扎"),
        (Panel::Body, "选伤处按 Enter 包扎"),
        (Panel::Craft, "C 返回背包 → B"),
        (Panel::RequestingChest, "到状态页包扎"),
        (Panel::Chest, "到状态页包扎"),
        (Panel::Inspection, "到状态页包扎"),
    ] {
        d.panel = panel;
        let _ = d.layout(vec![], None, |out| {
            for text in [
                "HP 1/100",
                "失温 · 1 秒后扣血",
                step,
                "6 处流血 · 最高 3 级",
            ] {
                visible(out, text);
            }
            assert!(!out
                .shapes
                .iter()
                .any(|s| matches!(s.shape, Shape::Circle(_))));
        });
        assert!(d.labels.contains("脱水且饥饿 · 60 秒后扣血") && !d.labels.contains("耐久"));
        assert!(!d.labels.contains("开局"));
        let area = d.content.unwrap();
        assert!(
            screen.contains_rect(area) && !d.hud.regions[0].intersects(area),
            "Screen {screen:?} panel {area:?} banner {:?}",
            d.hud.regions[0]
        );
    }
    d.open(Open::Journal);
    for rect in &d.hud.journal.buttons {
        assert!(screen.contains_rect(*rect) && !rect.intersects(d.hud.regions[0]));
    }
    assert!(d.labels.contains("流血") && d.labels.contains("失温"));
    let _ = d.send(key(Key::Escape));
    d.world.hp = 0;
    d.world.body.position = [-65535.5, 127., 65535.5];
    d.world.survival.as_mut().unwrap().life.died_at = Some(clock);
    d.idle();
    let _ = d.layout(vec![], None, |out| {
        for text in [
            "死因未知",
            "第 21 天 23:59",
            "体温",
            "流血 6 处",
            "创建下一代角色",
            "返回主菜单",
        ] {
            visible(out, text);
        }
    });
    assert_eq!(d.hud.journal.buttons.len(), 3);
    for rect in &d.hud.journal.buttons {
        assert!(screen.contains_rect(*rect));
    }
}

#[test]
fn roaming_guide_fits_above_the_bottom_edge_and_yields_to_play_and_focus() {
    let mut d = Driver::new();
    if let Err(e) = theme::fonts::install_for_test(&d.ctx) {
        assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
    }
    d.demo = true;
    d.redraw = true;
    d.settings.scale = UiScale::Percent125;
    for (pixels, dpi) in [([1280, 800], 1.), ([430, 370], 1.25), ([640, 400], 2.)] {
        d.pixels = pixels;
        d.dpi = dpi;
        let _ = d.layout(vec![], None, |out| {
            let center = pixels[1] as f32 / out.pixels_per_point / 2.;
            assert!(visible(out, "离线漫游 · 只读").bottom() < center);
            visible(out, "Esc 菜单");
            for text in [
                "左击画面控制视角",
                "WASD / 方向键移动",
                "Space 跳跃",
                "不能采集或拾取",
                "不联机，不存档",
            ] {
                assert!(visible(out, text).top() > center);
            }
        });
        assert!(!d.labels.contains("HP ") && !d.labels.contains("空手"));
        assert!(!d.labels.lines().any(|s| s == "1"));
    }
    d.redraw = false;
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    d.idle();
    assert!(d.labels.contains("离线漫游") && !d.labels.contains("左击画面"));
    d.focused = false;
    d.idle();
    assert!(!d.labels.contains("离线漫游") && d.hud.regions.is_empty());
    d.focused = true;
    d.demo = false;
    for mode in [GameMode::Survival, GameMode::Sandbox] {
        d.world.calendar.as_mut().unwrap().0 = mode;
        d.idle();
        assert!(!d.labels.contains("离线漫游"));
        assert!(d.labels.contains("HP ") && d.labels.lines().any(|s| s == "1"));
    }
}

#[test]
#[ignore = "requires a system CJK font"]
fn narrow_shortcuts_keep_full_names_and_cost() {
    let mut d = Driver::new();
    theme::fonts::install_for_test(&d.ctx).unwrap();
    d.pixels = [430, 370];
    d.settings.scale = UiScale::Percent125;
    d.world.survival.as_mut().unwrap().needs.near_spawn = true;
    let _ = d.layout(vec![], None, |out| {
        visible(out, "首击不采集");
        visible(out, "Esc 释放鼠标");
    });
    for edge in [Edge::Press, Edge::Release] {
        let _ = d
            .game
            .event(input::Event::Button(Button::Left, edge), false);
    }
    let _ = d.layout(vec![], None, |out| {
        let hp = visible(out, "HP 100");
        assert_eq!(hp, visible(out, "K 领食水与绷带"));
    });
    d.dpi = 1.25;
    let text = "右键提交 · 需32/有64 · 2弯 · 起点 #18446744073709551615·口3 · Esc/P 取消";
    let _ = d.layout(vec![], Some((Hint { text, invalid: false }, None)), |out| {
        let pipe = visible(out, text);
        assert!(pipe.top() > 148. && pipe.bottom() < 230.);
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == text && t.galley.rows.len() > 1)));
    });
    d.aim(exa_protocol::BIRCH_WOOD, Harvest::Available);
    d.block = Some(exa_native_client::industry::BlockHint {
        place: Some(exa_native_client::industry::Placement {
            cell: [0; 3],
            block: exa_protocol::BIRCH_LEAVES,
            blocked: None,
        }),
        ..d.block.unwrap()
    });
    for dpi in [1., 1.25] {
        d.dpi = dpi;
        let _ = d.layout(vec![], None, |out| {
            let rect = visible(out, "左键采集");
            assert!(visible(out, "白桦原木").bottom() < rect.top());
            assert_eq!(rect, visible(out, "右键放置白桦树叶（消耗 1）"));
        });
    }
}

#[test]
#[ignore = "requires a system CJK font"]
fn narrow_warnings_fit_before_goals_and_panels() {
    let mut d = Driver::new();
    theme::fonts::install_for_test(&d.ctx).unwrap();
    d.pixels = [430, 370];
    d.settings.scale = UiScale::Percent125;
    critical(&mut d, WorldClock::default());
    d.world.hp = 2;
    d.world.flying = false;
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.damage_in = 1;
    n.thermal.shelter = Shelter::Enclosed;
    for dpi in [1., 1.25] {
        d.dpi = dpi;
        d.panel = Panel::None;
        d.world.container_error.clear();
        d.idle();
        d.world.container_error = "目标太远或被遮挡。".into();
        for panel in [Panel::None, Panel::Inventory, Panel::Craft] {
            d.panel = panel;
            let _ = d.layout(vec![], None, |out| {
                visible(out, "HP 2/100");
                visible(out, "脱水且饥饿 · 1 秒后扣血 · 补水并进食");
                visible(out, "生命垂危");
                if panel == Panel::None {
                    let result = visible(out, "靠近后重新瞄准");
                    assert!(result.top() > visible(out, "生命垂危").bottom());
                    assert!(result.bottom() < visible(out, "左键开始控制视角").top());
                    visible(out, "短休 2 分 38 秒 · 暂停回血");
                    visible(out, "饱食 0%");
                    visible(out, "水分 0%");
                    visible(out, "32°C ↓ 严重失温");
                }
            });
            if panel != Panel::None {
                assert!(!d.labels.contains("开局"));
                assert!(d.content.unwrap().top() > d.hud.regions[0].bottom());
            }
        }
    }
}

#[test]
#[ignore = "requires a system CJK font"]
fn survival_overlay() {
    let mut clock = WorldClock::default();
    for _ in 0..(20 * 1440 + 15 * 60 + 59) * 1800 {
        clock.advance_tick();
    }
    assert_eq!(clock.calendar(), (21, 23, 59));
    for pixels in [[800, 500], [1280, 720], [1280, 800], [2560, 1600]] {
        for scale in [
            UiScale::Auto,
            UiScale::Percent100,
            UiScale::Percent110,
            UiScale::Percent125,
        ] {
            let mut d = Driver::new();
            theme::fonts::install_for_test(&d.ctx).unwrap();
            d.pixels = pixels;
            d.settings.scale = scale;
            d.redraw = true;
            check(&mut d, clock);
            eprintln!("Checked survival HUD {pixels:?} {scale:?}");
        }
    }
}

#[test]
fn healthy_corners_and_transient_feedback_leave_the_aim_clear() {
    for (pixels, dpi) in [([1280, 800], 1.5), ([430, 370], 1.25)] {
        for motion in [true, false] {
            let mut d = Driver::new();
            d.pixels = pixels;
            d.dpi = dpi;
            d.settings.scale = UiScale::Percent125;
            d.settings.motion = motion;
            d.redraw = true;
            d.world.survival.as_mut().unwrap().needs.feedback = "采得一份野果。".into();
            let receipt = |out: &FullOutput| {
                let label = visible(out, "采得一份野果");
                let center = vec2(pixels[0] as f32, pixels[1] as f32) / (2. * out.pixels_per_point);
                let hp = visible(out, "HP 100");
                let clock = visible(out, "第 1 天");
                assert!(hp.right() < clock.left() && hp.top() < center.y * 0.25);
                assert!(clock.left() > center.x && clock.top() < center.y * 0.25);
                assert!(label.left() <= hp.left() && label.bottom() < center.y - 12.);
                for name in ["饱食 98%", "水分 96%", "疲劳 0%", "WASD", "F1 收起"] {
                    visible(out, name);
                }
                let mut opacity = [0; 2];
                for shape in &out.shapes {
                    match &shape.shape {
                        Shape::Text(t) if t.galley.text().contains("采得一份野果") => {
                            opacity[0] = t.galley.job.sections[0].format.color.a();
                        }
                        Shape::Rect(r) if r.rect == label => opacity[1] = r.fill.a(),
                        _ => {}
                    }
                }
                assert!(opacity.iter().all(|&alpha| alpha > 0));
                opacity
            };
            let mut initial = [0; 2];
            let _ = d.layout(vec![], None, |out| initial = receipt(out));
            assert!(
                !d.labels.contains("°C")
                    && !d.labels.contains("玩家")
                    && !d.labels.contains("空手")
            );
            d.time += 2.8;
            let _ = d.layout(vec![], None, |out| {
                for (before, after) in initial.into_iter().zip(receipt(out)) {
                    if motion {
                        assert!(after < before);
                    } else {
                        assert_eq!(after, before);
                    }
                }
            });
            d.time += 0.2;
            d.idle();
            assert!(!d.labels.contains("采得一份野果"));
        }
    }
}

#[test]
fn clock_uses_projected_precipitation_and_never_infers_it_from_temperature() {
    use exa_native_client::weather::Weather;
    let mut d = Driver::new();
    d.world.survival.as_mut().unwrap().needs.thermal.temperature = 3200;
    let f = frame(&d.game, &d.world, false, d.generation);
    for (rain, snow, cloud, expected) in [
        (0., 0., 0., "晴"),
        (0., 0., 1., "多云"),
        (0.5, 0., 1., "雨"),
        (0., 0.5, 1., "雪"),
    ] {
        let w = Weather {
            seconds: 0.,
            rain,
            snow,
            cloud,
            wind: 0.,
            wetness: 0.,
        };
        assert!(readings::heading(&f, Some(w)).ends_with(expected));
    }
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires Vulkan, CJK fonts and a fresh EXA_HOST_TEST_DIR"]
fn pit_and_blocked_cost() -> anyhow::Result<()> {
    let mut probe = pollster::block_on(crate::painter::Probe::isolated("pit"))?;
    let mut d = pit_driver();
    d.ctx = Context::default();
    theme::style(&d.ctx);
    theme::fonts::install_for_test(&d.ctx)?;
    d.settings.scale = UiScale::Percent125;
    for (name, pixels) in [("narrow", [430, 370]), ("wide", [1280, 800])] {
        d.pixels = pixels;
        let mut frame = FullOutput::default();
        let _ = d.layout(vec![], None, |out| {
            for text in [
                "右键垫脚",
                "挖台阶",
                "角色挡住了位置",
                "左键采集",
                "可采集 ×1",
                "石块 ×1 暂不可放",
                "自己挡住",
            ] {
                visible(out, text);
            }
            frame = out.clone();
        });
        probe.capture(
            &d.ctx,
            &mut frame,
            name,
            pixels,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )?;
    }
    Ok(())
}

#[cfg(feature = "gpu")]
#[test]
#[ignore = "requires Vulkan, CJK fonts and a fresh EXA_HOST_TEST_DIR"]
fn target_with_competing_warnings() -> anyhow::Result<()> {
    let mut probe = pollster::block_on(crate::painter::Probe::isolated("warnings"))?;
    let mut d = Driver::new();
    d.ctx = Context::default();
    theme::style(&d.ctx);
    theme::fonts::install_for_test(&d.ctx)?;
    d.settings.scale = UiScale::Percent125;
    critical(&mut d, WorldClock::default());
    d.world.flying = false;
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.rest = None;
    n.wounds[0].bleeding = 2;
    n.wounds[0].damage = 20;
    d.aim(exa_protocol::BIRCH_WOOD, Harvest::Available);
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    shift(&mut d, Edge::Press);
    for (name, pixels, dpi) in [("wide", [1280, 800], 1.5), ("narrow", [430, 370], 1.25)] {
        d.pixels = pixels;
        d.dpi = dpi;
        let mut frame = FullOutput::default();
        let mut card = Rect::NOTHING;
        let _ = d.layout(vec![], None, |out| {
            let title = visible(out, "白桦原木");
            let info = visible(out, "坐标");
            let center = vec2(pixels[0] as f32, pixels[1] as f32) / (2. * out.pixels_per_point);
            let bounds = title.union(info);
            card = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Rect(r) if r.rect.contains_rect(bounds) => Some(r.rect),
                    _ => None,
                })
                .unwrap();
            assert!((card.center().x - center.x).abs() < 0.1);
            assert!(card.bottom() < center.y - 12.);
            for text in [
                "生命垂危",
                "饱食 0%",
                "第 1 天",
                "F1 收起",
                "失温 · 5 秒后扣血",
                "脱水且饥饿",
                "流血 ·",
                "32°C",
            ] {
                assert!(visible(out, text).bottom() < center.y - 12.);
            }
            assert!(visible(out, "左键采集").top() > center.y + 12.);
            visible(out, "耐久 1/60");
            frame = out.clone();
        });
        assert!(!d.hud.consumes(Some(card.center())));
        assert!(d.hud.regions.iter().all(|r| !r.intersects(card)));
        probe.capture(
            &d.ctx,
            &mut frame,
            name,
            pixels,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )?;
    }
    Ok(())
}
