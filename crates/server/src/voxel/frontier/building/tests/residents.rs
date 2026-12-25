use super::*;
use survivors::{
    actor_bounds,
    patrol::{Facts, Local},
    roster::{External, Roster},
    FirstExploration,
};

const ANCHOR: [i32; 3] = [-24, 32, -152];

fn external() -> External<'static> {
    // Isolated room, far from the sole player and any other reservations.
    External {
        other_entities: 0,
        taken: &|_, _| false,
        occupied: &|_| false,
    }
}

fn room() -> (VoxelWorld, Facts) {
    let mut w = world(GameMode::Survival);
    let mut staged = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(staged.apply_chunk([-32, y, -160], &[AIR; 4096]));
    }
    for x in -32..-16 {
        for z in -160..-144 {
            staged.set([x, 31, z], PLANK);
            staged.set([x, 36, z], BASALT);
        }
    }
    staged.set(ANCHOR, FurnitureKind::Toolbox.block(FurnitureFacing::PosZ));
    let anchor = ContainerSnapshot {
        position: ANCHOR,
        revision: 0,
        items: vec![],
    };
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column: [-2, -10],
        known: &w.terrain,
        staged: &staged,
        generated: std::slice::from_ref(&anchor),
        spawn: w.spawn_sites.first().copied(),
        zombie: None,
    };
    let key = plan.candidates()[0].identity();
    let roster = w.frontier.roster.as_mut().unwrap();
    roster.create(&plan, key, w.clock, external()).unwrap();
    let facts = roster.patrol(key.network_id).unwrap().facts();
    w.terrain.blocks.extend(staged.blocks);
    w.terrain.set([facts.end[0], 31, facts.end[2]], PINE_WOOD);
    w.containers.insert(ANCHOR, anchor);
    w.towns = terrain::towns::Towns::new(w.world_seed, w.terrain.columns()).unwrap();
    (w, facts)
}

fn beside(w: &mut VoxelWorld, f: Facts, cell: [i32; 3]) -> u8 {
    let side = if f.start[0] == f.end[0] { 0 } else { 2 };
    let mut p = [cell[0] as f32 + 0.5, 32., cell[2] as f32 + 0.5];
    p[side] += if cell[side] < ANCHOR[side] { -2. } else { 2. };
    w.players.get_mut(&1).unwrap().character.body.position = p;
    side as u8
}

fn walk_until(w: &mut VoxelWorld, f: Facts, done: impl Fn(Facts) -> bool) {
    w.players.get_mut(&1).unwrap().character.body.position = w.spawn_sites[0];
    let id = f.identity.network_id;
    for _ in 0..150 {
        w.advance_calendar().unwrap();
        let local = Local {
            grid: &w.terrain,
            players: &[(1, w.players[&1].character.body.position)],
            others: &[],
            vehicles: &[],
        };
        let roster = w.frontier.roster.as_mut().unwrap();
        roster.step(id, w.tick, &local).unwrap();
        if done(roster.patrol(id).unwrap().facts()) {
            return;
        }
    }
    panic!("patrol did not reach requested phase");
}

#[test]
fn moving_resident_needs_both_floors_and_air_cells_then_releases_start() {
    let (mut w, f) = room();
    walk_until(&mut w, f, |p| standing_cells(p.position).count() == 2);
    let item = w.registry.block_item_id(CHEST).unwrap();
    hold(&mut w, item, 1);
    for cell @ [x, y, z] in [f.start, f.end] {
        beside(&mut w, f, cell);
        for place in [false, true] {
            let c = edit(&w, [x, y - 1, z], [0, 1, 0], place);
            rejected(&mut w, "居民", |w| w.edit_block(1, c));
        }
        // Click the underside of a temporary overhead support.
        let ceiling = [x, y + 2, z];
        w.terrain.set(ceiling, STONE);
        let c = edit(&w, ceiling, [0, -1, 0], true);
        rejected(&mut w, "居民", |w| w.edit_block(1, c));
    }
    walk_until(&mut w, f, |p| !p.outbound);
    let [x, y, z] = f.start;
    beside(&mut w, f, f.start);
    w.edit_block(1, edit(&w, [x, y - 1, z], [0, 1, 0], false));
    assert_eq!(w.terrain.get([x, y - 1, z]), AIR);
    assert_eq!(w.players[&1].character.recovery.fatigue(), 3);
    reopen(w);
}

#[test]
fn exact_max_face_requires_no_device_even_when_thin_pipe_misses_body() {
    let (mut w, f) = room();
    let axis = if f.start[0] == f.end[0] { 2 } else { 0 };
    let far = if f.start[axis] > f.end[axis] {
        f.start
    } else {
        f.end
    };
    // Reload a structurally valid point on the segment whose actor max
    // is exactly an integer. The inclusive floor in standing still sees it.
    let mut snapshot = w.frontier_snapshot().unwrap().roster;
    let p = &mut snapshot.residents[0].patrol;
    p.wait_ticks = 0;
    p.position[axis] = far[axis] as f32 - exa_simulation::RADIUS;
    let body = actor_bounds(p.position);
    assert_eq!(body.max[axis], far[axis] as f32);
    assert_eq!(standing_cells(p.position).count(), 2);
    let lives = w.captured_survival().unwrap().lives;
    w.frontier.roster = Some(
        Roster::restore(
            w.world_seed,
            w.clock,
            &lives,
            &snapshot,
            &w.terrain,
            external(),
        )
        .unwrap(),
    );
    let side = beside(&mut w, f, far);
    let [x, y, z] = far;
    hold(&mut w, PIPE_ITEM, 1);
    let pipe = device(&w, [x, y - 1, z], EquipmentKind::Pipe, side);
    rejected(&mut w, "居民", |w| w.equipment_command(1, pipe.clone()));
    walk_until(&mut w, f, |p| {
        !standing_cells(p.position).any(|cell| cell == far)
    });
    beside(&mut w, f, far);
    w.equipment_command(1, pipe);
    let placed = &w.terrain.equipment[&1];
    assert_eq!(placed.origin, far);
    assert!(exa_simulation::equipment::collision_boxes(placed)
        .iter()
        .all(|b| !b.overlaps(&body)));
    reopen(w);
}
