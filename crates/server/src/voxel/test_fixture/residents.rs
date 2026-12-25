//! Stage an isolated column and use production exploration, admission and patrol steps.
use super::*;
use crate::voxel::{
    survivors::{
        patrol::{Facts, Local},
        roster::External,
        FirstExploration,
    },
    VoxelWorld,
};

pub(in crate::voxel) fn room(home: [i32; 2], kind: FurnitureKind) -> (Grid, ContainerSnapshot) {
    room_at(home, kind, 8)
}

pub(in crate::voxel) fn room_at(
    home: [i32; 2],
    kind: FurnitureKind,
    offset_z: i32,
) -> (Grid, ContainerSnapshot) {
    let [x, z] = home.map(|v| v * CHUNK_EDGE);
    let mut grid = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(grid.apply_chunk([x, y, z], &[AIR; 4096]));
    }
    for i in x..x + 16 {
        for j in z..z + 16 {
            grid.set([i, 31, j], PLANK);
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
        seed: 12345,
        column: column_at(anchor.position.map(|v| v as f32)),
        known,
        staged,
        generated: std::slice::from_ref(anchor),
        spawn: Some([80., 32., 80.]),
        zombie: None,
    }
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
        known: &w.terrain,
        staged: &staged,
        generated: std::slice::from_ref(&anchor),
        spawn: w.spawn_sites.first().copied(),
        zombie: None,
    };
    let key = plan.candidates()[0].identity();
    let roster = w.frontier.roster.as_mut().unwrap();
    roster
        .create(
            &plan,
            key,
            w.clock,
            External {
                other_entities: 0,
                taken: &|_, _| false,
                occupied: &|_| false,
            },
        )
        .unwrap();
    let facts = roster.patrol(key.network_id).unwrap().facts();
    w.terrain.blocks.extend(staged.blocks);
    w.containers.insert(anchor.position, anchor);
    facts
}

pub(in crate::voxel) fn walk(w: &mut VoxelWorld, facts: Facts, feet: [f32; 3]) {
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
        if !current.outbound {
            assert_eq!(current.position.map(|v| v.floor() as i32), facts.end);
            return;
        }
    }
    panic!("patrol never reached the second ray");
}
