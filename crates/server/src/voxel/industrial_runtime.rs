//! Per-connected-component optimistic commits. The world revision still orders
//! wire snapshots and saves, but never invalidates an unrelated factory.
use super::*;
use crate::process::{self, FlowStep, Group};
use std::sync::Arc;

mod water;

pub(super) const STEP_SECONDS: f64 = 0.2;

struct Slot {
    group: Arc<Group>,
    idle: Option<Vec<Equipment>>,
}

#[derive(Default)]
pub(crate) struct Runtime {
    slots: BTreeMap<u64, Slot>,
}

pub(crate) struct Input {
    group: Arc<Group>,
    devices: Vec<Equipment>,
}

pub(crate) struct Output {
    input: Input,
    result: Result<FlowStep, String>,
}

impl Input {
    pub(crate) fn solve(self) -> Output {
        let result = std::panic::catch_unwind(|| self.group.solve(&self.devices, STEP_SECONDS))
            .unwrap_or_else(|_| {
                Err("industrial worker panicked; previous inventory preserved".into())
            });
        Output {
            input: self,
            result,
        }
    }
}

/* Feed native equipment equality and Arc identity into the verified membership scan.
 * Origin Rust: fn current(world: &VoxelWorld, input: &[Equipment]) -> bool {
 *     input
 *         .iter()
 *         .all(|d| world.terrain.equipment.get(&d.id) == Some(d))
 * }
 */
fn current<T>(
    world: &VoxelWorld,
    group: &Arc<Group>,
    token: &Arc<Group>,
    input: &[Equipment],
    result: T,
) -> Option<T> {
    let same_group = Arc::ptr_eq(group, token);
    let equal: Vec<_> = input
        .iter()
        .map(|d| world.terrain.equipment.get(&d.id) == Some(d))
        .collect();
    industrial_commit::current(same_group, group.ids(), input, &equal, result)
}

impl Runtime {
    fn refresh(&mut self, world: &mut VoxelWorld) -> bool {
        let records = &world.terrain.equipment;
        let hydraulic = records.values().filter(|d| !d.kind.is_utility());
        if self
            .slots
            .values()
            .map(|s| s.group.ids().len())
            .sum::<usize>()
            == hydraulic.clone().count()
            && self.slots.values().all(|s| s.group.matches_map(records))
        {
            return true;
        }
        let devices: Vec<_> = hydraulic.cloned().collect();
        let groups = match process::topology(&devices) {
            Ok(groups) => groups,
            Err(error) => {
                self.slots.clear();
                let ids: Vec<_> = devices.iter().map(|d| d.id).collect();
                world.pause_group(&ids, &error);
                return false;
            }
        };
        let mut previous = std::mem::take(&mut self.slots);
        for group in groups {
            let key = group.ids()[0];
            // Same members and port geometry imply the same links. A merge,
            // split or replacement always gets a fresh token.
            let slot = previous
                .remove(&key)
                .filter(|s| s.group.ids() == group.ids() && s.group.matches_map(records))
                .unwrap_or_else(|| Slot {
                    group: Arc::new(group),
                    idle: None,
                });
            self.slots.insert(key, slot);
        }
        true
    }

    pub(crate) fn advance_online(
        &mut self,
        world: &mut VoxelWorld,
        completed: Vec<Output>,
    ) -> Vec<Input> {
        // A pending solve is speculative. Discard it without committing or launching more work.
        /* Discard all completed payloads before topology refresh when offline.
         * Origin Rust: if world.activity() == Activity::Paused {
         *             return vec![];
         *         }
         *         self.advance(world, completed)
         */
        let Some(completed) =
            industrial_commit::online_work(world.activity() != Activity::Paused, completed)
        else {
            return vec![];
        };
        self.advance(world, completed)
    }

    fn advance(&mut self, world: &mut VoxelWorld, mut completed: Vec<Output>) -> Vec<Input> {
        if world.industry.take_interrupted() {
            // Drop all tokens. Even a late result cannot match a new session.
            self.slots.clear();
        }
        if !self.refresh(world) {
            return vec![];
        }
        // A malformed grid must fail closed for loads, but cannot block passive flow.
        let mut power = if world.mode == GameMode::Survival {
            industry::power::budget(world).ok()
        } else {
            None
        };
        let water = water::Step::begin(world);
        // Group keys come from authority-created tokens, never worker device output.
        completed.sort_unstable_by_key(|out| out.input.group.ids()[0]);
        for Output { input, result } in completed {
            let Some(slot) = self.slots.get_mut(&input.group.ids()[0]) else {
                continue;
            };
            /* Pass only an admitted worker result to the world.
             * Origin Rust: if !Arc::ptr_eq(&slot.group, &input.group) || !current(world, &input.devices) {
             *                 continue;
             *             }
             */
            let Some(result) = current(world, &slot.group, &input.group, &input.devices, result)
            else {
                continue;
            };
            let before = world.industry.revision();
            let ids = slot.group.ids();
            match result.and_then(|step| world.commit_flow(ids, step, power.as_mut())) {
                Ok(true) if before == world.industry.revision() => {
                    // Only a successful, unchanged process step may sleep.
                    slot.idle = Some(input.devices);
                }
                Err(error) => {
                    world.pause_group(ids, &error);
                }
                _ => {}
            }
        }
        // All admitted hydraulic results have spent their power. Water updates
        // must precede the next snapshots or they would invalidate every solve.
        if let Some(step) = water {
            step.advance(world, power.as_mut());
        }
        self.slots
            .values_mut()
            .filter_map(|slot| {
                /* Check idle records against their owner group as well.
                 * Origin Rust: if slot.idle.as_ref().is_some_and(|ds| current(world, ds)) {
                 */
                if slot
                    .idle
                    .as_ref()
                    .is_some_and(|ds| current(world, &slot.group, &slot.group, ds, ()).is_some())
                {
                    return None;
                }
                slot.idle = None;
                let devices = slot
                    .group
                    .ids()
                    .iter()
                    .map(|id| world.terrain.equipment[id].clone())
                    .collect();
                Some(Input {
                    group: slot.group.clone(),
                    devices,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::tests::device;
    use process::{water_moles, PUMP_PRESSURE_PA, WATER_DENSITY_KG_M3, WATER_MOLAR_MASS_KG};

    mod power;
    mod water;

    fn water_loop() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let mut w = VoxelWorld::fixture(17);
        assert_eq!(w.mode, GameMode::Sandbox);
        install_loop(&mut w, 0, 40);
        let (tx, rx) = mpsc::channel(64);
        w.register_player(1, tx).unwrap();
        (w, rx)
    }

    fn install_loop(w: &mut VoxelWorld, offset: u64, z: i32) {
        for (id, kind, x) in [
            (1, EquipmentKind::Tank, 27),
            (2, EquipmentKind::Pump, 29),
            (3, EquipmentKind::Valve, 30),
            (4, EquipmentKind::Pipe, 31),
            (5, EquipmentKind::Tank, 32),
        ] {
            let mut d = device(id + offset, kind, [x, 7, z]);
            d.enabled = kind == EquipmentKind::Pump;
            assert!(w.terrain.equipment.insert(d.id, d).is_none());
        }
        *w.industry.next_equipment_id_for_test_mut() =
            w.industry.next_equipment_id().max(offset + 6);
        // Identical tanks at the same elevation, both above the outlet.
        for (id, liters) in [(1, 3000.0), (5, 4000.0)] {
            let tank = w.terrain.equipment.get_mut(&(offset + id)).unwrap();
            let (n, energy) = process::fill_water(tank, liters, 293.15).unwrap();
            w.industry.ledger_for_test_mut().injected_moles += n;
            w.industry.ledger_for_test_mut().injected_energy_j += energy;
        }
    }

    fn set_valve(w: &mut VoxelWorld, opening: f64) {
        w.players.get_mut(&1).unwrap().character.body.position = [30.5, 7.0, 43.5];
        w.tick += 6;
        w.equipment_command(
            1,
            EquipmentCommand::Configure {
                id: 3,
                revision: w.terrain.equipment[&3].revision,
                yaw: 0.0,
                pitch: (0.5 - exa_simulation::EYE_HEIGHT).atan2(3.0),
                enabled: false,
                opening,
                pump_reversed: false,
            },
        );
        assert_eq!(w.terrain.equipment[&3].opening, opening);
    }

    fn solve_loop(mut work: Vec<Input>) -> Output {
        assert_eq!(work.len(), 1);
        let input = work.pop().unwrap();
        assert_eq!(input.group.ids(), [1, 2, 3, 4, 5]);
        input.solve()
    }

    fn powered_step(work: Vec<Input>) -> Output {
        let out = solve_loop(work);
        let before = &out.input.devices;
        let step = out.result.as_ref().unwrap();
        assert!(water_moles(&before[0]) < water_moles(&before[4]));
        assert!(water_moles(&step.devices[0]) < water_moles(&before[0]));
        assert!(water_moles(&step.devices[4]) > water_moles(&before[4]));
        assert!(step.pump_work_j > 0.0);
        out
    }

    fn commit_pumped_step(rt: &mut Runtime, w: &mut VoxelWorld, out: Output) -> Vec<Input> {
        let mut expected = w.industry.ledger();
        let previous_j = expected.pump_work_j;
        expected.pump_work_j += out.result.as_ref().unwrap().pump_work_j;
        if w.mode == GameMode::Survival {
            expected.utility.pump_mj +=
                (out.result.as_ref().unwrap().pump_work_j * 1000.0).ceil() as u64;
        }
        let before = w.terrain.equipment.clone();
        let work = rt.advance_online(w, vec![out]);
        assert_eq!(w.industry.ledger(), expected);
        let after = &w.terrain.equipment;
        let dn = water_moles(&before[&1]) - water_moles(&after[&1]);
        let dv = dn * WATER_MOLAR_MASS_KG / WATER_DENSITY_KG_M3;
        let pump_j = dv * PUMP_PRESSURE_PA;
        let moles = |ds: &BTreeMap<u64, Equipment>| ds.values().map(water_moles).sum::<f64>();
        // Independent of the commit audit: each water column's centre is at half level.
        let energy = |ds: &BTreeMap<u64, Equipment>| {
            ds.values()
                .map(|d| {
                    let mass = water_moles(d) * WATER_MOLAR_MASS_KG;
                    let level = mass / WATER_DENSITY_KG_M3 / process::TANK_AREA_M2;
                    d.internal_energy_j + mass * 9.80665 * (f64::from(d.origin[1]) + level / 2.0)
                })
                .sum::<f64>()
        };
        let delta_j = energy(after) - energy(&before);
        let booked_j = w.industry.ledger().pump_work_j - previous_j;
        assert!(dn > 0.0);
        // Allow rounding when differencing ~4e5 mol and ~6e8 J totals.
        assert!((moles(after) - moles(&before)).abs() < 1e-9);
        assert!((water_moles(&after[&5]) - water_moles(&before[&5]) - dn).abs() < 1e-9);
        assert!((after[&2].reading.as_ref().unwrap().flow_m3_s * 0.2 - dv).abs() < 1e-14);
        assert!((pump_j - booked_j).abs() < 1e-9, "{pump_j} vs {booked_j} J");
        assert!((delta_j - pump_j).abs() < 1e-6, "{delta_j} vs {pump_j} J");
        work
    }

    #[test]
    fn valve_closure_rejects_pending_pump_work_and_reopening_resumes_transfer() {
        let (mut w, _rx) = water_loop();
        let mut rt = Runtime::default();
        let first = powered_step(rt.advance_online(&mut w, vec![]));
        let pending = powered_step(commit_pumped_step(&mut rt, &mut w, first));
        set_valve(&mut w, 0.0);
        let before = w.terrain.equipment.clone();
        let ledger = w.industry.ledger();
        let revision = w.industry.revision();
        let work = rt.advance_online(&mut w, vec![pending]);
        assert_eq!(w.terrain.equipment, before);
        assert_eq!(w.industry.ledger(), ledger);
        assert_eq!(w.industry.revision(), revision);

        let closed = solve_loop(work);
        assert_eq!(closed.result.as_ref().unwrap().pump_work_j, 0.0);
        let next = rt.advance_online(&mut w, vec![closed]);
        assert_eq!(
            w.terrain.equipment[&3].reading.as_ref().unwrap().status,
            OperatingState::Closed.status()
        );
        assert!(rt.advance_online(&mut w, vec![solve_loop(next)]).is_empty());
        for (id, d) in &w.terrain.equipment {
            assert_eq!(d.contents, before[id].contents);
            assert_eq!(d.internal_energy_j, before[id].internal_energy_j);
            assert_eq!(d.reading.as_ref().unwrap().flow_m3_s, 0.0);
        }
        assert_eq!(w.industry.ledger(), ledger);
        set_valve(&mut w, 1.0);
        let resumed = powered_step(rt.advance_online(&mut w, vec![]));
        commit_pumped_step(&mut rt, &mut w, resumed);
    }

    #[test]
    fn logout_discards_powered_transfer_and_reconnect_commits_only_one_step() {
        let (mut w, _rx) = water_loop();
        let mut rt = Runtime::default();
        let pending = powered_step(rt.advance_online(&mut w, vec![]));
        let one_step = pending.result.as_ref().unwrap().devices.clone();
        let before = w.terrain.equipment.clone();
        let ledger = w.industry.ledger();
        let revision = w.industry.revision();
        w.unregister_player(1);
        assert!(rt.advance_online(&mut w, vec![pending]).is_empty());
        assert_eq!(w.terrain.equipment, before);
        assert_eq!(w.industry.ledger(), ledger);
        assert!(rt.advance_online(&mut w, vec![]).is_empty());
        let (tx, _rx2) = mpsc::channel(64);
        w.register_player(2, tx).unwrap();
        let resumed = powered_step(rt.advance_online(&mut w, vec![]));
        assert_eq!(w.terrain.equipment, before);
        assert_eq!(w.industry.ledger(), ledger);
        assert_eq!(w.industry.revision(), revision);
        commit_pumped_step(&mut rt, &mut w, resumed);
        assert!(w.terrain.equipment.values().eq(&one_step));
        assert_eq!(w.industry.revision(), revision + 1);
    }

    #[test]
    fn last_logout_discards_pending_work_until_next_login() {
        let mut w = VoxelWorld::fixture(17);
        w.terrain
            .equipment
            .insert(1, device(1, EquipmentKind::Tank, [0, 81, 0]));
        let mut rt = Runtime::default();
        let (tx, _rx) = mpsc::channel(64);
        w.register_player(1, tx.clone()).unwrap();
        let work = rt.advance_online(&mut w, vec![]);
        assert_eq!(work.len(), 1);
        w.unregister_player(1);
        let before = w.terrain.equipment[&1].clone();
        assert!(rt
            .advance_online(&mut w, work.into_iter().map(Input::solve).collect())
            .is_empty());
        assert_eq!(before, w.terrain.equipment[&1]);
        w.register_player(2, tx).unwrap();
        assert_eq!(rt.advance_online(&mut w, vec![]).len(), 1);
    }

    #[test]
    fn unrelated_edits_do_not_discard_results_and_steady_groups_sleep() {
        let mut w = VoxelWorld::fixture(17);
        for (id, x) in [(1, 0), (2, 20)] {
            w.terrain
                .equipment
                .insert(id, device(id, EquipmentKind::Tank, [x, 81, 0]));
        }
        let mut rt = Runtime::default();
        let work = rt.advance(&mut w, vec![]);
        assert_eq!(work.len(), 2);
        let unchanged = work[1].group.clone();
        w.terrain.equipment.get_mut(&1).unwrap().revision += 1;
        *w.industry.revision_for_test_mut() += 1;
        w.terrain
            .equipment
            .insert(3, device(3, EquipmentKind::Tank, [-20, 81, 0]));
        let next = rt.advance(&mut w, work.into_iter().map(Input::solve).collect());
        assert!(w.terrain.equipment[&1].reading.is_none());
        assert!(w.terrain.equipment[&2].reading.is_some());
        assert!(Arc::ptr_eq(&unchanged, &rt.slots[&2].group));
        let next = rt.advance(&mut w, next.into_iter().map(Input::solve).collect());
        assert!(rt
            .advance(&mut w, next.into_iter().map(Input::solve).collect())
            .is_empty());
        w.terrain.equipment.get_mut(&2).unwrap().revision += 1;
        let resumed = rt.advance(&mut w, vec![]);
        assert_eq!(resumed.len(), 1);
        assert_eq!(resumed[0].group.ids(), [2]);
    }

    #[test]
    fn joining_pipes_rejects_both_old_groups_even_without_device_edits() {
        let mut w = VoxelWorld::fixture(17);
        for (id, x) in [(1, 0), (2, 2)] {
            w.terrain
                .equipment
                .insert(id, device(id, EquipmentKind::Pipe, [x, 81, 0]));
        }
        let mut rt = Runtime::default();
        let work = rt.advance(&mut w, vec![]);
        assert_eq!(work.len(), 2);
        w.terrain
            .equipment
            .insert(3, device(3, EquipmentKind::Pipe, [1, 81, 0]));
        let merged = rt.advance(&mut w, work.into_iter().map(Input::solve).collect());
        assert_eq!(merged.len(), 1);
        assert!(w.terrain.equipment.values().all(|d| d.reading.is_none()));
        w.terrain.equipment.remove(&3);
        let split = rt.advance(&mut w, merged.into_iter().map(Input::solve).collect());
        assert_eq!(split.len(), 2);
        assert!(w.terrain.equipment.values().all(|d| d.reading.is_none()));
    }

    #[test]
    fn replaced_token_or_changed_snapshot_cannot_even_publish_an_error() {
        let mut w = VoxelWorld::fixture(17);
        w.terrain
            .equipment
            .insert(1, device(1, EquipmentKind::Tank, [0, 81, 0]));
        let mut rt = Runtime::default();
        for case in 0..3 {
            let mut input = rt.advance(&mut w, vec![]).pop().unwrap();
            match case {
                0 => rt.slots.clear(), // Same IDs and geometry, fresh Arc.
                1 => input.devices.clear(),
                _ => input.devices[0].opening = 0.5, // Same ID and revision.
            }
            let records = w.terrain.equipment.clone();
            let ledger = w.industry.ledger();
            let revision = w.industry.revision();
            let next = rt.advance(
                &mut w,
                vec![Output {
                    input,
                    result: Err("stale".into()),
                }],
            );
            assert_eq!(next.len(), 1);
            assert_eq!(w.industry.revision(), revision);
            assert_eq!(w.industry.ledger(), ledger);
            assert_eq!(w.terrain.equipment, records);
        }
    }

    #[test]
    fn group_publication_preserves_neighbors_and_pauses_only_diagnostics() {
        let mut w = VoxelWorld::fixture(17);
        for id in 1..=3 {
            w.terrain
                .equipment
                .insert(id, device(id, EquipmentKind::Tank, [id as i32 * 6, 81, 0]));
        }
        let neighbor = w.terrain.equipment[&2].clone();
        let ledger = w.industry.ledger();
        let ids = [1, 3];
        let mut step = crate::process::solve(
            &[
                w.terrain.equipment[&1].clone(),
                w.terrain.equipment[&3].clone(),
            ],
            0.2,
        )
        .unwrap();
        step.devices.reverse();
        assert!(w.commit_group(&ids, Ok(step)));
        assert_eq!(w.terrain.equipment[&2], neighbor);
        let before = w.terrain.equipment.clone();
        let revision = w.industry.revision();
        let duplicate = FlowStep {
            devices: vec![before[&1].clone(); 2],
            pump_work_j: 0.0,
        };
        assert!(w.commit_group(&ids, Ok(duplicate)));
        assert_eq!(w.industry.revision(), revision + 1);
        for id in ids {
            let mut actual = w.terrain.equipment[&id].clone();
            assert!(
                actual.reading.take().unwrap().status.contains("暂停"),
                "Missing paused device diagnostic"
            );
            actual.reading = before[&id].reading.clone();
            assert_eq!(actual, before[&id]);
        }
        assert_eq!(w.terrain.equipment[&2], neighbor);
        let paused = w.terrain.equipment.clone();
        assert!(!w.apply_industry_result(revision, Err("stale".into())));
        *w.industry.revision_for_test_mut() = i64::MAX as u64;
        assert!(!w.commit_group(&ids, Err("exhausted".into())));
        assert_eq!(w.terrain.equipment, paused);
        assert_eq!(w.industry.ledger(), ledger);
    }
}
