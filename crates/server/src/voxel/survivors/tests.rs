use super::*;
use exa_protocol::{
    Equipment, EquipmentKind, FurnitureFacing, CHEST, GRAVEL, ICE, ROAD_STEP, STONE, WATER,
};
use exa_simulation::vehicle::VehiclePose;

const C: [i32; 2] = [-1, -2];
const Y: i32 = 32;
const SEED: u64 = 12345;
const SPAWN: Position = [28.5, 30., 32.5];

fn room() -> (Grid, [ContainerSnapshot; 2]) {
    let mut grid = Grid::unknown();
    for y in (0..WORLD_HEIGHT).step_by(16) {
        assert!(grid.apply_chunk([-16, y, -32], &[AIR; 4096]));
    }
    for x in -16..0 {
        for z in -32..-16 {
            grid.set([x, Y - 1, z], PLANK);
            grid.set([x, Y + 4, z], BASALT);
        }
    }
    let anchors = [
        ([-13, Y, -29], FurnitureKind::MedicalCabinet),
        ([-4, Y, -20], FurnitureKind::Toolbox),
    ]
    .map(|(position, kind)| {
        grid.set(position, kind.block(FurnitureFacing::PosZ));
        ContainerSnapshot {
            position,
            revision: 0,
            items: vec![],
        }
    });
    (grid, anchors)
}

fn input<'a>(
    known: &'a Grid,
    staged: &'a Grid,
    generated: &'a [ContainerSnapshot],
) -> FirstExploration<'a> {
    FirstExploration {
        mode: GameMode::Survival,
        seed: SEED,
        column: C,
        known,
        staged,
        generated,
        spawn: Some(SPAWN),
        zombie: None,
    }
}

#[test]
fn stable_identity_validates_world_bounds_and_imported_keys() {
    for i in -2048..2048 {
        for home in [[i, -2048], [2047, i], [-2048, i], [i, 2047]] {
            for (faction, prefix) in [(Faction::ValleyAid, 0x82), (Faction::RoadCrew, 0x83)] {
                let id = Identity::for_home(SEED, home, faction).unwrap();
                let n = id.network_id;
                assert_eq!(n >> 24, prefix);
                assert_eq!(
                    [((n >> 12) & 4095) as i32 - 2048, (n & 4095) as i32 - 2048],
                    home
                );
                assert_eq!((id.uuid[6] >> 4, id.uuid[8]), (8, 0x82));
                assert_eq!(&id.uuid[12..], &n.to_be_bytes());
                assert!(id.available(SEED, |_, _| false));
            }
        }
    }
    for bad in [[-2049, 0], [0, 2048], [i32::MIN, i32::MAX]] {
        assert!(Identity::for_home(SEED, bad, Faction::RoadCrew).is_none());
    }
    let id = Identity::for_home(SEED, C, Faction::ValleyAid).unwrap();
    for bit in 0..64 {
        assert!(!id.available(SEED ^ (1 << bit), |_, _| false));
    }
    for forged in [
        Identity {
            network_id: 0x8100_0000,
            ..id
        },
        Identity {
            uuid: [1; 16],
            ..id
        },
        Identity {
            home: [-1, 2],
            ..id
        },
        Identity {
            faction: Faction::RoadCrew,
            ..id
        },
    ] {
        assert!(!forged.available(SEED, |_, _| false));
    }
    assert!(!id.available(SEED, |n, _| n == id.network_id));
    assert!(!id.available(SEED, |_, u| u == id.uuid));
}

#[test]
fn requires_new_complete_survival_column_and_confirmed_anchors() {
    let known = Grid::unknown();
    let (grid, anchors) = room();
    let plan = input(&known, &grid, &anchors);
    assert_eq!(plan.candidates().len(), 2);
    for bad in [
        FirstExploration {
            mode: GameMode::Sandbox,
            ..plan
        },
        FirstExploration {
            spawn: None,
            ..plan
        },
        FirstExploration {
            spawn: Some([f32::NAN, 0., 0.]),
            ..plan
        },
        FirstExploration {
            spawn: Some([-8., 100., -24.]),
            ..plan
        },
        FirstExploration {
            known: &grid,
            ..plan
        },
        FirstExploration {
            generated: &[],
            ..plan
        },
        FirstExploration {
            column: [i32::MAX, i32::MIN],
            ..plan
        },
        FirstExploration {
            zombie: Some(SPAWN),
            ..plan
        },
    ] {
        assert!(bad.candidates().is_empty());
    }
    let mut partial = grid.clone();
    partial.blocks.remove(&[-16, 112, -32]);
    assert!(input(&partial, &grid, &anchors).candidates().is_empty());
    assert!(input(&known, &partial, &anchors).candidates().is_empty());
    for p in [
        anchors[1].position,
        [0, Y, -24],
        [-13, i32::MIN, -29],
        [i32::MAX, Y, i32::MIN],
        [-12, Y, -29],
    ] {
        let mut bad = anchors.clone();
        bad[0].position = p;
        assert!(input(&known, &grid, &bad).candidates().is_empty());
    }
    let mut edited = anchors.clone();
    edited[0].revision = 1;
    assert!(input(&known, &grid, &edited).candidates().is_empty());
    let oversized = vec![anchors[0].clone(); MAX_ANCHORS + 1];
    assert!(input(&known, &grid, &oversized).candidates().is_empty());
    let mut ordinary = grid.clone();
    for a in &anchors {
        ordinary.set(a.position, CHEST);
    }
    assert!(input(&known, &ordinary, &anchors).candidates().is_empty());
}

#[test]
fn rejects_floods_bad_floors_blockages_doors_and_narrow_passages() {
    let known = Grid::unknown();
    let (grid, anchors) = room();
    let plan = input(&known, &grid, &anchors);
    let candidate = plan.candidates()[0];
    let [x, y, z] = candidate.room[0];
    for (h, block) in [
        (-1, WATER),
        (-1, AIR),
        (-1, GRAVEL),
        (-1, ICE),
        (-1, ROAD_STEP),
        (0, WATER),
        (0, FurnitureKind::Chair.block(FurnitureFacing::PosX)),
        (1, STONE),
        (2, STONE),
        (3, STONE),
        (4, AIR),
    ] {
        let mut blocked = grid.clone();
        blocked.set([x, y + h, z], block);
        assert!(!input(&known, &blocked, &anchors)
            .candidates()
            .iter()
            .any(|p| p.position() == candidate.position()));
    }
    let mut threshold = grid.clone();
    threshold.set([x + 1, y - 1, z], STONE);
    assert!(!interior(&threshold, [x, y, z]));
    threshold.set([x + 1, y, z], CHEST);
    assert!(!interior(&threshold, [x, y, z]));
    let mut narrow = grid;
    for x in -16..0 {
        for z in -32..-16 {
            if x % 2 == 0 && narrow.get([x, Y, z]) == AIR {
                narrow.set([x, Y, z], STONE);
            }
        }
    }
    assert!(input(&known, &narrow, &anchors).candidates().is_empty());
}

#[test]
fn plans_are_order_independent_and_leave_room_for_the_guard_and_other_faction() {
    let known = Grid::unknown();
    let (grid, anchors) = room();
    let plan = input(&known, &grid, &anchors);
    let both = plan.candidates();
    let mut reversed = anchors.clone();
    reversed.reverse();
    assert_eq!(both, input(&known, &grid, &reversed).candidates());
    assert_eq!(both.len(), 2);
    assert!(!both[0].clearance().overlaps(&both[1].clearance()));
    for (c, faction) in both.iter().zip(Faction::ALL) {
        assert_eq!(c.identity().faction, faction);
        assert_eq!(column_at(c.position()), C);
        let guard = c.position();
        let with_guard = FirstExploration {
            zombie: Some(guard),
            ..plan
        }
        .candidates();
        assert_eq!(with_guard.len(), 2);
        assert!(with_guard
            .iter()
            .all(|p| !p.clearance().overlaps(&actor_bounds(guard))));
    }
}

#[test]
fn same_faction_anchors_compete_for_one_slot_and_respect_spawn_boundary() {
    let known = Grid::unknown();
    let (mut grid, mut anchors) = room();
    grid.set(
        anchors[1].position,
        FurnitureKind::MedicalCabinet.block(FurnitureFacing::NegX),
    );
    let pick = |generated: &[ContainerSnapshot], spawn| {
        FirstExploration {
            spawn: Some(spawn),
            ..input(&known, &grid, generated)
        }
        .candidates()
    };
    let first = pick(&anchors, SPAWN);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].anchor(), anchors[0].position);
    anchors.reverse();
    assert_eq!(pick(&anchors, SPAWN), first);
    let [x, _, z] = first[0].position();
    assert_eq!(pick(&anchors, [x + 18., 0., z]), first);
    assert_ne!(pick(&anchors, [x + 17.5, 0., z]), first);
}

#[test]
fn late_conflicts_veto_without_relocation() {
    let mut known = Grid::unknown();
    let (grid, anchors) = room();
    let c = input(&known, &grid, &anchors).candidates()[0];
    assert!(c.can_commit(SEED, &known, |_, _| false, |_| false));
    assert!(!c.can_commit(SEED, &grid, |_, _| false, |_| false));
    assert!(!c.can_commit(SEED, &known, |_, u| u == c.identity().uuid, |_| false));
    assert!(!c.can_commit(SEED, &known, |n, _| n == c.identity().network_id, |_| false));
    let car = VehiclePose::new(feet(c.room[1]), 0.5).unwrap();
    for obstacle in [
        car.bounds(),
        actor_bounds(c.position()),
        actor_bounds(feet(c.room[5])),
    ] {
        assert!(!c.can_commit(SEED, &known, |_, _| false, |area| area.overlaps(&obstacle)));
    }
    known.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind: EquipmentKind::Pump,
            origin: c.room[0],
            axis: 0,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            contents: vec![],
            internal_energy_j: 0.,
            enabled: false,
            unit_enabled: false,
            utility: None,
            opening: 1.,
            pump_reversed: false,
            thermal: None,
            reading: None,
        },
    );
    assert!(!c.can_commit(SEED, &known, |_, _| false, |_| false));
    assert_eq!(input(&known, &grid, &anchors).candidates()[0], c);
}
