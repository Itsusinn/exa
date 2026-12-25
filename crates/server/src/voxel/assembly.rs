//! Per-session inspection replies. Reports are derived and never saved.
use super::*;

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
        self.industry
            .set_assembly_structure(crate::assembly::structure(&self.terrain.equipment));
        let p = self.players.get_mut(&player).unwrap();
        p.connection.assembly_after = self.tick.saturating_add(15);
        p.connection.assembly_report = Some(report.clone());
        self.send_required(player, ServerMessage::AssemblyReport(report));
    }

    /// No repeated matching or process solving. A single bounded structural comparison
    /// invalidates inspected reports on construction/direction changes, including new pipes.
    pub(super) fn broadcast_assembly_reports(&mut self) {
        if !self.players.values().any(|p| {
            p.connection.assembly_report.as_ref().is_some_and(|r| {
                matches!(
                    r.status,
                    AssemblyStatus::Complete | AssemblyStatus::Incomplete
                )
            })
        }) {
            return;
        }
        let current = crate::assembly::structure(&self.terrain.equipment);
        if self.industry.assembly_structure() == current {
            return;
        }
        self.industry.set_assembly_structure(current);
        let mut slow = vec![];
        for (&id, p) in &mut self.players {
            let Some(report) = &mut p.connection.assembly_report else {
                continue;
            };
            if !matches!(
                report.status,
                AssemblyStatus::Complete | AssemblyStatus::Incomplete
            ) {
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
