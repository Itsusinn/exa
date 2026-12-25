//! Replay B2d inputs with a live survival profile. Only setup may place a
//! body or service a frame directly. No seat binding or terrain edits here.
use super::*;
use exa_protocol::vehicle::{VehicleAction, VehicleOperation, VehicleRequest, VehicleTarget};
use exa_simulation::{vehicle::BODY_HEIGHT, EYE_HEIGHT};
use std::time::Instant;

mod routes;

const FUEL: u64 = 60_000_000;
const PROFILE: [u8; 16] = [73; 16];

fn connect(w: &mut VoxelWorld) -> Receiver {
    // Room for real column batches, clock and snapshots. Drain every tick.
    let (tx, rx) = mpsc::channel(64);
    w.register_profile(1, PROFILE, "courier".into(), tx)
        .unwrap();
    rx
}

struct Journey {
    w: VoxelWorld,
    rx: Receiver,
    id: VehicleId,
    supplies: PlayerInventory,
    cargo: fleet::Cargo,
    positions: Vec<[f32; 3]>,
    started: Instant,
}

impl Journey {
    fn start(seed: u64, at: [f32; 3], yaw: f32, road: &[[i32; 2]]) -> Self {
        let started = Instant::now();
        let mut w = VoxelWorld::new(seed).unwrap();
        w.mode = GameMode::Survival;
        w.ensure_new_roster().unwrap();
        // Precompute road patches so streaming does not depend on worker
        // timing. Only the route and shoulders need terrain before login.
        let mut view = BTreeSet::new();
        for &[x, z] in road {
            w.ensure_column([x, z]).unwrap();
            for dx in -VIEW_RADIUS..=VIEW_RADIUS {
                for dz in -VIEW_RADIUS..=VIEW_RADIUS {
                    view.insert([x + dx, z + dz]);
                }
            }
        }
        for c in view {
            w.warm_region(c);
        }

        // Construct before registration so even a spawn beside the bridge
        // cannot occupy the initial chassis. Keep every generated actor.
        let local = w.vehicle_neighbors(at, 0, None).unwrap();
        let near = local.view(&w.terrain);
        let pose = near
            .settle(VehiclePose::new(at, yaw).unwrap(), true)
            .unwrap();
        assert_eq!(pose.position(), at);
        let feet = near.exit(pose).unwrap();
        let id = facing(&mut w, at, yaw);
        let rx = connect(&mut w);
        assert!(w.actors_clear(feet, 1));
        let p = w.players.get_mut(&1).unwrap();
        p.character.body = Body {
            position: feet,
            grounded: true,
            ..Default::default()
        };
        let mut supplies = p.character.inventory.clone();
        let mut cargo = std::array::from_fn(|_| None);
        cargo[8] = supplies.slots[0].take();
        assert!(cargo[8].as_ref().unwrap().instance.is_some());
        assert!(!supplies.is_empty());
        supplies.revision += 1;
        let mut trip = Self {
            w,
            rx,
            id,
            supplies,
            cargo,
            positions: Vec::new(),
            started,
        };
        trip.on_foot(1, false);
        let target = trip.inspect();
        trip.command(VehicleAction::Operate {
            target,
            inventory_revision: trip.w.players[&1].character.inventory.revision,
            operation: VehicleOperation::Deposit {
                from: 0,
                cargo_slot: 8,
                quantity: 1,
            },
        });
        trip.on_foot(6, false);
        trip.check_load(0);
        trip.enter();
        trip
    }

    fn vehicle(&self) -> &fleet::Vehicle {
        self.w.frontier.fleet.get(self.id).unwrap()
    }

    fn command(&mut self, action: VehicleAction) {
        let p = &self.w.players[&1];
        let req = VehicleRequest {
            player_id: 1,
            generation: p.character.life.generation,
            request_id: self.w.vehicle_result(1).map_or(1, |r| r.request_id + 1),
            yaw: p.character.yaw,
            pitch: p.character.pitch,
            action,
        };
        let revision =
            self.vehicle().revision + u64::from(!matches!(action, VehicleAction::Inspect { .. }));
        self.w.vehicle_command(1, req);
        let r = self.w.vehicle_result(1).unwrap();
        assert!(
            r.valid() && r.success,
            "tick={} {req:?} -> {r:?}",
            self.w.tick
        );
        assert_eq!(
            (r.request_id, r.id, r.revision),
            (req.request_id, Some(self.id.get()), Some(revision))
        );
        assert_eq!(self.vehicle().revision, revision);
        println!("tick={} {action:?} -> {r:?}", self.w.tick);
    }

    fn inspect(&mut self) -> VehicleTarget {
        assert!(self.w.tick >= self.w.players[&1].actions.edit_after);
        self.command(VehicleAction::Inspect { id: self.id.get() });
        let view = self.w.vehicle_cargo(1).unwrap();
        assert_eq!(view.slots.as_ref(), Some(&self.vehicle().cargo));
        assert_eq!(
            (view.target.id, view.target.revision),
            (self.id.get(), self.vehicle().revision)
        );
        view.target
    }

    fn enter(&mut self) {
        let target = self.inspect();
        let parked = self.vehicle().state;
        assert_eq!(parked.speed_mm_s(), 0);
        self.command(VehicleAction::Board { target });
        assert_eq!(self.vehicle().driver, Some(1));
        assert_eq!(self.vehicle().state, parked);
        assert_eq!(
            self.w.players[&1].character.body.position,
            parked.pose.driver_feet()
        );
        assert!(self.w.vehicle_cargo(1).is_none());
    }

    // This trip sends at most one input per tick and never discards a queue.
    // Sample before sending and after execution, never infer an ACK from time.
    fn drained_seq(&self) -> u32 {
        let inputs = &self.w.players[&1].connection.inputs;
        assert!(inputs.inbox.is_empty());
        assert_eq!(inputs.received, inputs.last_seq);
        assert_eq!(inputs.snapshot_seq(), inputs.last_seq);
        inputs.received
    }

    // Record the completed tick after pairing World3d with PublicScene.
    // An enemy hit or later bleeding is distinct from a vehicle impact.
    fn trace_frame(&self) {
        let p = &self.w.players[&1];
        let car = self.vehicle();
        println!(
            "frame seed={} tick={} seq={} driver={:?} pos={:?} yaw={} mm_s={} feet={:?} residents={} enemies={} hp={} bleeding={} driven_mJ={}",
            self.w.world_seed, self.w.tick, p.connection.inputs.snapshot_seq(), car.driver,
            car.state.pose.position(), car.state.pose.yaw(), car.state.speed_mm_s(),
            p.character.body.position, self.w.frontier.roster.as_ref().unwrap().len(), self.w.npcs.len(),
            p.character.hp, p.character.injuries.bleeding(), self.w.frontier.energy.driven_mj()
        );
        for (_, npc) in self.w.npcs.nearby(p.character.body.position, 4.) {
            if npc.attack_tick == self.w.tick {
                println!(
                    "tick={} attack={} feet={:?}",
                    self.w.tick, npc.actor.id, npc.body.position
                );
            }
        }
    }

    // Turn the live gaze back toward the chassis while waiting. Inspect alone
    // cannot change the gaze used to refresh the private cargo view.
    fn on_foot(&mut self, ticks: usize, idle_last: bool) {
        let parked = self.vehicle().state;
        let [x, y, z] = parked.pose.position();
        let [a, b, c] = self.w.players[&1].character.body.position;
        let look = PlayerInput {
            yaw: (x - a).atan2(c - z),
            pitch: (y + BODY_HEIGHT * 0.5 - b - EYE_HEIGHT).atan2((x - a).hypot(z - c)),
            ..Default::default()
        };
        for n in 1..=ticks {
            let tick = self.w.tick;
            let before = self.drained_seq();
            let idle = idle_last && n == ticks;
            let expected = if idle {
                before
            } else {
                let next = before.checked_add(1).unwrap();
                queue(&mut self.w, 1, look);
                assert_eq!(self.w.players[&1].connection.inputs.inbox, [(next, look)]);
                next
            };
            self.w.tick();
            assert_eq!(self.w.tick, tick + 1);
            let s = frame(&mut self.rx);
            let p = &self.w.players[&1];
            assert_eq!(self.drained_seq(), expected);
            assert_eq!(s.seq, expected);
            if idle {
                assert_ne!(u64::from(s.seq), self.w.tick);
                println!("idle tick={} seq={} previous={before}", self.w.tick, s.seq);
            }
            assert_eq!(s.seq, p.connection.inputs.snapshot_seq());
            assert_eq!((p.character.yaw, p.character.pitch), (look.yaw, look.pitch));
            assert_eq!(s.body, p.character.body);
            assert!(s.body.grounded && !s.flying && s.hp > 0);
            assert_eq!(s.survival.unwrap().life, p.character.life);
            assert_eq!(s.inventory, p.character.inventory);
            assert!(self.w.frontier.fleet.driven_by(1).is_none());
            assert_eq!(self.vehicle().state, parked);
            let scene = self.w.public_scene(1, &s.actors).unwrap();
            let row = scene.vehicle(self.id.get()).unwrap();
            assert!(row.driver.is_none());
            assert_eq!(row.target.revision, self.vehicle().revision);
            assert_eq!((row.anchor, row.speed_mm_s), (parked.pose.position(), 0));
            self.trace_frame();
        }
        let p = &self.w.players[&1];
        assert!(p
            .view
            .sent_columns
            .contains(&column_at(p.character.body.position)));
        println!(
            "tick={} parked={parked:?} feet={:?} view={:?} residents={} enemies={} columns={} sent={} hp={} elapsed={:?}",
            self.w.tick,
            p.character.body.position,
            (look.yaw, look.pitch),
            self.w.frontier.roster.as_ref().unwrap().len(),
            self.w.npcs.len(),
            self.w.terrain.columns().len(),
            p.view.sent_columns.len(),
            p.character.hp,
            self.started.elapsed()
        );
    }

    fn hold(&mut self, ticks: usize, input: PlayerInput) {
        println!(
            "drive={} tick={} hold={ticks} input={input:?}",
            self.positions.len(),
            self.w.tick
        );
        for _ in 0..ticks {
            let old = self.vehicle().state;
            let next = self.drained_seq().checked_add(1).unwrap();
            // Parent helper checks the actual receipt against the shared rule,
            // plus World3d, driver, pose, velocity, revision and energy deltas.
            let step = drive_once(&mut self.w, &mut self.rx, input);
            assert_eq!(
                (step.stop, step.impact),
                (None, None),
                "tick={} from={old:?} input={input:?}",
                self.w.tick
            );
            assert_eq!(self.drained_seq(), next);
            assert_eq!(self.vehicle().driver, Some(1));
            let state = self.vehicle().state;
            assert_eq!(state, step.state);
            self.trace_frame();
            let expected = if input.sprint {
                drive::Boost::Active
            } else {
                drive::Boost::Idle
            };
            assert_eq!(step.boost, expected);
            if !input.sprint {
                assert_eq!(step.spent_millijoules, 0);
            }
            let pos = state.pose.position();
            self.positions.push(pos);
            let dy = pos[1] - old.pose.position()[1];
            if dy != 0. {
                assert_eq!(dy.abs(), 0.5);
                println!("drive={} dy={dy} pos={pos:?}", self.positions.len());
            }
        }
        println!(
            "state={:?} driven_mJ={}",
            self.vehicle().state,
            self.w.frontier.energy.driven_mj()
        );
    }

    fn check_load(&self, spent: u64) {
        let energy = self.w.frontier.energy;
        assert_eq!(energy.loaded_mj(), u128::from(FUEL));
        assert_eq!(energy.driven_mj(), u128::from(spent));
        assert_eq!(energy.discarded_mj(), 0);
        assert_eq!(self.vehicle().assembly.fuel_millijoules(), FUEL - spent);
        assert_eq!(self.vehicle().cargo, self.cargo);
        assert_eq!(self.w.players[&1].character.inventory, self.supplies);
    }

    fn leave(&mut self, at: [f32; 3], spent: u64) {
        let parked = self.vehicle().state;
        assert_eq!(parked.speed_mm_s(), 0);
        assert!(
            distance(parked.pose.position(), at) < 0.05,
            "{parked:?} expected {at:?}"
        );
        self.check_load(spent);
        self.command(VehicleAction::Leave { id: self.id.get() });
        assert_eq!(self.vehicle().driver, None);
        assert_eq!(self.vehicle().state, parked);
        println!(
            "drive={} exit={:?}",
            self.positions.len(),
            self.w.players[&1].character.body.position
        );
        assert_eq!(self.w.players[&1].actions.edit_after, self.w.tick + 6);
        // Five look inputs and one real idle step, with the car still parked.
        self.on_foot(6, true);
        self.check_load(spent);
    }

    fn reopen(&self) {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/r7-c3c2-validation/worlds");
        std::fs::create_dir_all(&root).unwrap();
        let dir = tempfile::tempdir_in(root).unwrap();
        let path = dir.path().join("world3d.bin");
        self.w.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let manifest: Save = rmp_serde::from_slice(&bytes[8..]).unwrap();
        assert_eq!(manifest.version, 29);
        assert!(manifest.frontier.is_some());
        let mut restored = VoxelWorld::load(&path).unwrap();
        assert_eq!((restored.tick, restored.clock), (self.w.tick, self.w.clock));
        assert_eq!(
            restored.frontier_snapshot().unwrap(),
            self.w.frontier_snapshot().unwrap()
        );
        assert_eq!(restored.frontier.energy, self.w.frontier.energy);
        let _rx = connect(&mut restored);
        let car = restored.frontier.fleet.get(self.id).unwrap();
        assert_eq!(car, self.vehicle());
        let tool = self.cargo[8].as_ref().unwrap().instance.unwrap();
        assert_eq!(
            restored.frontier.fleet.tool_owner(&tool.uuid),
            Some(self.id)
        );
        let p = &restored.players[&1];
        assert_eq!(p.character.life, self.w.players[&1].character.life);
        assert_eq!(p.character.body, self.w.players[&1].character.body);
        assert_eq!(p.character.inventory.slots, self.supplies.slots);
        println!("v29 reconnected elapsed={:?}", self.started.elapsed());
    }
}

impl Drop for Journey {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let car = self.w.frontier.fleet.get(self.id);
            let actors = car.and_then(|v| {
                self.w
                    .vehicle_neighbors(v.state.pose.position(), 1, Some(self.id))
                    .ok()
            });
            eprintln!(
                "seed={} tick={} drive={} car={car:?} local feet={:?} elapsed={:?}",
                self.w.world_seed,
                self.w.tick,
                self.positions.len(),
                actors.map(|a| a.actors),
                self.started.elapsed()
            );
        }
    }
}
