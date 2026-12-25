//! Fresh default-seed survival with virtual walking and gathering. Submit through displayed Controller projections.
use super::super::{Action, Event, Recipe};
use crate::{
    controller::Ui,
    input::{self, Button, Edge, Key, Mode, Panel},
    inventory::{Click, Slot},
    settings::{Mode as Launch, Startup},
    Command, CommandError, Controller, Destination, Flow, Host,
};
use exa_protocol::{
    GameMode, InventoryEntry, ItemInstance, Profession, RecipeOperation, Skill, CROWBAR,
};
use exa_simulation::{targeting::target_block, DT};
use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const WOOD: &str = "exa:pine_wood";
const PLANK: &str = "exa:plank";
const STONE: &str = "exa:stone";
const HAMMER: &str = "exa:craft/stone_hammer";
const CHAIR: &str = "exa:furniture/chair";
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

fn directory() -> PathBuf {
    let root = std::env::var_os("EXA_HOST_TEST_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/native-crafting"),
        PathBuf::from,
    );
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = root.join(format!("crafting-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir(&dir).unwrap();
    eprintln!("isolated crafting directory {dir:?}");
    dir
}

fn isolated() -> (Controller, Startup) {
    let dir = directory();
    let start = Startup::resolve(["--singleplayer", "--survival"], &dir, Some(&dir), |key| {
        (key == "EXA_SAVE_PATH").then(|| dir.join("world.bin").into_os_string())
    })
    .unwrap();
    let (mut game, _) =
        Controller::open_with_launcher(&start, Mode::Virtual, exa_local_server::start).unwrap();
    assert!(game.set_identity_path(dir.join("id")));
    let _ = game.focus(true);
    let _ = game.menu_presented();
    let _ = game.menu_presented();
    wait(&mut game, |g| {
        let frame = g.frame();
        frame.flow == Flow::World
            && frame.connected
            && frame.local_running
            && frame.world.body.grounded
            && g.craft_state().owner.is_some()
    });
    (game, start)
}

// Use the login catalogue with temporary client slots for preflight and local rejection. Never submit synthetic supplies.
#[test]
fn repair_preflight_pins_target_and_hammer_with_same_revision() {
    let dir = directory();
    let mut h = Host::with_launcher(exa_local_server::start);
    assert!(h.set_identity_path(dir.join("id")));
    h.enter(Destination::Singleplayer {
        save: dir.join("world.bin"),
        name: "维修预检".into(),
        mode: GameMode::Survival,
    });
    let until = Instant::now() + Duration::from_secs(45);
    while h.frame().flow != Flow::World || !h.frame().world.body.grounded {
        h.tick(0., None);
        assert!(
            Instant::now() < until,
            "Session check failed: {:?}",
            h.frame()
        );
        thread::sleep(Duration::from_millis(10));
    }
    let tool = |id: &str, tag, durability| {
        Some(InventoryEntry {
            item_id: id.into(),
            quantity: 1,
            instance: Some(ItemInstance {
                uuid: [tag; 16],
                durability,
            }),
        })
    };
    let slots = &mut h.session.model.inventory.slots;
    slots[9] = tool(CROWBAR, 1, 35);
    slots[10] = tool(HAMMER, 2, 20);
    slots[11] = Some(InventoryEntry {
        item_id: "exa:craft/scrap".into(),
        quantity: 2,
        instance: None,
    });
    for slot in [9, 10] {
        let catalog = h.craft_catalog().unwrap();
        let find = |id: &str| catalog.iter().find(|row| row.id == id).unwrap();
        let small = find("exa:repair_crowbar_small");
        assert_eq!(small.targets.len(), 2);
        assert!(
            small.targets[0]
                .prepare
                .as_ref()
                .unwrap_err()
                .contains("耐久上限"),
            "Missing durability limit warning"
        );
        assert_eq!(small.targets[1].item.slot, 9);
        assert_eq!(small.tools[0].instances[0].slot, 10);
        let standard = find("exa:repair_crowbar_standard");
        assert!(
            standard.targets[1]
                .prepare
                .as_ref()
                .unwrap_err()
                .contains("技能等级不足"),
            "Missing skill requirement warning"
        );
        let action = *small.targets[1].prepare.as_ref().unwrap();
        h.dispatch(h.scope, Command::Craft(action)).unwrap();
        let selection = h.craft_state().selection.unwrap();
        assert_eq!(selection.target_slot, Some(9));
        let start = selection.start;
        let item = h.session.model.inventory.slots[slot].as_mut().unwrap();
        item.instance.as_mut().unwrap().uuid[0] += 1;
        assert_eq!(
            h.dispatch(h.scope, Command::Craft(start)),
            Err(CommandError::Stale)
        );
        assert_eq!(h.session.craft_pending(), None);
    }
    h.request_exit();
    while h.frame().flow != Flow::Exited {
        h.tick(0., None);
        assert!(
            Instant::now() < until,
            "Session check failed: {:?}",
            h.frame()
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

fn hammer(g: &Controller) -> ItemInstance {
    g.frame()
        .world
        .inventory
        .iter()
        .find(|e| e.item_id == HAMMER)
        .unwrap()
        .instance
        .unwrap()
}

fn panel(g: &mut Controller, panel: Panel) {
    let _ = g.set_ui(Ui {
        panel,
        ..Ui::default()
    });
}

fn mine(g: &mut Controller, yaw: f32, pitch: f32) {
    // Wait six authoritative steps after the last receipt for mining cooldown.
    let tick = |g: &Controller| g.frame().world.online().unwrap().tick().unwrap();
    let ready = tick(g) + 6;
    wait(g, |g| tick(g) >= ready);
    let f = g.frame();
    let m = f.world;
    let pos = target_block(&m.terrain, m.body.position, yaw, pitch)
        .unwrap()
        .position;
    let block = m.terrain.get(pos);
    let name = m
        .item_registry
        .as_ref()
        .unwrap()
        .block_item_id(block)
        .unwrap()
        .to_owned();
    let n = count(g, &name);
    eprintln!("gather {name} {pos:?}");
    assert_eq!(
        g.dispatch(
            f.scope,
            Command::EditBlock {
                yaw,
                pitch,
                place: false
            }
        )
        .dispatch,
        Some(Ok(()))
    );
    wait(g, |g| {
        let error = &g.frame().world.container_error;
        assert!(error.is_empty(), "{error}");
        count(g, &name) == n + 1
    });
}

fn harvest(g: &mut Controller) {
    let _ = g.event(input::Event::Button(Button::Left, Edge::Press), false);
    let _ = g.event(input::Event::Button(Button::Left, Edge::Release), true);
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
            let _ = g.tick(DT);
            thread::sleep(Duration::from_millis(36));
        }
        let _ = g.event(event(Edge::Release), true);
    }
    let _ = g.tick(DT);
    for y in [25.5, 26.5] {
        let [x, eye, z] = g.camera().unwrap().eye;
        let (dx, dz) = (40.01 - x, 26.5 - z);
        mine(g, dx.atan2(-dz), (y - eye).atan2(dx.hypot(dz)));
    }
    assert_eq!(count(g, WOOD), 2);
    for _ in 0..10 {
        if count(g, STONE) >= 2 {
            break;
        }
        let height = g.frame().world.body.position[1];
        mine(g, 0., -1.45);
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            thread::sleep(Duration::from_millis(36));
            let _ = g.tick(DT);
            let body = g.frame().world.body;
            if body.grounded && body.position[1] < height - 0.9 {
                break;
            }
            assert!(Instant::now() < until, "waiting for landing {body:?}");
        }
    }
    assert_eq!(count(g, STONE), 2);
}

fn row<'a>(g: &'a Controller, id: &str) -> &'a Recipe {
    g.craft_catalog()
        .unwrap()
        .iter()
        .find(|r| r.id == id)
        .unwrap()
}

fn send(g: &mut Controller, action: Action) -> Result<(), CommandError> {
    g.dispatch(g.frame().scope, Command::Craft(action))
        .dispatch
        .unwrap()
}

fn prepare(g: &mut Controller, id: &str, target: Option<u8>) -> Action {
    let r = row(g, id);
    assert!(r.reason.is_none(), "Recipe {id} unavailable");
    let action = match target {
        None => r.prepare.unwrap(),
        Some(slot) => *r
            .targets
            .iter()
            .find(|t| t.item.slot == slot)
            .unwrap()
            .prepare
            .as_ref()
            .unwrap(),
    };
    send(g, action).unwrap();
    let state = g.craft_state();
    assert_eq!(state.pending_id, None);
    let selection = state.selection.unwrap();
    assert_eq!((selection.recipe_id, selection.target_slot), (id, target));
    selection.start
}

fn receipt(g: &mut Controller, id: u64, event: Event) {
    wait(g, |g| {
        let state = g.craft_state();
        state.pending_id.is_none()
            && state.event == Some(event)
            && state.owner.unwrap().result.as_ref().unwrap().request_id == id
    });
    let owner = g.craft_state().owner.unwrap();
    assert_eq!(owner.request_id, id);
    eprintln!(
        "receipt {id} {event:?} revision {} {:?}",
        g.frame().world.inventory.revision,
        owner.progression
    );
}

fn complete(g: &mut Controller, id: &str, slot: Option<u8>) {
    let before = g.frame().world.inventory.clone();
    let start = prepare(g, id, slot);
    let ticks = row(g, id).duration_ticks;
    send(g, start).unwrap();
    let request = g.craft_state().pending_id.unwrap();
    assert_eq!(send(g, start), Err(CommandError::Stale));
    panel(g, Panel::None);
    receipt(g, request, Event::Started);
    let active = g.craft_state().owner.unwrap().active.as_ref().unwrap();
    assert_eq!(active.action_id, request);
    assert_eq!((active.recipe_id.as_str(), active.target_slot), (id, slot));
    assert_eq!(active.total_ticks, ticks);
    assert!(active.remaining_ticks > 0);
    assert_eq!(g.frame().world.inventory, before);
    receipt(g, request, Event::Completed);
    assert_eq!(g.frame().world.inventory.revision, before.revision + 1);
    assert!(g.craft_state().owner.unwrap().active.is_none());
    panel(g, Panel::Craft);
    assert_eq!(send(g, start), Err(CommandError::Stale));
}

#[test]
fn survival_profession_cancel_make_and_dismantle() {
    let (mut g, launch) = isolated();
    harvest(&mut g);
    panel(&mut g, Panel::Craft);
    let rows = g.craft_catalog().unwrap();
    assert_eq!(rows.len(), 38);
    assert!(std::ptr::eq(rows, g.craft_catalog().unwrap()));
    let repair = row(&g, "exa:repair_crowbar_small");
    assert!(matches!(
        repair.operation,
        RecipeOperation::Repair { restore: 8, .. }
    ));
    assert_eq!(repair.targets[0].item.slot, 0);
    assert!(repair.targets[0].prepare.is_err());
    assert!(repair.reason.is_some());
    assert_eq!(row(&g, SAW).materials[0].have, 2);

    let first = prepare(&mut g, SAW, None);
    let old_clear = g.craft_state().selection.unwrap().clear;
    let next = prepare(&mut g, SAW, None);
    assert_eq!(send(&mut g, first), Err(CommandError::Stale));
    assert_eq!(send(&mut g, old_clear), Err(CommandError::Stale));
    let clear = g.craft_state().selection.unwrap().clear;
    send(&mut g, clear).unwrap();
    assert_eq!(send(&mut g, next), Err(CommandError::Stale));
    let blurred = prepare(&mut g, SAW, None);
    let _ = g.focus(false);
    let _ = g.focus(true);
    assert_eq!(send(&mut g, blurred), Err(CommandError::Stale));
    let closed = prepare(&mut g, SAW, None);
    panel(&mut g, Panel::Inventory);
    panel(&mut g, Panel::Craft);
    assert_eq!(send(&mut g, closed), Err(CommandError::Stale));
    let moved = prepare(&mut g, SAW, None);
    let revision = g.frame().world.inventory.revision;
    let quick = g
        .inventory()
        .unwrap()
        .click(Slot::Player(0), Click::Quick)
        .unwrap();
    assert_eq!(
        g.dispatch(g.frame().scope, Command::Inventory(quick))
            .dispatch,
        Some(Ok(()))
    );
    wait(&mut g, |g| g.frame().world.inventory.revision > revision);
    assert_eq!(send(&mut g, moved), Err(CommandError::Stale));
    let unconfirmed = prepare(&mut g, SAW, None);
    let choose = g.craft_state().skills[0].select.unwrap();
    send(&mut g, choose).unwrap();
    let id = g.craft_state().pending_id.unwrap();
    assert!(g.craft_state().cancel.is_none());
    receipt(&mut g, id, Event::Profession);
    assert_eq!(send(&mut g, unconfirmed), Err(CommandError::Stale));
    assert_eq!(send(&mut g, choose), Err(CommandError::Stale));
    assert_eq!(
        g.craft_state().owner.unwrap().progression.profession(),
        Some(Profession::Carpenter)
    );

    let before = g.frame().world.inventory.clone();
    let start = prepare(&mut g, SAW, None);
    send(&mut g, start).unwrap();
    assert!(g.craft_state().cancel.is_some());
    let id = g.craft_state().pending_id.unwrap();
    receipt(&mut g, id, Event::Started);
    let cancel = g.craft_state().cancel.unwrap();
    send(&mut g, cancel).unwrap();
    let cancellation = g.craft_state().pending_id.unwrap();
    assert_eq!(send(&mut g, cancel), Err(CommandError::Stale));
    receipt(&mut g, cancellation, Event::Interrupted);
    assert_eq!(g.frame().world.inventory, before);
    assert_eq!(g.craft_state().skills[0].xp, 10);

    let start = prepare(&mut g, SAW, None);
    send(&mut g, start).unwrap();
    let id = g.craft_state().pending_id.unwrap();
    panel(&mut g, Panel::None);
    receipt(&mut g, id, Event::Started);
    let _ = g.event(input::Event::Button(Button::Left, Edge::Press), false);
    let _ = g.event(input::Event::Button(Button::Left, Edge::Release), true);
    for edge in [Edge::Press, Edge::Release] {
        let _ = g.event(
            input::Event::Key {
                physical: Key::F,
                logical: Key::F,
                edge,
                modifiers: Default::default(),
            },
            false,
        );
    }
    let _ = g.tick(DT);
    receipt(&mut g, id, Event::Interrupted);
    assert_eq!(g.frame().world.inventory, before);
    assert_eq!(g.craft_state().skills[0].xp, 10);
    panel(&mut g, Panel::Craft);

    complete(&mut g, SAW, None);
    complete(&mut g, SAW, None);
    assert_eq!((count(&g, WOOD), count(&g, PLANK)), (0, 8));
    complete(&mut g, "exa:craft_stone_hammer", None);
    assert_eq!((count(&g, STONE), count(&g, PLANK)), (0, 7));
    let original = hammer(&g);
    assert_eq!(original.durability, 40);
    let tool = &row(&g, "exa:craft_chair").tools[0];
    assert_eq!(tool.wear, 1);
    assert_eq!(tool.instances[0].entry.instance, Some(original));
    complete(&mut g, "exa:craft_chair", None);
    assert_eq!((count(&g, CHAIR), count(&g, PLANK)), (1, 3));
    assert_eq!(hammer(&g).durability, 39);
    let slot = row(&g, "exa:dismantle_chair").targets[0].item.slot;
    let old = prepare(&mut g, "exa:dismantle_chair", Some(slot));
    let mut saved = g.frame().world.inventory.clone();
    // Save slots and instances. Reconnected inventory revisions start at zero.
    saved.revision = 0;
    let _ = g.disconnect();
    wait(&mut g, |g| {
        g.frame().flow == Flow::Home && !g.frame().shutdown_pending
    });
    assert!(!g.frame().local_error);
    let _ = g.start(&launch, Launch::Survival).unwrap();
    wait(&mut g, |g| {
        g.frame().flow == Flow::World
            && g.frame().world.body.grounded
            && g.craft_state().owner.is_some()
    });
    panel(&mut g, Panel::Craft);
    assert_eq!(send(&mut g, old), Err(CommandError::Stale));
    assert_eq!(g.frame().world.inventory, saved);
    assert_eq!(g.craft_state().skills[0].xp, 16);
    complete(&mut g, "exa:dismantle_chair", Some(slot));
    assert_eq!((count(&g, CHAIR), count(&g, PLANK)), (0, 5));
    assert_eq!(
        hammer(&g),
        ItemInstance {
            durability: 38,
            ..original
        }
    );
    let p = &g.craft_state().owner.unwrap().progression;
    assert_eq!(p.experience(Skill::Carpentry), 18);
    assert_eq!(p.experience(Skill::Mechanics), 2);
    eprintln!(
        "dismantled slot {slot}, hammer {original:?} to {:?}, five planks",
        hammer(&g)
    );
    let _ = g.request_exit();
    wait(&mut g, |g| {
        g.frame().flow == Flow::Exited && !g.frame().shutdown_pending
    });
}
