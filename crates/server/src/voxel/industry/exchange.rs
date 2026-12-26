//! Sandbox transfers between one device and the external supply.
use super::*;
use crate::industry_data::ExchangeLedger;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::voxel) enum Exchange {
    FillWater { liters: f64, temperature: f64 },
    Charge { amounts: [f64; 2], temperature: f64 },
    Heat(f64),
    Drain,
}

fn is_sealed(device: &Equipment) -> bool {
    matches!(device.kind, EquipmentKind::Vessel | EquipmentKind::Reboiler)
}

impl VoxelWorld {
    pub(in crate::voxel) fn exchange(
        &mut self,
        player: u32,
        id: u64,
        operation: Exchange,
    ) -> Result<()> {
        let p = self.players.get(&player).context("玩家尚未连接。")?;
        anyhow::ensure!(
            p.character.hp > 0 && p.actions.open_container.is_none(),
            "当前无法操作设备。"
        );
        // Drain uses the target kind for the aim hint, even before a confirmed hit.
        let target = self.terrain.equipment.get(&id);
        let needs_sealed = match operation {
            Exchange::Charge { .. } | Exchange::Heat(_) => true,
            Exchange::Drain => target.is_some_and(is_sealed),
            Exchange::FillWater { .. } => false,
        };
        anyhow::ensure!(
            self.equipment_target(player, p, p.character.yaw, p.character.pitch)
                .is_some_and(|hit| hit.equipment == Some(id)),
            if needs_sealed {
                "请在近处瞄准密闭容器。"
            } else {
                "请在近处瞄准要注排的储罐。"
            }
        );
        let device = target.context("设备不存在。")?;
        let (mut changed, ledger) = operation.prepare(device.clone(), self.industry.ledger())?;
        let revision = inventory::next_revision(self.industry.revision())?;
        changed.revision = revision;
        changed.reading = None;
        self.industry.commit_device_ledger(
            &mut self.terrain.equipment,
            changed,
            revision,
            Some(ledger),
        )
    }
}

impl Exchange {
    fn prepare(
        self,
        mut device: Equipment,
        mut ledger: ExchangeLedger,
    ) -> Result<(Equipment, ExchangeLedger)> {
        let sealed = is_sealed(&device);
        match self {
            Self::Charge { .. } | Self::Heat(_) if !sealed => {
                anyhow::bail!("此指令需要密闭罐或再沸器。")
            }
            Self::FillWater {
                liters,
                temperature,
            } => {
                let (moles, energy) = crate::process::fill_water(&mut device, liters, temperature)
                    .map_err(anyhow::Error::msg)?;
                ledger.injected_moles += moles;
                ledger.injected_energy_j += energy;
            }
            Self::Drain if !sealed => {
                let (moles, energy) =
                    crate::process::drain_water(&mut device).map_err(anyhow::Error::msg)?;
                ledger.drained_moles += moles;
                ledger.drained_energy_j += energy;
            }
            Self::Charge {
                amounts,
                temperature,
            } => {
                let energy = crate::process::charge(&mut device, amounts, temperature)
                    .map_err(anyhow::Error::msg)?;
                for (total, n) in ledger.hydro_injected_moles.iter_mut().zip(amounts) {
                    *total += n;
                }
                ledger.hydro_injected_energy_j += energy;
            }
            Self::Heat(joules) => {
                crate::process::heat(&mut device, joules).map_err(anyhow::Error::msg)?;
                if joules >= 0.0 {
                    ledger.heat_added_j += joules;
                } else {
                    ledger.heat_removed_j -= joules;
                }
            }
            Self::Drain => {
                let amounts = crate::thermo::amounts_from_materials(&device.contents)
                    .map_err(anyhow::Error::msg)?;
                for (total, n) in ledger.hydro_drained_moles.iter_mut().zip(amounts) {
                    *total += n;
                }
                ledger.hydro_drained_energy_j += crate::process::stored_energy_j(&device);
                device.contents.clear();
                device.internal_energy_j = 0.0;
            }
        }
        let range_error = if sealed {
            "物料或能量交换超出范围。"
        } else {
            "注排结果超出有效范围。"
        };
        anyhow::ensure!(ledger.valid() && device.valid(), range_error);
        Ok((device, ledger))
    }
}
