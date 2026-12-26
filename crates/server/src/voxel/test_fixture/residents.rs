//! Stage an isolated column and use production exploration, admission and patrol steps.
use super::*;
use crate::voxel::{
    mpsc,
    survivors::{
        patrol::{Facts, Local},
        roster::{External, ResidentRecord, Roster, Snapshot},
        Candidate, FirstExploration, Identity,
    },
    VoxelWorld,
};
use exa_model::{
    community::{Faction, Good, Stock},
    relief::Relief,
};
use exa_protocol::community::{Action, Request};

pub(in crate::voxel) const SEED: u64 = 12345;

pub(in crate::voxel) type Peer = mpsc::Receiver<ServerMessage>;

pub(in crate::voxel) fn login(w: &mut VoxelWorld, id: u32) -> Peer {
    join(w, id, [id as u8; 16])
}

pub(in crate::voxel) fn join(w: &mut VoxelWorld, id: u32, uuid: [u8; 16]) -> Peer {
    let (tx, rx) = mpsc::channel(64);
    w.register_profile(id, uuid, format!("Visitor{id}"), tx)
        .unwrap();
    rx
}

pub(in crate::voxel) fn roster(w: &VoxelWorld) -> &Roster {
    w.frontier.roster.as_ref().unwrap()
}

pub(in crate::voxel) fn facts(w: &VoxelWorld, id: u32) -> Facts {
    roster(w).patrol(id).unwrap().facts()
}

pub(in crate::voxel) fn stack(good: Good, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: good.item_id().into(),
        quantity,
        instance: None,
    }
}

pub(in crate::voxel) fn supply(w: &mut VoxelWorld, id: u32, faction: Faction) {
    let slots = &mut w.players.get_mut(&id).unwrap().character.inventory.slots;
    slots[9] = Some(stack(Good::Plank, 30));
    slots[10] = Some(stack(Good::Berries, 4));
    slots[11] = Some(stack(faction.relief(), 2));
}

pub(in crate::voxel) fn request(w: &VoxelWorld, id: u32, action: Action) -> Request {
    let p = &w.players[&id];
    Request {
        player_id: id,
        generation: p.character.life.generation,
        request_id: w.community_receipt(id).map_or(1, |r| r.request_id + 1),
        yaw: p.character.yaw,
        pitch: p.character.pitch,
        action,
    }
}

pub(in crate::voxel) fn external() -> External<'static> {
    External {
        other_entities: 0,
        taken: &|_, _| false,
        occupied: &|_| false,
    }
}

// Synthetic v29 patrols for deterministic lines of sight and contested stock.
pub(in crate::voxel) fn record(faction: Faction, position: [f32; 3]) -> ResidentRecord {
    let start = position.map(|v| v.floor() as i32);
    let mut end = start;
    end[2] += 1;
    let ledger = Relief::new(Stock::new(faction), 0).unwrap().fields();
    ResidentRecord {
        patrol: Facts {
            identity: Identity::for_home(SEED, column_at(position), faction).unwrap(),
            start,
            end,
            position,
            yaw: 0.,
            outbound: true,
            wait_ticks: 0,
        },
        faction_id: faction as u8,
        revision: 1,
        created_at: 0,
        tick: 0,
        serial: 1,
        stock: ledger.stock.fields(),
        phase: ledger.phase,
    }
}

pub(in crate::voxel) fn restore(w: &mut VoxelWorld, residents: Vec<ResidentRecord>) {
    let snapshot = Snapshot {
        seed: SEED,
        as_of: 0,
        residents,
        scores: vec![],
    };
    w.frontier.roster = Some(
        Roster::restore(
            SEED,
            w.clock,
            &w.survival.lives,
            &snapshot,
            &w.terrain,
            external(),
        )
        .unwrap(),
    );
}

pub(in crate::voxel) fn plank_floor(xs: std::ops::Range<i32>, zs: &[i32], height: i32) -> Grid {
    let mut grid = Grid::unknown();
    for x in xs.step_by(CHUNK_EDGE as usize) {
        for &z in zs {
            for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
                assert!(grid.apply_chunk([x, y, z], &[AIR; 4096]));
            }
            for i in x..x + CHUNK_EDGE {
                for j in z..z + CHUNK_EDGE {
                    grid.set([i, height, j], PLANK);
                }
            }
        }
    }
    grid
}

pub(in crate::voxel) fn room(home: [i32; 2], kind: FurnitureKind) -> (Grid, ContainerSnapshot) {
    room_at(home, kind, 8)
}

pub(in crate::voxel) fn room_at(
    home: [i32; 2],
    kind: FurnitureKind,
    offset_z: i32,
) -> (Grid, ContainerSnapshot) {
    let [x, z] = home.map(|v| v * CHUNK_EDGE);
    let mut grid = plank_floor(x..x + CHUNK_EDGE, &[z], 31);
    for i in x..x + 16 {
        for j in z..z + 16 {
            grid.set([i, 36, j], BASALT);
        }
    }
    let position = [x + 8, 32, z + offset_z];
    grid.set(position, kind.block(FurnitureFacing::PosZ));
    (
        grid,
        ContainerSnapshot {
            position,
            revision: 0,
            items: vec![],
        },
    )
}

pub(in crate::voxel) fn plan<'a>(
    known: &'a Grid,
    staged: &'a Grid,
    anchor: &'a ContainerSnapshot,
) -> FirstExploration<'a> {
    FirstExploration {
        mode: GameMode::Survival,
        seed: SEED,
        column: column_at(anchor.position.map(|v| v as f32)),
        known,
        staged,
        generated: std::slice::from_ref(anchor),
        spawn: Some([80., 32., 80.]),
        zombie: None,
    }
}

pub(in crate::voxel) fn admit(
    roster: &mut Roster,
    plan: &FirstExploration<'_>,
    site: Candidate,
    clock: WorldClock,
) -> Facts {
    let key = site.identity();
    roster.create(plan, key, clock, external()).unwrap();
    let facts = roster.patrol(key.network_id).unwrap().facts();
    assert_eq!(facts.position, site.position());
    facts
}

pub(in crate::voxel) fn publish(
    w: &mut VoxelWorld,
    column: [i32; 2],
    kind: FurnitureKind,
) -> Facts {
    let (staged, anchor) = room(column, kind);
    let plan = FirstExploration {
        mode: w.mode,
        seed: w.world_seed,
        column,
        spawn: w.spawn_sites.first().copied(),
        ..plan(&w.terrain, &staged, &anchor)
    };
    let site = plan.candidates()[0];
    let facts = admit(w.frontier.roster.as_mut().unwrap(), &plan, site, w.clock);
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(anchor.position, anchor);
    facts
}

pub(in crate::voxel) fn walk(w: &mut VoxelWorld, facts: Facts, feet: [f32; 3]) {
    let current = walk_until(w, facts, feet, |p| !p.outbound);
    assert_eq!(current.position.map(|v| v.floor() as i32), facts.end);
}

pub(in crate::voxel) fn walk_until(
    w: &mut VoxelWorld,
    facts: Facts,
    feet: [f32; 3],
    done: impl Fn(Facts) -> bool,
) -> Facts {
    w.players.get_mut(&1).unwrap().character.body.position = feet;
    let id = facts.identity.network_id;
    for _ in 0..150 {
        w.advance_calendar().unwrap();
        let local = Local {
            grid: &w.terrain,
            players: &[(1, feet)],
            others: &[],
            vehicles: &[],
        };
        let roster = w.frontier.roster.as_mut().unwrap();
        roster.step(id, w.tick, &local).unwrap();
        let current = roster.patrol(id).unwrap().facts();
        if done(current) {
            return current;
        }
    }
    panic!("patrol did not reach requested phase");
}
