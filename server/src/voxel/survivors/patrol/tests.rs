use super::*;
use exa_model::community::Faction;
use exa_protocol::{Equipment, EquipmentKind, AIR, BASALT, PLANK, STONE, WATER, WORLD_LIMIT};
use exa_simulation::vehicle::VehiclePose;

const SEED: u64 = 12345;
const START: Cell = [-9, 16, -9];
const END: Cell = [-8, 16, -9];

fn room(start: Cell, end: Cell) -> (Grid, Facts) {
    let mut grid = Grid::unknown();
    let home = column_at(feet(start));
    let [x, z] = home.map(|v| v * 16);
    for y in [0, 16] {
        assert!(grid.apply_chunk([x, y, z], &[AIR; 4096]));
    }
    for i in x..x + 16 {
        for k in z..z + 16 {
            grid.set([i, 15, k], PLANK);
            grid.set([i, 20, k], BASALT);
        }
    }
    (
        grid,
        Facts {
            identity: Identity::for_home(SEED, home, Faction::ValleyAid).unwrap(),
            start,
            end,
            position: feet(start),
            yaw: 0.,
            outbound: true,
            wait_ticks: 0,
        },
    )
}

fn local(grid: &Grid) -> Local<'_> {
    Local {
        grid,
        players: &[],
        others: &[],
        vehicles: &[],
    }
}

fn device(grid: &mut Grid, origin: Cell) {
    grid.equipment.insert(
        1,
        Equipment {
            id: 1,
            revision: 0,
            kind: EquipmentKind::Cable,
            origin,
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
}

#[test]
fn replay_from_walk_greeting_and_dwell_in_both_directions() {
    let (grid, f) = room(START, END);
    let mut original = Patrol::restore(SEED, f, &grid).unwrap();
    let mut replay = original;
    let mut counts = [0; 4];
    for tick in 0..450 {
        let mut scene = local(&grid);
        if (8..25).contains(&tick) || (50..60).contains(&tick) {
            scene.players = &[(1, [-8.5, 16., -10.5])];
        }
        replay = Patrol::restore(SEED, replay.facts(), &grid).unwrap();
        let behavior = original.step(tick, &scene);
        assert_eq!(behavior, replay.step(tick, &scene));
        assert_eq!(original, replay);
        let index = match behavior {
            Behavior::Walking => 0,
            Behavior::Returning => 1,
            Behavior::Resting => 2,
            Behavior::Greeting(1) => 3,
            other => panic!("{other:?}"),
        };
        counts[index] += 1;
    }
    assert!(counts[0] >= 50 && counts[1] >= 50 && counts[2] >= 60);
    assert_eq!(counts[3], 27);
    println!("continuous/rebuilt 450 ticks walking returning resting greeting {counts:?}");
}

#[test]
fn nearest_visible_player_ties_facing_and_live_target_check() {
    let (grid, f) = room(START, END);
    let mut p = Patrol::restore(SEED, f, &grid).unwrap();
    let north = (8, [-8.5, 16., -10.5]);
    let south = (4, [-8.5, 16., -6.5]);
    for players in [[north, south], [south, north]] {
        let scene = Local {
            players: &players,
            ..local(&grid)
        };
        assert_eq!(p.step(0, &scene), Behavior::Greeting(4));
        assert_eq!(p.facts().yaw, std::f32::consts::PI);
        assert!(p.can_interact(8, f.identity, &scene));
        assert!(!p.can_interact(7, f.identity, &scene));
        let mut wrong = f.identity;
        wrong.uuid[0] ^= 1;
        assert!(!p.can_interact(4, wrong, &scene));
    }
    let scene = Local {
        players: &[north, south],
        others: &[[-8.5, 16., -7.5]],
        ..local(&grid)
    };
    assert_eq!(p.step(1, &scene), Behavior::Greeting(8));
    assert_eq!(p.facts().yaw, 0.);
    assert!(!p.can_interact(4, f.identity, &scene));
    let scene = Local {
        players: &[north, (9, [-8.5, 16., -9.5])],
        others: &[],
        ..scene
    };
    assert_eq!(p.step(2, &scene), Behavior::Greeting(9));
    assert!(!p.can_interact(8, f.identity, &scene));
    assert_eq!(p.facts().position, f.position);
    assert_eq!(p.step(3, &local(&grid)), Behavior::Walking);
}

#[test]
fn feet_reach_eye_height_occlusion_and_leaving() {
    let (mut grid, f) = room(START, END);
    let mut p = Patrol::restore(SEED, f, &grid).unwrap();
    let check = |grid: &Grid, to, vehicles: &[CollisionBox]| {
        p.can_interact(
            1,
            f.identity,
            &Local {
                players: &[(1, to)],
                vehicles,
                ..local(grid)
            },
        )
    };
    let to = [-8.5, 16., -11.5];
    assert!(check(&grid, to, &[]));
    assert!(check(&grid, [-8.5, 16.002, -11.5], &[]));
    assert!(!check(&grid, [-8.5, 16., -11.51], &[]));
    assert!(!check(&grid, [-8.5, 17., -11.5], &[]));
    let car = VehiclePose::new([-8.5, 16., -10.], 0.).unwrap();
    assert!(check(&grid, to, &[car.bounds()])); // roof below the eye
    assert!(!check(&grid, to, &car.occupancy(true).collect::<Vec<_>>()));
    grid.set([-9, 16, -11], STONE);
    assert!(check(&grid, to, &[]));
    device(&mut grid, [-9, 17, -11]);
    assert!(!check(&grid, to, &[]));
    grid.equipment.clear();
    grid.set([-9, 17, -11], STONE);
    assert!(!check(&grid, to, &[]));
    let scene = Local {
        players: &[(1, to)],
        ..local(&grid)
    };
    assert_eq!(p.step(1, &scene), Behavior::Walking);
    grid.set([-9, 17, -11], AIR);
    let scene = Local {
        players: &[(1, [-8.5, 16., -10.5])],
        ..local(&grid)
    };
    assert!(!p.can_interact(1, f.identity, &scene)); // feet inside a solid block
    grid.set([-9, 16, -11], AIR);
    let scene = Local {
        players: &[(1, [-8.5, 16., -10.5])],
        ..local(&grid)
    };
    assert_eq!(p.step(2, &scene), Behavior::Greeting(1));
    assert_eq!(p.step(3, &local(&grid)), Behavior::Walking);
}

#[test]
fn stop_for_people_and_parked_vehicle_including_return_trip() {
    let (grid, f) = room(START, END);
    let mut p = Patrol::restore(SEED, f, &grid).unwrap();
    for tick in 0..6 {
        assert_eq!(p.step(tick, &local(&grid)), Behavior::Walking);
    }
    let before = p;
    let car = VehiclePose::new([-7., 16., -8.5], 0.).unwrap();
    for scene in [
        Local {
            others: &[feet(END)],
            ..local(&grid)
        },
        Local {
            vehicles: &[car.bounds()],
            ..local(&grid)
        },
        Local {
            others: &[p.facts().position],
            ..local(&grid)
        },
    ] {
        assert_eq!(p.step(6, &scene), Behavior::Blocked);
        assert_eq!(p, before);
    }
    for tick in 7..110 {
        p.step(tick, &local(&grid));
        if !p.facts().outbound && p.facts().wait_ticks == 0 {
            break;
        }
    }
    assert!(distance(p.facts().position, feet(END)) < 0.01);
    let before = p;
    let scene = Local {
        others: &[feet(START)],
        ..local(&grid)
    };
    assert_eq!(p.step(110, &scene), Behavior::Blocked);
    assert_eq!(p, before);
    assert_eq!(p.step(u64::MAX, &local(&grid)), Behavior::Returning);
    assert!(distance(before.facts().position, p.facts().position) < 0.045);
}

#[test]
fn floor_seams_edits_unknown_space_and_industry() {
    let (mut grid, f) = room(START, END);
    let mut p = Patrol::restore(SEED, f, &grid).unwrap();
    for (cell, block, old) in [
        (END, STONE, AIR),
        (END, WATER, AIR),
        ([-8, 17, -9], STONE, AIR),
        ([-8, 15, -9], AIR, PLANK),
        ([-9, 15, -9], AIR, PLANK),
    ] {
        grid.set(cell, block);
        assert_eq!(p.step(0, &local(&grid)), Behavior::Blocked);
        assert_eq!(p.facts(), f);
        assert_eq!(
            Patrol::restore(SEED, f, &grid).is_some(),
            cell != [-9, 15, -9]
        );
        grid.set(cell, old);
    }
    device(&mut grid, END);
    assert_eq!(p.step(0, &local(&grid)), Behavior::Blocked);
    grid.equipment.clear();
    for t in 0..12 {
        assert_eq!(p.step(t, &local(&grid)), Behavior::Walking);
    }
    grid.set([-9, 15, -9], AIR);
    let scene = Local {
        players: &[(9, [-8., 16., -10.5])],
        ..local(&grid)
    };
    assert!(!p.can_interact(9, f.identity, &scene));
    assert_eq!(p.step(12, &scene), Behavior::Blocked);
    assert!(Patrol::restore(SEED, p.facts(), &grid).is_none());
    grid.set([-9, 15, -9], PLANK);
    assert_eq!(p.step(13, &local(&grid)), Behavior::Walking);
    grid.unload_column(f.identity.home);
    assert_eq!(p.step(14, &local(&grid)), Behavior::Blocked);
    assert!(grid.blocks.is_empty());

    let (grid, f) = room([-2, 16, -9], [-3, 16, -9]);
    let p = Patrol::restore(SEED, f, &grid).unwrap();
    let scene = Local {
        players: &[(1, [0.5, 16., -8.5])],
        ..local(&grid)
    };
    assert!(!p.can_interact(1, f.identity, &scene));
}

#[test]
fn invalid_facts_or_local_input_never_advance() {
    let (grid, f) = room(START, END);
    assert!(Patrol::restore(SEED + 1, f, &grid).is_none());
    for bad in [
        Facts { yaw: f32::NAN, ..f },
        Facts { yaw: 10., ..f },
        Facts {
            wait_ticks: 60,
            ..f
        },
        Facts {
            start: [i32::MAX; 3],
            ..f
        },
        Facts { end: START, ..f },
        Facts {
            end: [-8, 16, -8],
            ..f
        },
        Facts {
            end: [-8, 17, -9],
            ..f
        },
        Facts {
            end: [-7, 16, -9],
            ..f
        },
        Facts {
            position: [f32::INFINITY; 3],
            ..f
        },
        Facts {
            position: [-8., 16., -8.4],
            ..f
        },
        Facts {
            position: [-8., 16.1, -8.5],
            ..f
        },
        Facts {
            position: [-8., 16., -8.5],
            wait_ticks: 1,
            ..f
        },
        Facts {
            outbound: false,
            ..f
        },
        Facts {
            start: [-1, 16, -9],
            end: [0, 16, -9],
            position: [-0.5, 16., -8.5],
            ..f
        },
    ] {
        assert!(Patrol::restore(SEED, bad, &grid).is_none(), "{bad:?}");
    }
    let mut p = Patrol::restore(SEED, f, &grid).unwrap();
    let player = (1, [-8.5, 16., -10.5]);
    let scene = Local {
        players: &[player],
        ..local(&grid)
    };
    for bad in [
        Local {
            players: &[player, player],
            ..scene
        },
        Local {
            players: &[player, (0, player.1)],
            ..scene
        },
        Local {
            players: &[player, (u32::MAX, player.1)],
            ..scene
        },
        Local {
            others: &[[f32::NAN; 3]],
            ..scene
        },
        Local {
            others: &[player.1; LOCAL_LIMIT + 1],
            ..scene
        },
        Local {
            vehicles: &[CollisionBox {
                min: [1.; 3],
                max: [0.; 3],
            }],
            ..scene
        },
    ] {
        assert!(!p.can_interact(1, f.identity, &bad));
        assert_eq!(p.step(1, &bad), Behavior::Blocked);
        assert_eq!(p.facts(), f);
    }
}

#[test]
fn coordinate_extremes_keep_the_same_column_and_progress() {
    for i in [-WORLD_LIMIT + 2, WORLD_LIMIT - 3] {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (grid, f) = room([i, 16, i], [i + dx, 16, i + dz]);
            let mut p = Patrol::restore(SEED, f, &grid).unwrap();
            let mut returning = false;
            for tick in 0..120 {
                let behavior = p.step(tick, &local(&grid));
                assert_ne!(behavior, Behavior::Blocked, "{tick} {:?}", p.facts());
                assert_eq!(column_at(p.facts().position), f.identity.home);
                assert_eq!(Patrol::restore(SEED, p.facts(), &grid), Some(p));
                returning |= behavior == Behavior::Returning;
                if returning && p.facts().outbound {
                    break;
                }
            }
            assert!(returning && distance(p.facts().position, f.position) < 0.01);
        }
    }
}
