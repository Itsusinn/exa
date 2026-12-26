//! Device control validation and per-connection unit request replay.
use super::*;

impl VoxelWorld {
    pub(super) fn apply_control(&mut self, player: u32, command: &EquipmentCommand) -> Result<()> {
        let changed = self.control_candidate(player, command)?;
        let edit_after = self.equipment_edit_after()?;
        let revision = changed.revision;
        let p = self.players.get_mut(&player).unwrap();
        self.industry
            .commit_device_ledger(&mut self.terrain.equipment, changed, revision, None)?;
        p.actions.edit_after = edit_after;
        Ok(())
    }

    fn control_candidate(&self, player: u32, command: &EquipmentCommand) -> Result<Equipment> {
        self.require_external_access(player)?;
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        anyhow::ensure!(
            p.character.hp > 0
                && p.actions.open_container.is_none()
                && self.tick >= p.actions.edit_after,
            "当前无法操作设备。"
        );
        let control_target = |id, expected: u64, yaw, pitch| -> Result<&Equipment> {
            anyhow::ensure!(
                self.equipment_target(player, p, yaw, pitch)
                    .is_some_and(|hit| hit.equipment == Some(id)),
                "设备太远或被遮挡。"
            );
            let old = self.terrain.equipment.get(&id).context("设备不存在。")?;
            anyhow::ensure!(old.revision == expected, "设备已变化，请重试。");
            Ok(old)
        };
        let mut changed = match *command {
            EquipmentCommand::Configure {
                id,
                revision,
                yaw,
                pitch,
                enabled,
                opening,
                pump_reversed,
            } => {
                let old = control_target(id, revision, yaw, pitch)?;
                anyhow::ensure!(
                    matches!(old.kind, EquipmentKind::Pump | EquipmentKind::Valve),
                    "此设备没有可调控制。"
                );
                Equipment {
                    enabled,
                    opening,
                    pump_reversed,
                    ..old.clone()
                }
            }
            EquipmentCommand::ConfigureThermal {
                id,
                revision,
                yaw,
                pitch,
                ref settings,
            } => {
                let old = control_target(id, revision, yaw, pitch)?;
                anyhow::ensure!(
                    old.kind.has_thermal_control() && settings.valid(),
                    "无效换热设置。"
                );
                Equipment {
                    thermal: Some(settings.clone()),
                    ..old.clone()
                }
            }
            EquipmentCommand::SetUnitEnabled {
                id,
                revision,
                yaw,
                pitch,
                enabled,
                ..
            } => {
                anyhow::ensure!(yaw.is_finite() && pitch.is_finite(), "无效视线参数。");
                let old = control_target(id, revision, yaw, pitch)?;
                anyhow::ensure!(old.kind.is_process_unit(), "此设备没有单元运行控制。");
                Equipment {
                    unit_enabled: enabled,
                    ..old.clone()
                }
            }
            _ => unreachable!("only control requests reach apply_control"),
        };
        changed.reading = None;
        if matches!(command, EquipmentCommand::Configure { .. }) {
            anyhow::ensure!(changed.valid(), "无效设备设置。");
        }
        changed.revision = inventory::next_revision(self.industry.revision())?;
        if matches!(command, EquipmentCommand::SetUnitEnabled { .. }) {
            anyhow::ensure!(changed.valid(), "无效设备事实。");
        }
        Ok(changed)
    }

    pub(super) fn apply_unit_request(
        &mut self,
        player: u32,
        command: EquipmentCommand,
    ) -> Result<()> {
        let EquipmentCommand::SetUnitEnabled { request_id, .. } = command else {
            anyhow::bail!("无效单元控制请求。");
        };
        anyhow::ensure!(
            request_id > 0 && request_id <= i64::MAX as u64,
            "无效单元请求编号。"
        );
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        if let Some((previous, error)) = &p.connection.unit_request {
            let EquipmentCommand::SetUnitEnabled {
                request_id: old_request,
                ..
            } = previous
            else {
                unreachable!("unit request cache only stores unit commands");
            };
            if request_id == *old_request {
                anyhow::ensure!(*previous == command, "单元请求编号重复且内容不同。");
                return match error {
                    Some(error) => Err(anyhow::anyhow!(error.clone())),
                    None => Ok(()),
                };
            }
            anyhow::ensure!(request_id > *old_request, "单元控制请求已过期。");
        }
        let result = self.apply_control(player, &command);
        let error = result.as_ref().err().map(ToString::to_string);
        self.players
            .get_mut(&player)
            .unwrap()
            .connection
            .unit_request = Some((command, error));
        result
    }
}
