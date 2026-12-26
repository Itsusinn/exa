//! Synthetic published clocks and private snapshots, with real HUD input and layout.
use super::*;
use exa_protocol::{BANDAGE, BERRIES, DRINK, TICKS_PER_SECOND};

const HOUR: u64 = 3600 * TICKS_PER_SECOND;
const DUSK: u64 = 9 * HOUR;
const NIGHT: u64 = 11 * HOUR;
const DAWN: u64 = 22 * HOUR;

fn clock(ticks: u64) -> WorldClock {
    let mut clock = WorldClock::default();
    for _ in 0..ticks {
        clock.advance_tick();
    }
    clock
}

fn show(d: &mut Driver, time: WorldClock) {
    d.world.calendar = Some((GameMode::Survival, time));
    d.idle();
}

fn review() -> Driver {
    let mut d = Driver::new();
    d.settings.survival_tutorial_complete = true;
    d.redraw = true;
    d.idle();
    let _ = d.send(key(Key::F1));
    d
}

#[test]
fn learned_steps_never_supply_a_missing_knife_or_provisions() {
    let mut d = review();
    assert!(d.labels.contains("食物 0  饮用水 0  绷带 0") && d.labels.contains("按 H 采果"));
    d.world.survival.as_mut().unwrap().needs.near_spawn = true;
    d.idle();
    assert!(d.labels.contains("按 K 领食水和绷带"));
    d.world.survival.as_mut().unwrap().needs.claim_in = 30;
    d.world.inventory.slots[35] = Some(stack(BERRIES));
    d.world.inventory.slots[1] = Some(stack(RATION));
    d.idle();
    assert!(d.labels.contains("食物 2  饮用水 0") && d.labels.contains("搜箱找饮用水"));
    assert!(!d.labels.contains("按 K"));
    d.world.inventory.slots[2] = Some(stack(DRINK));
    d.world.inventory.slots[8] = Some(stack(BANDAGE));
    d.idle();
    assert!(d.labels.contains("食物 2  饮用水 1  绷带 1") && d.labels.contains("天黑前"));
    d.world.inventory.slots[8] = None;
    d.world.inventory.slots[31] = Some(InventoryEntry {
        quantity: 2,
        ..stack("exa:craft/cloth")
    });
    d.idle();
    assert!(d.labels.contains("搜箱找绷带") && !d.labels.contains("用石刀"));
    d.world.inventory.slots[32] = Some(knife());
    d.idle();
    assert!(d.labels.contains("Tab → C 用石刀"));
    d.world.inventory.slots[31].as_mut().unwrap().quantity = 1;
    d.idle();
    assert!(d.labels.contains("布料") && !d.labels.contains("Tab → C"));
    d.world.inventory.slots[32] = None;
    d.idle();
    assert!(d.labels.contains("搜箱找绷带"));
    d.world.survival.as_mut().unwrap().life.generation += 1;
    d.world.inventory.slots.fill(None);
    d.idle();
    assert!(d.labels.contains("F1 开局回顾") && !d.labels.contains("食物 2"));
    let _ = d.send(key(Key::F1));
    assert!(d.labels.contains("食物 0  饮用水 0  绷带 0"));
}

#[test]
fn evening_and_night_follow_the_clock_and_only_enclosure_offers_sheltered_rest() {
    let mut d = review();
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    assert_eq!(d.game.capture(), Capture::Captured);
    show(&mut d, clock(DUSK - 1));
    assert!(d.labels.contains("食物 0"));
    show(&mut d, clock(DUSK));
    assert!(d.labels.contains("傍晚") && d.labels.contains("感知中"));
    d.world.survival.as_mut().unwrap().needs.thermal.shelter = Shelter::Open;
    show(&mut d, clock(NIGHT - 1));
    assert!(d.labels.contains("傍晚") && d.labels.contains("露天") && d.labels.contains("三面墙"));
    show(&mut d, clock(NIGHT));
    assert!(d.labels.contains("夜间") && !d.labels.contains("傍晚"));
    for (state, label, rest) in [
        (Shelter::Surveying, "感知中", false),
        (Shelter::Covered, "仅遮顶", false),
        (Shelter::Enclosed, "庇护", true),
        (Shelter::Covered, "仅遮顶", false),
        (Shelter::Open, "露天", false),
    ] {
        d.world.survival.as_mut().unwrap().needs.thermal.shelter = state;
        d.idle();
        assert!(d.labels.contains(label));
        assert_eq!(d.labels.contains("确认安全"), rest);
        assert_eq!(d.labels.contains("Z 短休"), rest);
    }
    d.world.survival.as_mut().unwrap().needs.fatigue = 5600;
    d.idle();
    assert!(d.labels.contains("先找庇护再短休"));
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.fatigue = 0;
    n.thermal.shelter = Shelter::Enclosed;
    n.thermal.cold = Cold::Chilly;
    show(&mut d, clock(16 * HOUR));
    assert!(d.labels.contains("回暖") && !d.labels.contains("天亮了"));
    d.world.survival.as_mut().unwrap().needs.rest = Some(RestView {
        action_id: 1,
        remaining_seconds: 30,
        healing_blocked: false,
        heal_in: 1,
    });
    d.idle();
    assert!(d.labels.contains("留意敌人") && !d.labels.contains("按 Z 短休"));
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.rest = None;
    n.water = 5000;
    d.idle();
    assert!(d.labels.contains("先补食水") && !d.labels.contains("按 Z 短休"));
}

#[test]
fn only_an_adjacent_live_night_to_day_transition_unlocks_the_morning_route() {
    let mut d = review();
    let dawn = clock(DAWN);
    show(&mut d, dawn);
    assert!(!d.labels.contains("天亮了"));
    show(&mut d, clock(DAWN - TICKS_PER_SECOND - 1));
    show(&mut d, dawn);
    assert!(!d.labels.contains("天亮了"));
    let _ = d.send(key(Key::F1));
    show(&mut d, clock(DAWN - 1));
    assert!(d.labels.contains("夜间保暖"));
    show(&mut d, dawn);
    assert!(d.labels.contains("天亮了") && !d.labels.contains("规划供水"));
    let _ = d.send(key(Key::F1));
    d.idle();
    assert!(d.labels.contains("道路与村庄") && d.labels.contains("规划供水"));
    show(&mut d, clock(DAWN + TICKS_PER_SECOND));
    assert!(d.labels.contains("天亮了"));
    show(&mut d, dawn);
    assert!(!d.labels.contains("天亮了"));
    show(&mut d, clock(DAWN - 1));
    show(&mut d, dawn);
    show(&mut d, clock(DAWN + 24 * HOUR));
    assert!(!d.labels.contains("天亮了"));
}

#[test]
fn morning_route_yields_to_live_supplies_at_seven() {
    let mut d = review();
    let mut time = clock(DAWN - 1);
    show(&mut d, time);
    // Keep receiving the same character's clock between the two rendered boundaries.
    for _ in 0..HOUR {
        time.advance_tick();
        d.hud.goals.daylight.observe(time);
    }
    show(&mut d, time);
    assert!(d.labels.contains("天亮了") && d.labels.contains("规划供水"));
    d.world.inventory.slots[0] = Some(stack(BERRIES));
    time.advance_tick();
    show(&mut d, time);
    assert!(d.labels.contains("食物 1") && !d.labels.contains("天亮了"));
}

#[test]
fn a_new_owner_or_an_observation_gap_cannot_inherit_the_last_night_frame() {
    let night = clock(DAWN - 1);
    let morning = clock(DAWN);
    for reset in [
        "session",
        "player",
        "successor",
        "death",
        "focus",
        "clock",
        "sandbox",
        "demo",
        "disconnect",
        "source",
        "loading",
        "hud",
    ] {
        let mut d = review();
        show(&mut d, night);
        match reset {
            "session" => d.generation += 1,
            "player" => d.world.player_id += 1,
            "successor" => d.world.survival.as_mut().unwrap().life.generation += 1,
            "death" => {
                d.world.survival.as_mut().unwrap().life.died_at = Some(night);
                d.idle();
                d.world.survival.as_mut().unwrap().life.died_at = None;
            }
            "focus" => {
                d.focused = false;
                d.idle();
                d.focused = true;
            }
            "clock" => {
                d.world.calendar = None;
                d.idle();
            }
            "sandbox" => {
                d.world.calendar = Some((GameMode::Sandbox, night));
                d.idle();
                assert!(!d.labels.contains("开局"));
            }
            "demo" => {
                d.demo = true;
                d.idle();
                d.demo = false;
            }
            "disconnect" | "source" => {
                let mut f = frame(&d.game, &d.world, false, d.generation);
                if reset == "source" {
                    f.frontier_source = Some(123);
                } else {
                    f.connected = false;
                }
                let _ = d.hud.sync(&d.ctx, &f, true);
            }
            "loading" => {
                d.world.ready = false;
                let f = frame(&d.game, &d.world, false, d.generation);
                let _ = d.hud.sync(&d.ctx, &f, true);
                d.world.ready = true;
            }
            "hud" => d.hud = Hud::default(),
            _ => unreachable!(),
        }
        show(&mut d, morning);
        assert!(
            !d.labels.contains("天亮了") && !d.labels.contains("规划供水"),
            "reset {reset}"
        );
    }
}

#[test]
fn review_yields_to_warnings_crafting_and_panels_in_a_small_window() {
    let mut d = review();
    d.pixels = [430, 370];
    d.dpi = 1.25;
    d.settings.scale = UiScale::Percent125;
    let _ = d
        .game
        .event(input::Event::Button(Button::Left, Edge::Press), false);
    d.idle();
    assert!(d.labels.contains("食物 0") && !d.hud.consumes(Some(Pos2::new(172., 148.))));
    craft_state(&mut d).active = Some(CraftActionView {
        action_id: 5,
        recipe_id: "exa:craft_stone_knife".into(),
        target_slot: None,
        total_ticks: 90,
        remaining_ticks: 45,
    });
    d.idle();
    assert!(d.labels.contains("制作中") && !d.labels.contains("食物 0"));
    craft_state(&mut d).active = None;
    let n = &mut d.world.survival.as_mut().unwrap().needs;
    n.water = 0;
    n.damage_in = 3;
    n.wounds[0].bleeding = 2;
    for panel in [Panel::None, Panel::Inventory, Panel::Craft] {
        d.panel = panel;
        d.idle();
        assert!(d.labels.contains("流血") && d.labels.contains("3 秒后扣血"));
        assert!(!d.labels.contains("食物 0") && !d.labels.contains("按 H 采果"));
    }
}
