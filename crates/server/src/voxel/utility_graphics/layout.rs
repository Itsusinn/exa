//! A disposable rehearsal, never applied to the graphics checkpoint.
//! Sample grounded poses, not a client walk. Crafting and edits use the server.
use super::*;
use exa_industry::power::Connection;
use exa_simulation::{
    equipment::{connected, gather_target, occupied_cells, ports, target},
    overlaps_grid,
    utility::water_connection,
    EYE_HEIGHT,
};
use EquipmentKind::{Cable, Generator, Pipe, Pump, Tank, Valve, WaterIntake, WaterPurifier};

// Placement order = device IDs 1..=15. C2c plant(true) translated +41 in Y.
// (kind, x, z, zero-based hotbar slot after the B6 recipe sequence).
const PLAN: [(EquipmentKind, i32, i32, u8); 15] = [
    (Tank, 27, 40, 3),
    (Pump, 29, 40, 7),
    (Valve, 30, 40, 5),
    (Pipe, 31, 40, 4),
    (Tank, 32, 40, 3),
    (WaterIntake, 27, 39, 0),
    (Cable, 29, 39, 6),
    (WaterPurifier, 32, 39, 8),
    (Cable, 27, 38, 6),
    (Cable, 28, 38, 6),
    (Cable, 29, 38, 6),
    (Cable, 30, 38, 6),
    (Cable, 31, 38, 6),
    (Cable, 32, 38, 6),
    (Generator, 30, 37, 2),
];
const FEED: u64 = 12;
const GENERATOR: u64 = 15;

fn advance(w: &mut VoxelWorld, rx: &mut Receiver, ticks: u16) {
    for _ in 0..ticks {
        w.tick();
        while rx.try_recv().is_ok() {}
    }
}

fn craft(w: &mut VoxelWorld, rx: &mut Receiver) {
    for (i, recipe) in [
        "plank_from_oak_log",
        "plank_from_oak_log",
        "plank_from_oak_log",
        "craft_stone_hammer",
        "dismantle_toolbox",
        "utility_tank",
        "utility_tank",
        "utility_pipe",
        "utility_valve",
        "utility_cable",
        "utility_cable",
        "utility_pump",
        "utility_generator",
        "utility_intake",
        "utility_purifier",
    ]
    .into_iter()
    .enumerate()
    {
        w.craft_request(
            1,
            CraftRequest {
                player_id: 1,
                generation: 1,
                request_id: i as u64 + 1,
                revision: i as u64,
                action: CraftAction::Start {
                    recipe_id: format!("exa:{recipe}"),
                    target_slot: (recipe == "dismantle_toolbox").then_some(13),
                },
            },
        );
        let view = w.craft_view(1).unwrap();
        let action = view
            .active
            .unwrap_or_else(|| panic!("{recipe} {:?}", view.result));
        advance(w, rx, action.total_ticks);
        assert_eq!(
            w.players[&1].character.inventory.revision,
            i as u64 + 1,
            "{recipe}"
        );
    }
    assert_eq!(w.tick, 1788);
    println!("B6 {:?}", w.players[&1].character.inventory);
}

fn check_ground(map: &Grid, feet: [f32; 3]) {
    assert!(map.solid([feet[0].floor() as i32, Y - 1, feet[2].floor() as i32]));
    assert!(!overlaps_grid(feet, map), "blocked at {feet:?}");
}

// Each target shares X with its station. From +Z face -Z, otherwise face +Z.
fn aim(w: &mut VoxelWorld, x: i32, z: i32, offset_z: f32, height: f32) -> (f32, f32) {
    let feet = [x as f32 + 0.5, Y as f32, z as f32 + 0.5 + offset_z];
    check_ground(&w.terrain, feet);
    let p = w.players.get_mut(&1).unwrap();
    assert!(p.character.body.grounded && !p.actions.flying);
    p.character.body.position = feet;
    let yaw = if offset_z > 0. {
        0.
    } else {
        std::f32::consts::PI
    };
    let pitch = (height - EYE_HEIGHT).atan2(offset_z.abs());
    println!(
        "feet={feet:?} target=({x}.5, {}, {z}.5) yaw={yaw} pitch={pitch}",
        Y as f32 + height
    );
    (yaw, pitch)
}

fn place(w: &mut VoxelWorld, id: u64, spec: (EquipmentKind, i32, i32, u8), offset_z: f32) {
    let (kind, x, z, slot) = spec;
    let (yaw, pitch) = aim(w, x, z, offset_z, 0.);
    let p = w.players.get_mut(&1).unwrap();
    p.character.inventory.selected = slot;
    let hit = target(&w.terrain, p.character.body.position, yaw, pitch).unwrap();
    assert_eq!(
        (hit.position, hit.normal, hit.equipment),
        ([x, Y - 1, z], [0, 1, 0], None)
    );
    let inventory_revision = p.character.inventory.revision;
    w.equipment_command(
        1,
        EquipmentCommand::Place {
            target: hit.position,
            yaw,
            pitch,
            kind,
            axis: 0,
            tank_size: None,
            column_design: None,
            inventory_revision,
            slot,
        },
    );
    let p = &w.players[&1];
    assert!(
        p.actions.container_error.is_empty(),
        "{kind:?} {}",
        p.actions.container_error
    );
    assert_eq!(p.character.inventory.revision, inventory_revision + 1);
    let d = &w.terrain.equipment[&id];
    assert_eq!((d.kind, d.origin), (kind, [x, Y, z]));
    assert!(d.valid() && !d.enabled);
    check_ground(&w.terrain, p.character.body.position);
}

fn inspect(w: &mut VoxelWorld, id: u64) -> (f32, f32) {
    let [x, _, z] = w.terrain.equipment[&id].origin;
    // Stay close enough to look over the valve even when aiming at the floor
    // to replace the cut feed. At z=42 the valve intercepts the placement ray.
    let dz = if id == FEED || z == 40 { 3. } else { -3. };
    let height = if z == 39 { 0.65 } else { 0.5 };
    let angles = aim(w, x, z, dz, height);
    let hit = target(
        &w.terrain,
        w.players[&1].character.body.position,
        angles.0,
        angles.1,
    )
    .unwrap();
    assert_eq!(hit.equipment, Some(id), "{hit:?}");
    angles
}

fn connections(w: &VoxelWorld) {
    let grid = &w.terrain;
    let devices = &grid.equipment;
    assert_eq!(devices.len(), PLAN.len());
    let mut claimed = BTreeSet::new();
    for d in devices.values() {
        for cell in occupied_cells(d) {
            assert!(claimed.insert(cell) && grid.get(cell) == AIR);
        }
    }
    assert_eq!(claimed.len(), 2 * 12 + 13);
    for id in 1..5 {
        assert!(connected(
            ports(&devices[&id])[1],
            ports(&devices[&(id + 1)])[0]
        ));
    }
    assert!(!devices[&2].pump_reversed && devices[&3].opening == 1.);
    for (id, tank, source) in [(6, 1, Some(SOURCE)), (8, 5, None)] {
        let d = &devices[&id];
        let link = water_connection(grid, d.kind, d.origin).unwrap();
        assert_eq!((link.tank_id, link.source), (tank, source));
    }
    let budget = industry::power::budget(w).unwrap();
    for d in devices.values().filter(|d| {
        matches!(
            d.kind,
            Pump | WaterIntake | WaterPurifier | Generator | Cable
        )
    }) {
        assert_eq!(
            budget.connection(d.id),
            Some(Connection::Connected { grid_id: 7 })
        );
    }
}

fn utility(w: &mut VoxelWorld, id: u64, request_id: u64, action: UtilityAction) {
    let (yaw, pitch) = inspect(w, id);
    w.equipment_command(
        1,
        EquipmentCommand::Utility(UtilityRequest {
            player_id: 1,
            generation: 1,
            request_id,
            id,
            revision: w.terrain.equipment[&id].revision,
            yaw,
            pitch,
            action,
        }),
    );
    let result = w.players[&1].actions.utility_reply.as_ref().unwrap();
    assert!(
        result.success && result.request_id == request_id,
        "{result:?}"
    );
}

fn run_plant(w: &mut VoxelWorld, rx: &mut Receiver) {
    let (yaw, pitch) = inspect(w, 2);
    w.equipment_command(
        1,
        EquipmentCommand::Configure {
            id: 2,
            revision: w.terrain.equipment[&2].revision,
            yaw,
            pitch,
            enabled: true,
            opening: 1.,
            pump_reversed: false,
        },
    );
    assert!(w.terrain.equipment[&2].enabled);
    advance(w, rx, 6);
    utility(
        w,
        GENERATOR,
        1,
        UtilityAction::LoadFuel {
            slot: 14,
            expected_inventory_revision: w.players[&1].character.inventory.revision,
        },
    );
    for (request, id) in [(2, GENERATOR), (3, 6), (4, 8)] {
        advance(w, rx, 6);
        utility(w, id, request, UtilityAction::SetEnabled { enabled: true });
    }
    let mut runtime = industrial_runtime::Runtime::default();
    let mut pending = vec![];
    for _ in 0..144 {
        let inputs = runtime.advance_online(w, pending);
        pending = inputs
            .into_iter()
            .map(industrial_runtime::Input::solve)
            .collect();
    }
    let ledger = &w.industry.ledger().utility;
    assert!(ledger.pump_mj > 0 && ledger.intake_mj > 0 && ledger.purifier_mj > 0);
    assert!(ledger.produced > 1);
    println!("Native rehearsal after 144 dispatches: {ledger:?}");
}

fn check_needs(w: &mut VoxelWorld) {
    let (yaw, pitch) = aim(w, 25, 39, -2., 0.);
    let target = [25, Y - 1, 39];
    assert_eq!(
        gather_target(
            &w.terrain,
            w.players[&1].character.body.position,
            yaw,
            pitch
        ),
        Some((target, WATER))
    );
    let before = w.needs_view(&w.players[&1]);
    assert!(before.water < 10_000 && before.near_spawn && before.claim_in == 0);
    let revision = w.players[&1].character.inventory.revision;
    for (request_id, action) in [
        (
            1,
            NeedsAction::Gather {
                target,
                expected: WATER,
                yaw,
                pitch,
            },
        ),
        (2, NeedsAction::Claim),
    ] {
        w.needs_request(
            1,
            NeedsRequest {
                player_id: 1,
                generation: 1,
                request_id,
                revision,
                action,
            },
        );
    }
    let after = w.needs_view(&w.players[&1]);
    assert_eq!(after.water, 10_000);
    assert!(after.claim_in > 0);
    let bag = &w.players[&1].character.inventory;
    assert_eq!(bag.revision, revision + 1);
    for (id, count) in [(RATION, 1), (DRINK, 1), (BANDAGE, 2)] {
        assert_eq!(
            bag.iter().find(|item| item.item_id == id).unwrap().quantity,
            count
        );
    }
}

#[test]
fn craft_build_power_and_cut_from_ground_stations() -> Result<()> {
    let temp = tempfile::tempdir_in(root()?)?;
    let dir = temp.path().join("rehearsal");
    rehearse(&dir)?;
    Ok(())
}

pub(super) fn rehearse(dir: &Path) -> Result<(VoxelWorld, Receiver)> {
    create(dir)?;
    let (mut w, mut rx) = reopen(dir)?;
    craft(&mut w, &mut rx);
    for (i, spec) in PLAN.into_iter().enumerate() {
        place(
            &mut w,
            i as u64 + 1,
            spec,
            if spec.2 == 40 { 3. } else { -3. },
        );
        advance(&mut w, &mut rx, 6);
    }
    connections(&w);
    // Sample the two aisles and dry eastern detour with the full plant present.
    for x in 25..=35 {
        for z in [35, 36, 43] {
            check_ground(&w.terrain, [x as f32 + 0.5, Y as f32, z as f32 + 0.5]);
        }
    }
    for z in 34..=43 {
        check_ground(&w.terrain, [35.5, Y as f32, z as f32 + 0.5]);
    }
    for id in [1, 2, 3, 4, 5, 6, 8, GENERATOR] {
        inspect(&mut w, id);
    }
    run_plant(&mut w, &mut rx);
    advance(&mut w, &mut rx, 6);
    let (yaw, pitch) = inspect(&mut w, FEED);
    w.equipment_command(
        1,
        EquipmentCommand::Remove {
            id: FEED,
            revision: w.terrain.equipment[&FEED].revision,
            yaw,
            pitch,
            inventory_revision: w.players[&1].character.inventory.revision,
        },
    );
    assert!(!w.terrain.equipment.contains_key(&FEED));
    assert_eq!(
        industry::power::budget(&w).unwrap().connection(GENERATOR),
        Some(Connection::Disconnected)
    );
    advance(&mut w, &mut rx, 6);
    place(&mut w, 16, PLAN[FEED as usize - 1], 3.);
    connections(&w);
    check_needs(&mut w);
    Ok((w, rx))
}
