//! Per-session inspection replies. Reports are derived and never saved.
use super::*;

fn tracks_structure(report: &AssemblyReport) -> bool {
    matches!(
        report.status,
        AssemblyStatus::Complete | AssemblyStatus::Incomplete
    )
}

impl VoxelWorld {
    pub(super) fn check_assembly(
        &mut self,
        player: u32,
        request_id: u64,
        id: u64,
        revision: u64,
        yaw: f32,
        pitch: f32,
    ) {
        if request_id == 0 || request_id > i64::MAX as u64 || id == 0 || id > i64::MAX as u64 {
            return;
        }
        self.broadcast_assembly_reports();
        let Some(p) = self.players.get(&player) else {
            return;
        };
        if let Some(last) = &p.connection.assembly_report {
            if request_id == last.request_id && id == last.master_id {
                self.send_required(player, ServerMessage::AssemblyReport(last.clone()));
                return;
            }
            if request_id <= last.request_id {
                return;
            }
        }
        let result = (|| -> Result<()> {
            anyhow::ensure!(
                p.character.hp > 0 && p.actions.open_container.is_none(),
                "当前无法检查设备。"
            );
            anyhow::ensure!(
                self.tick >= p.connection.assembly_after,
                "检查过快，请稍后重试。"
            );
            let hit = self
                .equipment_target(player, p, yaw, pitch)
                .context("设备太远或被遮挡。");
            anyhow::ensure!(hit?.equipment == Some(id), "请瞄准要检查的设备。");
            let master = self.terrain.equipment.get(&id).context("设备已被拆除。");
            let master = master?;
            anyhow::ensure!(
                matches!(
                    master.kind,
                    EquipmentKind::HeatExchanger
                        | EquipmentKind::Column
                        | EquipmentKind::RefluxColumn
                ) && master.revision == revision,
                "设备类型或版本已变化。"
            );
            Ok(())
        })();
        let report = match result {
            Ok(()) => crate::assembly::inspect(&self.terrain.equipment, id, request_id),
            Err(error) => AssemblyReport {
                request_id,
                master_id: id,
                master_kind: self
                    .terrain
                    .equipment
                    .get(&id)
                    .filter(|d| {
                        matches!(
                            d.kind,
                            EquipmentKind::HeatExchanger
                                | EquipmentKind::Column
                                | EquipmentKind::RefluxColumn
                        )
                    })
                    .map_or(EquipmentKind::HeatExchanger, |d| d.kind),
                status: AssemblyStatus::Rejected,
                lines: vec![],
                message: error.to_string(),
            },
        };
        if tracks_structure(&report) {
            self.industry.track_assembly(&self.terrain.equipment);
        }
        let p = self.players.get_mut(&player).unwrap();
        p.connection.assembly_after = self.tick.saturating_add(15);
        p.connection.assembly_report = Some(report.clone());
        self.send_required(player, ServerMessage::AssemblyReport(report));
    }

    /// No repeated matching or process solving. A single bounded structural comparison
    /// invalidates inspected reports on construction/direction changes, including new pipes.
    pub(super) fn broadcast_assembly_reports(&mut self) {
        let has_reports = self.players.values().any(|p| {
            p.connection
                .assembly_report
                .as_ref()
                .is_some_and(tracks_structure)
        });
        if !self
            .industry
            .invalidate_assembly(&self.terrain.equipment, has_reports)
        {
            return;
        }
        let mut slow = vec![];
        for (&id, p) in &mut self.players {
            let Some(report) = &mut p.connection.assembly_report else {
                continue;
            };
            if !tracks_structure(report) {
                continue;
            }
            report.status = AssemblyStatus::Stale;
            report.lines.clear();
            report.message = "工业结构或泵方向已变化，请重新检查部件。".into();
            let message = ServerMessage::AssemblyReport(report.clone());
            if let Err(error) = p.connection.queue_required(message) {
                slow.push((id, error));
            }
        }
        for (id, error) in slow {
            self.delivery_failed(id, error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn world() -> (VoxelWorld, mpsc::Receiver<ServerMessage>) {
        let mut w = VoxelWorld::fixture(7);
        w.terrain.equipment.replace(crate::assembly::tests::unit());
        w.npcs.clear();
        w.ground.items_for_test_mut().clear();
        let (tx, rx) = mpsc::channel(256);
        w.register_player(1, tx).unwrap();
        // Inspection fixtures are at y=1; replace terrain locally with known air.
        for x in -1..=0 {
            for z in -1..=0 {
                w.terrain.apply_chunk([x * 16, 0, z * 16], &vec![AIR; 4096]);
            }
        }
        w.players.get_mut(&1).unwrap().character.body.position = [1.0, 1.0, -2.0];
        (w, rx)
    }
    fn check(w: &mut VoxelWorld, req: u64) {
        let delta = [0.0f32, 1.5 - (1.0 + exa_simulation::EYE_HEIGHT), 2.5];
        w.check_assembly(1, req, 1, 0, std::f32::consts::PI, delta[1].atan2(delta[2]));
    }
    fn next_report(rx: &mut mpsc::Receiver<ServerMessage>) -> AssemblyReport {
        let ServerMessage::AssemblyReport(report) = rx.try_recv().unwrap() else {
            panic!("expected an assembly report");
        };
        assert!(report.valid());
        report
    }

    #[test]
    fn stale_before_retry_then_check_against_the_new_pump_direction() {
        let (mut w, mut rx) = world();
        check(&mut w, 1);
        assert_eq!(next_report(&mut rx).status, AssemblyStatus::Complete);
        w.terrain.equipment.get_mut(&11).unwrap().pump_reversed = true;
        w.tick += 15;
        check(&mut w, 2);
        let stale = next_report(&mut rx);
        assert_eq!((stale.request_id, stale.status), (1, AssemblyStatus::Stale));
        assert!(stale.lines.is_empty());
        let next = next_report(&mut rx);
        assert_eq!(
            (next.request_id, next.status),
            (2, AssemblyStatus::Incomplete)
        );
        assert!(next.lines[0].message.contains("泵方向错误"));
        w.broadcast_assembly_reports();
        assert!(rx.try_recv().is_err());
        check(&mut w, 2);
        assert_eq!(next_report(&mut rx), next);
        w.terrain.equipment.get_mut(&11).unwrap().pump_reversed = false;
        w.broadcast_assembly_reports();
        w.broadcast_assembly_reports();
        let stale = next_report(&mut rx);
        assert_eq!((stale.request_id, stale.status), (2, AssemblyStatus::Stale));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn reports_ignore_racks_and_controls_but_include_the_whole_column_design() {
        use crate::assembly::tests::device;
        let (mut w, mut rx) = world();
        let mut tower = device(40, EquipmentKind::Column, [20, 1, 0]);
        tower.column_design = Some(ColumnDesign::default());
        w.terrain.equipment.insert(40, tower);
        check(&mut w, 1);
        assert_eq!(next_report(&mut rx).status, AssemblyStatus::Complete);

        let rack = device(90, EquipmentKind::PipeRack, [-1, 1, 0]);
        w.terrain.equipment.insert(90, rack);
        w.terrain.equipment.get_mut(&11).unwrap().enabled = true;
        w.terrain.equipment.get_mut(&10).unwrap().revision += 1;
        w.broadcast_assembly_reports();
        w.terrain.equipment.remove(&90);
        w.broadcast_assembly_reports();
        assert!(rx.try_recv().is_err());

        let tower = w.terrain.equipment.get_mut(&40).unwrap();
        let geometry = tower.geometry();
        tower.column_design.as_mut().unwrap().spec.reflux_ratio += 1.0;
        assert!(tower.valid());
        assert_eq!(tower.geometry(), geometry);
        w.broadcast_assembly_reports();
        assert_eq!(next_report(&mut rx).status, AssemblyStatus::Stale);
        w.broadcast_assembly_reports();
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_rejected_or_departing_viewer_cannot_retire_another_viewers_report() {
        for disconnect in [false, true] {
            let (mut w, mut rx) = world();
            let (tx, mut other) = mpsc::channel(16);
            w.register_at(2, tx, [1.0, 1.0, -2.0]).unwrap();
            check(&mut w, 1);
            let pitch = (1.5 - (1.0 + exa_simulation::EYE_HEIGHT)).atan2(2.5);
            w.check_assembly(2, 10, 1, 0, std::f32::consts::PI, pitch);
            assert_eq!(next_report(&mut rx).status, AssemblyStatus::Complete);
            assert_eq!(next_report(&mut other).status, AssemblyStatus::Complete);
            if disconnect {
                w.unregister_player(2);
            } else {
                // The second viewer replaces only their own report during cooldown.
                w.check_assembly(2, 11, 1, 0, std::f32::consts::PI, pitch);
                assert_eq!(next_report(&mut other).status, AssemblyStatus::Rejected);
            }
            w.broadcast_assembly_reports();
            assert!(rx.try_recv().is_err());
            w.terrain.equipment.remove(&13);
            w.broadcast_assembly_reports();
            let stale = next_report(&mut rx);
            assert_eq!((stale.request_id, stale.status), (1, AssemblyStatus::Stale));
            assert!(other.try_recv().is_err());
        }
    }

    #[test]
    fn closed_inspection_queue_ends_fresh_cached_and_invalidated_reports() {
        for case in ["fresh", "cached", "stale"] {
            let (mut w, mut rx) = world();
            if case != "fresh" {
                check(&mut w, 1);
                assert!(matches!(
                    rx.try_recv(),
                    Ok(ServerMessage::AssemblyReport(_))
                ));
            }
            rx.close();
            if case == "stale" {
                w.terrain.equipment.remove(&13);
                w.broadcast_assembly_reports();
            } else {
                check(&mut w, 1);
            }
            assert_eq!(w.player_count(), 0, "{case}");
        }
    }

    #[test]
    fn authority_caches_replies_and_invalidates_only_structure_not_running_facts() {
        let (mut w, _rx) = world();
        check(&mut w, 1);
        assert_eq!(
            w.players[&1]
                .connection
                .assembly_report
                .as_ref()
                .unwrap()
                .status,
            AssemblyStatus::Complete
        );
        w.terrain.equipment.get_mut(&10).unwrap().internal_energy_j = 42.0;
        w.terrain.equipment.get_mut(&12).unwrap().opening = 0.0;
        w.broadcast_assembly_reports();
        assert_eq!(
            w.players[&1]
                .connection
                .assembly_report
                .as_ref()
                .unwrap()
                .status,
            AssemblyStatus::Complete
        );
        w.terrain.equipment.remove(&13);
        w.broadcast_assembly_reports();
        assert_eq!(
            w.players[&1]
                .connection
                .assembly_report
                .as_ref()
                .unwrap()
                .status,
            AssemblyStatus::Stale
        );
        check(&mut w, 1); // Retry never reruns a formerly complete inspection.
        assert_eq!(
            w.players[&1]
                .connection
                .assembly_report
                .as_ref()
                .unwrap()
                .status,
            AssemblyStatus::Stale
        );
        w.tick += 15;
        check(&mut w, 2);
        assert_eq!(
            w.players[&1]
                .connection
                .assembly_report
                .as_ref()
                .unwrap()
                .status,
            AssemblyStatus::Incomplete
        );
        w.players.get_mut(&1).unwrap().character.body.position = [100.0; 3];
        w.tick += 15;
        check(&mut w, 3);
        assert_eq!(
            w.players[&1]
                .connection
                .assembly_report
                .as_ref()
                .unwrap()
                .status,
            AssemblyStatus::Rejected
        );
    }
}
