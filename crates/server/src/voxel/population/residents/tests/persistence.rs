use super::*;

fn directory() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c4p1-validation/worlds");
    fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[test]
fn v29_two_reopens_keep_actual_stock_claim_generation_clock_loot_and_guard_absence() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    let mut w = VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap();
    let uuid = [7; 16];
    login(&mut w, uuid);
    for _ in 0..11 {
        w.advance_calendar().unwrap();
    }
    for c in HOMES {
        w.ensure_column(c).unwrap();
    }
    assert_town(&w, 11);
    let initial = snapshot(&w);
    let owner = Character::new(uuid, 1).unwrap();
    // Drive the existing domain API only. Keep an altered stock and
    // reputation at the clinic and a live claim at the west warehouse.
    let roster = w.frontier.roster.as_mut().unwrap();
    for (i, action) in [
        (0, Action::Accept(1)),
        (0, Action::Deliver(1)),
        (1, Action::Accept(1)),
    ] {
        let id = initial.residents[i].patrol.identity.network_id;
        let panel = roster.panel(w.clock, id, owner).unwrap();
        let change = roster.prepare(w.clock, owner, panel, action).unwrap();
        roster.commit(w.clock, owner, change).unwrap();
    }
    w.unregister_player(1);
    w.advance_calendar().unwrap();
    // Controlled post-exploration mutations isolate persistence from combat and UI.
    let h = w
        .npcs
        .nearby(GUARD, 0.)
        .find(|(_, n)| n.actor.id == slot(WEST))
        .unwrap()
        .0;
    w.npcs.despawn(h);
    let chest = w.containers.get_mut(&ANCHORS[1]).unwrap();
    let tool = chest.items.pop().unwrap();
    assert!(tool.instance.is_some() && chest.items.is_empty());
    chest.revision += 1;
    w.ground.items_for_test_mut()[0].item_id = tool.item_id;
    w.ground.items_for_test_mut()[0].instance = tool.instance;
    let facts = w.frontier_snapshot().unwrap();
    assert_ne!(facts.roster.residents[0].stock, initial.residents[0].stock);
    assert_eq!(facts.roster.scores.len(), 1);
    let score = facts.roster.scores[0];
    assert_eq!((score.uuid, score.generation), (uuid, 1));
    assert!(score.valley_aid > 0);
    assert!(matches!(facts.roster.residents[1].phase,
        Phase::Active(r) if r.claim.is_some_and(|claim| claim.owner == owner)));
    let actors = entities(&w);
    let mut previous = None;
    for _ in 0..2 {
        w.save(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"DNG3D001"));
        let save: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        assert_eq!(save.version, 29);
        let reference = save.frontier.unwrap();
        assert_eq!(
            (reference.counts.residents, reference.counts.scores),
            (3, 1)
        );
        assert_eq!(Some(&reference.generation), save.chunk_archive.as_ref());
        assert_ne!(previous.as_ref(), Some(&reference.generation));
        previous = Some(reference.generation);
        let mut loaded = VoxelWorld::open_or_create(&path, GameMode::Sandbox).unwrap();
        assert_eq!(loaded.mode, GameMode::Survival);
        assert_eq!(loaded.frontier_snapshot().unwrap(), facts);
        for c in HOMES.into_iter().rev() {
            assert!(loaded.try_column(c).unwrap());
            loaded.ensure_column(c).unwrap();
        }
        assert_eq!(loaded.clock, w.clock);
        assert_eq!(loaded.tick, w.tick);
        assert_eq!(loaded.frontier_snapshot().unwrap(), facts);
        assert_eq!(loaded.saved_players, w.saved_players);
        assert_eq!(loaded.survival.lives, w.survival.lives);
        assert_eq!(loaded.containers, w.containers);
        assert_eq!(
            loaded.ground.items_for_test().clone(),
            w.ground.items_for_test().clone()
        );
        assert_eq!(loaded.terrain, w.terrain);
        assert_eq!(entities(&loaded), actors);
        assert!(!loaded.take_survival_dirty());
        println!("v29 generation={previous:?} active={} scores={:?} clinic_stock={:?} claim={:?} west_items={} npcs={}",
            facts.roster.as_of, facts.roster.scores, facts.roster.residents[0].stock,
            facts.roster.residents[1].phase, loaded.containers[&ANCHORS[1]].items.len(), loaded.npcs.len());
        w = loaded;
    }
}

#[test]
fn v28_occupied_town_is_not_repopulated_but_new_columns_are_eligible() {
    let dir = directory();
    let path = dir.path().join("world.bin");
    // Produce pre-resident exploration and the exact 15-field legacy manifest.
    let mut old = VoxelWorld::new(SEED).unwrap();
    old.ensure_column(WEST).unwrap();
    old.mode = GameMode::Survival;
    login(&mut old, [9; 16]);
    old.unregister_player(1);
    old.save(&path).unwrap();
    regions::legacy_manifest(&path, 28);
    let original = fs::read(&path).unwrap();
    let mut w = VoxelWorld::load(&path).unwrap();
    assert_eq!(fs::read(path.with_extension("v28.bak")).unwrap(), original);
    assert_eq!(snapshot(&w), snapshot(&old));
    assert!(snapshot(&w).residents.is_empty());
    w.ensure_column(WEST).unwrap();
    assert_eq!(entities(&w), entities(&old));
    assert_eq!(w.containers, old.containers);
    assert!(!w.take_survival_dirty());
    w.ensure_column(CLINIC).unwrap();
    let facts = snapshot(&w);
    assert_eq!(facts.residents.len(), 1);
    assert_eq!(facts.residents[0].patrol.position, FEET[0]);
    assert_eq!(facts.scores, snapshot(&old).scores);
    w.save(&path).unwrap();
    let mut reopened = VoxelWorld::load(&path).unwrap();
    reopened.ensure_column(WEST).unwrap();
    assert_eq!(snapshot(&reopened), facts);
    println!("v28 existing={WEST:?} new={CLINIC:?} restored={facts:?}");
    assert_eq!(fs::read(path.with_extension("v28.bak")).unwrap(), original);
}

#[test]
fn arbitrary_restored_keys_exclude_only_the_target_resident() {
    let key = Identity::for_home(SEED, WEST, Faction::RoadCrew).unwrap();
    for case in ["npc_id", "npc_uuid", "offline", "tool"] {
        let dir = directory();
        let path = dir.path().join("world.bin");
        let mut w = world();
        match case {
            "npc_id" | "npc_uuid" => {
                let (id, uuid) = if case == "npc_id" {
                    (key.network_id, [8; 16])
                } else {
                    (u32::MAX, key.uuid)
                };
                w.npcs.spawn((Npc::zombie(id, uuid, w.spawn_sites[0]),));
            }
            "offline" => {
                login(&mut w, key.uuid);
                w.unregister_player(1);
            }
            "tool" => {
                w.ground.items_for_test_mut()[0].item_id = CROWBAR.into();
                w.ground.items_for_test_mut()[0].instance = Some(ItemInstance {
                    uuid: key.uuid,
                    durability: 22,
                });
            }
            _ => unreachable!(),
        }
        let expected = snapshot(&w);
        let before = entities(&w);
        w.save(&path).unwrap();
        let mut loaded = VoxelWorld::load(&path).unwrap();
        loaded.ensure_column(WEST).unwrap();
        assert_eq!(snapshot(&loaded), expected, "{case}");
        assert!(!loaded.take_survival_dirty());
        assert_guard(&loaded, guard(WEST, GUARD));
        let mut remaining = entities(&loaded);
        remaining.retain(|n| n.network_id != slot(WEST));
        assert_eq!(remaining, before);
        assert_eq!(
            loaded.ground.items_for_test().clone(),
            w.ground.items_for_test().clone()
        );
        assert_eq!(loaded.saved_players, w.saved_players);
        loaded.save(&path).unwrap();
        let mut reopened = VoxelWorld::load(&path).unwrap();
        assert!(reopened.try_column(WEST).unwrap());
        assert_eq!(snapshot(&reopened), expected);
        assert_eq!(reopened.containers, loaded.containers);
        assert_eq!(entities(&reopened), entities(&loaded));
    }
}
