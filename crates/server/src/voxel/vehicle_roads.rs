//! Terrain-only trips. Keep the generated grid intact and leave other actors
//! out of the local queries. No world ticks, player sessions or input devices.
use crate::voxel::{
    fleet::{Change, Fleet, VehicleId},
    VoxelWorld,
};
use exa_model::vehicle::{VehicleAssembly, VehicleSlot};
use exa_protocol::{road_step, PlayerInput, AIR, GRAVEL, PLANK, WATER, WOOD};
use exa_simulation::{
    grid::Grid,
    vehicle::{
        drive::{self, Boost, DriveState, DriveStep, Stop},
        mount, Blocked, Neighborhood, VehiclePose,
    },
};
use std::{collections::BTreeSet, f32::consts::FRAC_PI_2};

type Cell = [i32; 3];
const DRIVER: u32 = 1;
const FUEL: u64 = 60_000_000;

fn column([x, _, z]: Cell) -> [i32; 2] {
    [x.div_euclid(16), z.div_euclid(16)]
}

fn centre([x, y, z]: Cell) -> [f32; 3] {
    [x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5]
}

fn local(map: &Grid) -> Neighborhood<'_> {
    Neighborhood {
        map,
        actors: &[],
        vehicles: &[],
    }
}

fn keys(forward: f32, strafe: f32) -> PlayerInput {
    PlayerInput {
        forward,
        strafe,
        ..Default::default()
    }
}

struct Trip<'a> {
    near: Neighborhood<'a>,
    fleet: Fleet,
    id: VehicleId,
    initial: (DriveState, VehicleAssembly),
    tape: Vec<(PlayerInput, DriveStep)>,
}

impl<'a> Trip<'a> {
    fn start(map: &'a Grid, at: [f32; 3], yaw: f32) -> Self {
        let near = local(map);
        let pose = near
            .settle(VehiclePose::new(at, yaw).unwrap(), true)
            .unwrap();
        let mut fleet = Fleet::default();
        let id = fleet.create(pose, map, &[]).unwrap();
        let frame = fleet.get(id).unwrap();
        let ctx = frame.service_context();
        let mut parts = frame.assembly;
        for slot in VehicleSlot::ALL {
            parts.install(ctx, slot, slot.part()).unwrap();
        }
        assert_eq!(parts.load_one(ctx, "exa:plank"), Ok(FUEL));
        let ready = fleet
            .replace(id, frame.revision, Change::Service(parts), map, &[])
            .unwrap();
        let mut trip = Self {
            near,
            fleet,
            id,
            initial: (ready.state, parts),
            tape: Vec::new(),
        };
        trip.board();
        trip
    }

    fn commit(&mut self, change: Change) -> DriveState {
        let rev = self.fleet.get(self.id).unwrap().revision;
        let receipt = self
            .fleet
            .replace(self.id, rev, change, self.near.map, &[])
            .unwrap();
        assert_eq!(self.fleet.get(self.id).unwrap().state, receipt.state);
        receipt.state
    }

    // Use the same dry, clear transfer point for leaving and reboarding.
    // In particular Leave must never supply the braking for a trip.
    fn board(&mut self) {
        let car = self.fleet.get(self.id).unwrap();
        let state = car.state;
        assert_eq!(state.speed_mm_s(), 0);
        let feet = self.near.exit(state.pose).unwrap();
        if car.driver.is_some() {
            assert_eq!(self.commit(Change::Leave(DRIVER)), state);
        }
        assert!(self.fleet.driven_by(DRIVER).is_none());
        self.near.access(state.pose, feet).unwrap();
        assert_eq!(self.commit(Change::Board(DRIVER)), state);
        assert_eq!(self.fleet.driven_by(DRIVER).unwrap().id, self.id);
        println!(
            "tick={} parked={:?} transfer={feet:?}",
            self.tape.len(),
            state.pose
        );
    }

    fn hold(&mut self, ticks: usize, input: PlayerInput) {
        println!(
            "tick={} hold={ticks} forward={} steer={} ctrl={} brake={}",
            self.tape.len(),
            input.forward,
            input.strafe,
            input.sprint,
            input.jump
        );
        for _ in 0..ticks {
            let car = self.fleet.driven_by(DRIVER).unwrap();
            let (old, parts) = (car.state, car.assembly);
            let out = drive::step(&self.near, old, parts, input).unwrap();
            if let Some(reason) = out.stop {
                let [x, y, z] = old.pose.position().map(|v| v.floor() as i32);
                for h in y - 2..=y + 1 {
                    for b in z - 2..=z + 2 {
                        let row = (x - 2..=x + 2)
                            .map(|a| self.near.map.get([a, h, b]))
                            .collect::<Vec<_>>();
                        println!("x={}..={} y={h} z={b} blocks={row:?}", x - 2, x + 2);
                    }
                }
                panic!(
                    "tick={} {reason:?} from={old:?} bounds={:?} input={input:?} result={out:?}",
                    self.tape.len() + 1,
                    old.pose.bounds()
                );
            }
            assert_eq!(out.impact, None);
            let state = self.commit(Change::Drive {
                driver: DRIVER,
                step: out,
            });
            assert_eq!(state, out.state);
            let cost = if out.boost == Boost::Active {
                assert!(input.sprint && state.speed_mm_s() > drive::PEDAL_MM_S);
                state.speed_mm_s() as u64 * 10
            } else {
                assert_eq!(out.boost, Boost::Idle);
                0
            };
            assert_eq!(out.spent_millijoules, cost);
            assert_eq!(self.fleet.get(self.id).unwrap().assembly, out.assembly);
            assert_eq!(
                parts.fuel_millijoules() - out.assembly.fuel_millijoules(),
                cost
            );
            let delta = state.pose.position()[1] - old.pose.position()[1];
            if delta != 0. {
                println!(
                    "tick={} dy={delta} pose={:?}",
                    self.tape.len() + 1,
                    state.pose
                );
                assert_eq!(delta.abs(), 0.5);
            }
            self.tape.push((input, out));
        }
    }

    fn stopped(&self, at: [f32; 3]) {
        let state = self.fleet.get(self.id).unwrap().state;
        assert_eq!(state.speed_mm_s(), 0);
        let [x, y, z] = state.pose.position();
        assert_eq!(y, at[1]);
        assert!(
            (x - at[0]).hypot(z - at[2]) < 0.05,
            "{state:?} expected {at:?}"
        );
        self.near.check(state.pose, true).unwrap();
    }

    fn replay(&self, expected_cost: u64) {
        let (mut state, mut parts) = self.initial;
        let mut distance = 0.;
        let mut peak = 0;
        let mut spent = 0;
        for (i, &(input, expected)) in self.tape.iter().enumerate() {
            let actual = drive::step(&self.near, state, parts, input).unwrap();
            assert_eq!(actual, expected, "replay tick {}", i + 1);
            let [x, _, z] = state.pose.position();
            let [a, _, b] = actual.state.pose.position();
            distance += (x - a).hypot(z - b);
            peak = peak.max(actual.state.speed_mm_s().abs());
            spent += actual.spent_millijoules;
            (state, parts) = (actual.state, actual.assembly);
        }
        assert_eq!(state, self.fleet.get(self.id).unwrap().state);
        assert_eq!(spent, expected_cost);
        assert_eq!(parts.fuel_millijoules(), FUEL - spent);
        println!(
            "ticks={} seconds={:.3} horizontal_m={distance:.3} peak_mm_s={peak} spent_mJ={spent}",
            self.tape.len(),
            self.tape.len() as f32 / 30.
        );
    }
}

#[test]
fn timber_bridge_out_and_back() {
    let mut world = VoxelWorld::new(200).unwrap();
    for c in [[1, 1], [2, 1]] {
        world.ensure_column(c).unwrap();
    }
    let map = &world.terrain;
    for x in 28..=39 {
        for z in 24..=26 {
            assert_eq!(map.get([x, 26, z]), PLANK);
            assert_eq!(map.get([x, 27, z]), AIR);
        }
    }
    assert_eq!(map.get([31, 25, 25]), WOOD);
    assert_eq!(map.get([32, 24, 25]), WATER);
    let west = [26.8, 27., 25.5];
    let mut trip = Trip::start(map, west, FRAC_PI_2);
    let brake = PlayerInput {
        jump: true,
        ..Default::default()
    };
    trip.hold(40, keys(1., 0.));
    assert_eq!(trip.tape.last().unwrap().1.state.speed_mm_s(), 6000);
    trip.hold(
        24,
        PlayerInput {
            sprint: true,
            ..keys(1., 0.)
        },
    );
    assert_eq!(trip.tape.last().unwrap().1.state.speed_mm_s(), 9600);
    trip.hold(28, brake);
    trip.stopped([41.43, 28., 25.5]);
    trip.board();
    let east = trip.tape.len();
    trip.hold(152, keys(-1., 0.));
    trip.hold(9, brake);
    trip.stopped(west);
    trip.board();
    for leg in [&trip.tape[..east], &trip.tape[east..]] {
        for x in 28..=39 {
            assert!(
                leg.iter().any(|(_, step)| {
                    let [a, y, z] = step.state.pose.position();
                    a.floor() as i32 == x && y == 27. && (z - 25.5).abs() < 0.01
                }),
                "missed bridge x={x}"
            );
        }
    }
    trip.replay(1_890_000);

    // Negative control on a copy only. Replay the identical approach and
    // reject the first unsupported sweep before the front crosses x=32.
    let mut broken = map.clone();
    broken.set([32, 26, 25], AIR);
    let (mut state, mut parts) = trip.initial;
    for &(input, expected) in &trip.tape[..east] {
        let step = drive::step(&local(&broken), state, parts, input).unwrap();
        if let Some(stop) = step.stop {
            assert!(matches!(
                stop,
                Stop::Blocked(Blocked::Unsupported | Blocked::Water)
            ));
            assert_eq!(step.state, DriveState::parked(state.pose));
            assert_eq!(step.assembly, parts);
            assert_eq!(step.spent_millijoules, 0);
            assert!(state.pose.bounds().max[0] <= 32.);
            assert!(expected.state.pose.bounds().max[0] > 32.);
            println!("missing plank stop={stop:?} at={state:?}");
            return;
        }
        assert_eq!(step, expected);
        (state, parts) = (step.state, step.assembly);
    }
    panic!("crossed a missing plank");
}

// Script the two measured bends. At 1.50 m/s, ten ticks to accelerate and
// twenty to coast cover 0.75 m together. Each extra pedal tick adds 5 cm.
fn roll(trip: &mut Trip<'_>, ticks: usize, reverse: bool, steer: f32) {
    let axis = if reverse { -0.5 } else { 1. / 7. };
    trip.hold(ticks, keys(axis, steer));
    trip.hold(20, keys(0., steer));
    assert_eq!(trip.fleet.get(trip.id).unwrap().state.speed_mm_s(), 0);
}

fn corner(trip: &mut Trip<'_>, pivot: Cell, reverse: bool, sign: f32) {
    // Enter and leave 1.10 m from the pivot. Three low-speed arcs of
    // 1.35, 0.80 and 1.35 m turn the car about 35, 20 and 35 degrees.
    println!("pivot={pivot:?} sign={sign} reverse={reverse}");
    let steer = if reverse { -sign } else { sign };
    roll(trip, 22, reverse, steer * 0.9903057);
    roll(trip, 11, !reverse, -steer * 0.9774083);
    roll(trip, 22, reverse, steer * 0.9903057);
    let pose = trip.fleet.get(trip.id).unwrap().state.pose;
    let yaw = if sign < 0. { -FRAC_PI_2 } else { 0. };
    assert!((pose.yaw() - yaw).abs() < 0.001, "{pose:?}");
}

fn town_leg(trip: &mut Trip<'_>, path: &[Cell], reverse: bool) {
    let begin = trip.tape.len();
    let last = path.len() - 1;
    // 41 m north, 5 m west, 17 m north. Reverse the straights for the
    // return journey. Both legs turn left first, then right.
    let (first, second) = if reverse { (17, 22) } else { (41, 46) };
    roll(trip, if reverse { 313 } else { 793 }, reverse, 0.);
    corner(trip, path[first], reverse, -1.);
    roll(trip, 51, reverse, 0.);
    corner(trip, path[second], reverse, 1.);
    roll(trip, if reverse { 793 } else { 313 }, reverse, 0.);
    trip.stopped(centre(path[last]));
    trip.board();
    // At the first southern stair the axles straddle two different gravel
    // levels. Check the actual chassis height above the higher contact.
    let leg = &trip.tape[begin..];
    let pose = leg
        .iter()
        .map(|(_, step)| step.state.pose)
        .find(|p| {
            let [x, _, z] = p.position();
            (x + 299.5).abs() < 0.05 && (z + 167.5).abs() < 0.04
        })
        .unwrap();
    for (slot, block) in [
        (VehicleSlot::FrontAxle, [-300, 26, -169]),
        (VehicleSlot::RearAxle, [-300, 25, -167]),
    ] {
        let [x, _, z] = pose.world_point(mount(slot));
        assert_eq!([x.floor() as i32, z.floor() as i32], [block[0], block[2]]);
        assert_eq!(trip.near.map.get(block), GRAVEL);
    }
    assert_eq!(pose.position()[1], 27.);
    println!(
        "reverse={reverse} leg_ticks={} split_level={pose:?}",
        leg.len()
    );
    let mut cells = Vec::new();
    for (_, step) in leg {
        let [x, _, z] = step.state.pose.position();
        cells.push([x.floor() as i32, z.floor() as i32]);
    }
    cells.dedup();
    assert_eq!(
        cells,
        path.iter().map(|&[x, _, z]| [x, z]).collect::<Vec<_>>()
    );
}

#[test]
fn default_town_gates_out_and_back() {
    let mut world = VoxelWorld::new(12345).unwrap();
    let pair = [[-300, -104], [-286, -293]];
    let patch = world.towns.roads.patch([-19, -11]).unwrap();
    let route = &patch.roads[&pair];
    let mut path: Vec<_> = route.centerline.iter().map(|s| s.center.pos).collect();
    // Canonical route order starts at the smaller X, the northern town.
    // Start at the documented southern gate instead and drive north.
    path.reverse();
    assert_eq!(path.len(), 64);
    assert_eq!(path[0], [-300, 25, -164]);
    assert_eq!(path[41], [-300, 26, -205]);
    assert_eq!(path[46], [-305, 27, -205]);
    assert_eq!(path[63], [-305, 29, -222]);
    let mut columns = BTreeSet::new();
    for &[x, y, z] in &path {
        // Include road shoulders, transfer points and the back of the car
        // inside both towns, even where a gate is against a column edge.
        for dx in [-2, 2] {
            for dz in [-2, 2] {
                columns.insert(column([x + dx, y, z + dz]));
            }
        }
    }
    println!("pair={pair:?} columns={columns:?} centreline={path:?}");
    assert!(columns.contains(&[-19, -11]));
    for c in columns {
        world.ensure_column(c).unwrap();
    }
    let map = &world.terrain;
    let mut treads = Vec::new();
    for &[x, y, z] in &path {
        assert!(matches!(map.get([x, y, z]), GRAVEL | PLANK));
        if road_step(map.get([x, y + 1, z])) {
            treads.push([x, y + 1, z]);
        }
    }
    println!("treads={treads:?}");
    assert_eq!(
        treads,
        [
            [-300, 26, -168],
            [-300, 27, -176],
            [-300, 27, -188],
            [-301, 27, -205],
            [-305, 28, -206],
            [-305, 29, -215],
        ]
    );
    assert_ne!(column(path[0]), column(*path.last().unwrap()));
    let mut trip = Trip::start(map, centre(path[0]), 0.);
    town_leg(&mut trip, &path, false);
    path.reverse();
    town_leg(&mut trip, &path, true);
    for dy in [0.5, -0.5] {
        assert!(trip
            .tape
            .windows(2)
            .any(|w| w[1].1.state.pose.position()[1] - w[0].1.state.pose.position()[1] == dy));
    }
    trip.replay(0);
}
