use super::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::VehiclePose;
use fleet::Change;

#[test]
fn invalid_section_chest_tool_or_clock_aborts_before_any_column_fact() {
    let mut clean = world();
    clean.ensure_column(WEST).unwrap();
    let chest = &clean.containers[&ANCHORS[1]];
    let tool = &chest.items[0];
    assert_eq!(tool.instance.unwrap().uuid[8], 0x80);
    for case in ["partial", "container", "tool", "clock", "seed"] {
        let mut w = world();
        w.ensure_new_roster().unwrap();
        match case {
            "partial" => assert!(w.terrain.apply_chunk([-320, 112, -64], &[AIR; 4096])),
            "container" => {
                w.containers.insert(chest.position, chest.clone());
            }
            "tool" => {
                let uuid = [9; 16];
                login(&mut w, uuid);
                w.ensure_column(CLINIC).unwrap();
                let owner = Character::new(uuid, 1).unwrap();
                let id = snapshot(&w).residents[0].patrol.identity.network_id;
                let roster = w.frontier.roster.as_mut().unwrap();
                let panel = roster.panel(w.clock, id, owner).unwrap();
                let claim = roster
                    .prepare(w.clock, owner, panel, Action::Accept(1))
                    .unwrap();
                roster.commit(w.clock, owner, claim).unwrap();
                w.unregister_player(1);
                assert!(w.take_survival_dirty());
                w.restored_instances
                    .check(&tool.item_id, 1, tool.instance)
                    .unwrap();
            }
            "clock" => w.clock.advance_tick(),
            "seed" => {
                w.frontier.roster =
                    Some(Roster::from_current_lives(SEED + 1, w.clock, &w.survival.lives).unwrap())
            }
            _ => unreachable!(),
        }
        let ledger = |w: &VoxelWorld| {
            w.frontier
                .roster
                .as_ref()
                .unwrap()
                .snapshot(WorldClock::default(), &w.survival.lives)
                .unwrap()
        };
        let before = ledger(&w);
        let map = w.terrain.clone();
        let boxes = w.containers.clone();
        let actors = entities(&w);
        let towns = serde_json::to_value(w.towns.snapshot().archive(SEED)).unwrap();
        let count = w.restored_instances.registered_count();
        let clock = w.clock;
        w.warm_region(WEST);
        let errors = [
            w.try_column(WEST).unwrap_err(),
            w.ensure_column(WEST).unwrap_err(),
        ];
        for error in errors {
            let reason = match case {
                "partial" => "partially explored",
                "container" => "conflicting structure container",
                "tool" => "structure tool",
                "clock" => "exploration clock",
                "seed" => "WrongSeed",
                _ => unreachable!(),
            };
            assert!(error.to_string().contains(reason), "{case}: {error}");
        }
        assert_eq!(w.clock, clock);
        assert_eq!(w.terrain, map);
        assert_eq!(w.containers, boxes);
        assert_eq!(entities(&w), actors);
        assert_eq!(w.restored_instances.registered_count(), count);
        assert_eq!(
            serde_json::to_value(w.towns.snapshot().archive(SEED)).unwrap(),
            towns
        );
        assert_eq!(ledger(&w), before);
        assert!(!w.take_survival_dirty());
    }
}

#[test]
fn offline_position_is_rechecked_at_login_without_reserving_the_room() {
    let mut w = world();
    let uuid = [5; 16];
    login(&mut w, uuid);
    w.unregister_player(1);
    // Imported dormant position in a column whose terrain is still unknown.
    w.saved_players.get_mut(&uuid).unwrap().pos = FEET[0].map(f64::from);
    w.ensure_column(CLINIC).unwrap();
    let before = snapshot(&w);
    assert_eq!(before.residents[0].patrol.position, FEET[0]);
    login(&mut w, uuid);
    assert_ne!(w.players[&1].character.body.position, FEET[0]);
    assert!(!w.frontier_occupied(w.players[&1].character.body.position));
    assert_eq!(snapshot(&w), before);
}

#[test]
fn live_player_sleeping_body_device_and_profile_veto_without_reroll() {
    for case in ["player", "sleeping", "device", "profile"] {
        let mut w = world();
        let p = FEET[0];
        let mut sleeper = None;
        match case {
            "player" => {
                let (tx, _rx) = mpsc::channel(16);
                w.register_at(1, tx, p).unwrap();
            }
            "sleeping" => sleeper = Some(w.spawn_test_npc(40, p)),
            "device" => {
                w.terrain.equipment.insert(
                    1,
                    crate::assembly::tests::device(1, EquipmentKind::Tank, [-309, 27, -154]),
                );
            }
            "profile" => login(
                &mut w,
                Identity::for_home(SEED, CLINIC, Faction::ValleyAid)
                    .unwrap()
                    .uuid,
            ),
            _ => unreachable!(),
        }
        w.take_survival_dirty();
        let before = w.frontier_snapshot().unwrap();
        w.ensure_column(CLINIC).unwrap();
        assert!(w.containers.contains_key(&ANCHORS[0]));
        assert_eq!(w.frontier_snapshot().unwrap(), before, "{case}");
        assert!(!w.take_survival_dirty());
        if let Some(h) = sleeper {
            w.npcs.despawn(h);
        }
        w.terrain.equipment.clear();
        w.unregister_player(1);
        assert!(w.try_column(CLINIC).unwrap());
        assert!(snapshot(&w).residents.is_empty());
    }
}

fn fill(w: &mut VoxelWorld, count: usize) {
    for i in w.npcs.len()..count as u32 {
        w.spawn_test_npc(i, w.spawn_sites[0]);
    }
}

#[test]
fn shared_limit_reserves_the_guard_first_and_never_refills_a_skipped_slot() {
    for free in 0..=2 {
        let mut w = world();
        w.ensure_column(CLINIC).unwrap();
        assert!(w.take_survival_dirty());
        fill(&mut w, MAX_ENTITIES - 1 - free);
        let before = w.npcs.visits();
        w.ensure_column(WEST).unwrap();
        assert_eq!(
            w.npcs.visits(),
            before,
            "distant sleepers must not be visited"
        );
        let residents = snapshot(&w).residents;
        println!(
            "free={free} npcs={} residents={} limit={MAX_ENTITIES}",
            w.npcs.len(),
            residents.len()
        );
        assert_eq!(residents.len(), if free == 2 { 2 } else { 1 });
        assert_eq!(w.npcs.len() as usize + residents.len(), MAX_ENTITIES);
        assert_eq!(w.take_survival_dirty(), free == 2);
        if free == 0 {
            assert!(w.npcs.nearby(GUARD, 0.).next().is_none());
        } else {
            assert_guard(&w, guard(WEST, GUARD));
        }
        assert!(w.containers.contains_key(&ANCHORS[1]));
        w.npcs.clear();
        w.ensure_column(WEST).unwrap();
        assert!(w.npcs.is_empty());
        assert_eq!(snapshot(&w).residents, residents);
    }
}

#[test]
fn resident_keys_and_body_veto_even_a_legacy_zombie_candidate() {
    let mut w = world();
    w.ensure_column(CLINIC).unwrap();
    let key = snapshot(&w).residents[0].patrol.identity;
    let open = guard(WEST, GUARD);
    assert!(w.can_populate(&open, &[]));
    for blocked in [
        ZombieCandidate {
            network_id: key.network_id,
            ..open
        },
        ZombieCandidate {
            uuid: key.uuid,
            ..open
        },
        ZombieCandidate {
            position: FEET[0],
            ..open
        },
    ] {
        assert!(!w.can_populate(&blocked, &[]));
    }
    let mut pending = w.containers[&ANCHORS[0]].clone();
    pending.items = vec![tool(open.uuid)];
    assert!(!w.can_populate(&open, &[pending]));
}

// Cars cannot ordinarily be parked in unknown space. Install the indexed
// vehicle on a separate flat support grid at the real room's coordinates.
// At y=29 only the occupied seat reaches the warehouse floor at y=31.
fn park(w: &mut VoxelWorld, [x, _, z]: [f32; 3], driver: bool) {
    let mut map = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(map.apply_chunk([-320, y, -64], &[AIR; 4096]));
    }
    let y = if driver { 29 } else { 31 };
    for a in -320..-304 {
        for b in -64..-48 {
            map.set([a, y - 1, b], GRAVEL);
        }
    }
    let pose = VehiclePose::new([x, y as f32, z], 0.).unwrap();
    let fleet = &mut w.frontier.fleet;
    let id = fleet.create(pose, &map, &[]).unwrap();
    if driver {
        assert!(!pose.bounds().overlaps(&actor_bounds([x, 31., z])));
        for slot in VehicleSlot::ALL {
            let vehicle = fleet.get(id).unwrap();
            let mut assembly = vehicle.assembly;
            assembly
                .install(vehicle.service_context(), slot, slot.part())
                .unwrap();
            fleet
                .replace(id, vehicle.revision, Change::Service(assembly), &map, &[])
                .unwrap();
        }
        let revision = fleet.get(id).unwrap().revision;
        fleet
            .replace(id, revision, Change::Board(10), &map, &[])
            .unwrap();
    }
    assert!(w.frontier_occupied([x, 31., z]));
}

#[test]
fn indexed_frame_and_driver_each_block_guard_and_resident() {
    for driver in [false, true] {
        let mut w = world();
        park(&mut w, GUARD, driver);
        assert!(!w.can_populate(&guard(WEST, GUARD), &[]));
        w.ensure_column(WEST).unwrap();
        assert_eq!(w.npcs.len(), 3);
        assert!(w.containers.contains_key(&ANCHORS[1]));

        let mut w = world();
        park(&mut w, FEET[1], driver);
        w.ensure_column(WEST).unwrap();
        assert_guard(&w, guard(WEST, GUARD));
        assert!(snapshot(&w).residents.is_empty());
        assert!(!w.take_survival_dirty());
    }
}

fn tool(uuid: [u8; 16]) -> InventoryEntry {
    InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid,
            durability: 22,
        }),
    }
}

// The real clinic and warehouses occupy different columns. Exercise both
// faction slots in one batch with synthetic geometry and imported loot keys.
#[test]
fn same_column_faction_order_pending_loot_conflicts_and_last_slot() {
    let column = [-1, -2];
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(staged.apply_chunk([-16, y, -32], &[AIR; 4096]));
    }
    for x in -16..0 {
        for z in -32..-16 {
            staged.set([x, 31, z], PLANK);
            staged.set([x, 36, z], BASALT);
        }
    }
    let anchors = [
        ([-5, 32, -21], FurnitureKind::Toolbox),
        ([-12, 32, -28], FurnitureKind::MedicalCabinet),
    ]
    .map(|(position, kind)| {
        staged.set(position, kind.block(FurnitureFacing::PosZ));
        ContainerSnapshot {
            position,
            revision: 0,
            items: vec![],
        }
    });
    let keys = Faction::ALL.map(|f| Identity::for_home(SEED, column, f).unwrap());
    for (case, expected) in [
        ("both", keys.to_vec()),
        ("last", vec![keys[0]]),
        ("first_taken", vec![keys[1]]),
        ("second_taken", vec![keys[0]]),
    ] {
        let mut w = VoxelWorld::fixture(SEED);
        w.mode = GameMode::Survival;
        let mut generated = anchors.clone();
        match case {
            "last" => fill(&mut w, MAX_ENTITIES - 1),
            "first_taken" => generated[0].items.push(tool(keys[0].uuid)),
            "second_taken" => generated[1].items.push(tool(keys[1].uuid)),
            "both" => {}
            _ => unreachable!(),
        }
        let plan = FirstExploration {
            mode: w.mode,
            seed: SEED,
            column,
            known: &w.terrain,
            staged: &staged,
            generated: &generated,
            spawn: w.spawn_sites.first().copied(),
            zombie: None,
        };
        let sites = plan.candidates();
        assert_eq!(sites.len(), 2);
        assert!(sites
            .iter()
            .all(|s| survivors::patrol::Patrol::new(s, &staged).is_some()));
        w.publish_residents(column, &staged, &generated, None)
            .unwrap();
        let actual: Vec<_> = snapshot(&w)
            .residents
            .iter()
            .map(|r| r.patrol.identity)
            .collect();
        assert_eq!(actual, expected, "{case}");
        assert!(w.take_survival_dirty());
    }
}
