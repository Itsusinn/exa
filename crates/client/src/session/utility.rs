//! Thin session API for the utility panel. The server owns all settlement.
use super::*;
use std::sync::Arc;

mod hints;
mod panel;
pub use hints::UtilityHints;
pub use panel::{UtilityIntent, UtilityPlan, UtilityStatus};

/// Keep with the displayed action. Stock changes alone do not stale a target.
#[derive(Clone, Debug)]
pub struct UtilityTarget {
    login: Arc<()>,
    player_id: u32,
    generation: u32,
    id: u64,
    revision: u64,
    geometry: EquipmentGeometry,
    watermark: u64,
}

impl UtilityTarget {
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

impl Session {
    fn utility_life(&self) -> Option<&SurvivalSnapshot> {
        let life = self.model.survival.as_deref()?;
        (self.connected()
            && self.model.ready
            && self.model.hp > 0
            && !self.model.dead()
            && (1..=i32::MAX as u32).contains(&self.model.player_id)
            && matches!(self.model.calendar, Some((GameMode::Survival, _)))
            && life.life.generation != 0)
            .then_some(life)
    }

    /// Sticky owner-only result. Compare both request_id and id with the sent request.
    pub fn utility_result(&self) -> Option<&UtilityResult> {
        self.utility_life()?.utility.as_ref()
    }

    pub fn utility_target(&self, yaw: f32, pitch: f32) -> Option<UtilityTarget> {
        let life = self.utility_life()?;
        let device = self.equipment_target(yaw, pitch)?;
        if !device.valid()
            || !matches!(
                device.kind,
                EquipmentKind::Generator
                    | EquipmentKind::WaterIntake
                    | EquipmentKind::WaterPurifier
                    | EquipmentKind::Tank
            )
        {
            return None;
        }
        Some(UtilityTarget {
            login: self.utility_login.clone(),
            player_id: self.model.player_id,
            generation: life.life.generation,
            id: device.id,
            revision: device.revision,
            geometry: device.geometry(),
            watermark: self.connection.request_ids()?.utility.last(),
        })
    }

    fn checked_utility_device(
        &self,
        target: &UtilityTarget,
        yaw: f32,
        pitch: f32,
    ) -> Result<&Equipment, String> {
        if matches!(self.utility_status, UtilityStatus::Pending { .. }) {
            return Err("请等待上次设备操作的回复。".into());
        }
        let life = self.utility_life().ok_or("当前无法操作生存设备。")?;
        if !Arc::ptr_eq(&target.login, &self.utility_login)
            || target.player_id != self.model.player_id
            || target.generation != life.life.generation
        {
            return Err("连接或角色已变化。".into());
        }
        if self.model.container.is_some()
            || life.needs.dressing.is_some()
            || life.needs.rest.is_some()
            || life.craft.as_ref().is_some_and(|v| v.active.is_some())
        {
            return Err("请先关闭容器或结束当前动作。".into());
        }
        self.equipment_target(yaw, pitch)
            .filter(|d| d.id == target.id && d.revision == target.revision && d.valid())
            .ok_or_else(|| "请重新瞄准并选择设备。".into())
    }

    /// Low-level transport API. Panels must use preflight_utility and submit_utility.
    /// Returns the queued request number, not an acknowledgement. Send one at
    /// a time if every acknowledgement is needed. Capture action expectations
    /// when displaying the confirmation, never refresh them at submission.
    pub fn send_utility(
        &mut self,
        target: &UtilityTarget,
        action: UtilityAction,
        yaw: f32,
        pitch: f32,
    ) -> Result<u64, String> {
        let device = self.checked_utility_device(target, yaw, pitch)?;
        if !action.supports(device.kind) {
            return Err("此设备不支持该操作。".into());
        }
        let inventory = &self.model.inventory;
        let available = match action {
            UtilityAction::SetEnabled { enabled } => enabled != device.enabled,
            UtilityAction::LoadFuel {
                slot,
                expected_inventory_revision,
            } => {
                inventory.revision == expected_inventory_revision
                    && inventory.revision < i64::MAX as u64
                    && inventory
                        .slots
                        .get(usize::from(slot))
                        .is_some_and(Option::is_some)
            }
            UtilityAction::CollectWater {
                servings,
                expected_inventory_revision,
            } => {
                inventory.revision == expected_inventory_revision
                    && inventory.revision < i64::MAX as u64
                    && matches!(device.utility, Some(UtilityInventory::DrinkingWater(n)) if servings > 0 && servings <= n)
            }
            UtilityAction::DiscardFuel {
                expected_millijoules,
            } => {
                !device.enabled
                    && expected_millijoules > 0
                    && device.utility == Some(UtilityInventory::Fuel(expected_millijoules))
            }
            UtilityAction::DrainWater {
                expected_moles,
                expected_internal_energy_j,
            } => {
                matches!(device.contents.as_slice(), [c] if c.moles.to_bits() == expected_moles.to_bits())
                    && device.internal_energy_j.to_bits() == expected_internal_energy_j.to_bits()
            }
        };
        if !available {
            return Err("设备状态或背包已变化，请重新确认。".into());
        }
        let (wire, ids) = self.connection.request_sender().ok_or("连接已关闭。")?;
        let prepared = ids
            .utility
            .prepare(wire)
            .ok_or("设备操作编号已用尽，请重连。")?;
        let request = UtilityRequest {
            player_id: target.player_id,
            generation: target.generation,
            request_id: prepared.id(),
            id: target.id,
            revision: target.revision,
            yaw,
            pitch,
            action,
        };
        prepared.send(ClientMessage::Equipment(
            request.generation,
            EquipmentCommand::Utility(request),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    struct Wire(mpsc::Sender<ClientMessage>);
    impl Transport for Wire {
        fn send(&self, message: ClientMessage) -> Result<(), String> {
            self.0.try_send(message).map_err(|error| error.to_string())
        }
        fn poll(&mut self) -> Option<NetworkEvent> {
            None
        }
    }

    fn setup(s: &mut Session) -> mpsc::Receiver<ClientMessage> {
        let (tx, rx) = mpsc::channel(1);
        s.attach_test_transport(Wire(tx));
        s.model.player_id = 1;
        s.model.ready = true;
        s.model.hp = 100;
        s.model.calendar = Some((GameMode::Survival, Default::default()));
        s.model.survival = Some(Box::new(SurvivalSnapshot {
            utility: None,
            craft: None,
            life: Default::default(),
            needs: Default::default(),
            remains: vec![],
            death_cause: None,
        }));
        s.model.body.position = [30.5, 20., 33.5];
        s.model.terrain = Grid::empty();
        s.model.terrain.equipment.insert(
            1,
            Equipment {
                id: 1,
                revision: 3,
                kind: EquipmentKind::Generator,
                origin: [30, 20, 30],
                axis: 0,
                pipe_ends: None,
                tank_size: None,
                column_design: None,
                contents: vec![],
                internal_energy_j: 0.,
                enabled: false,
                unit_enabled: false,
                utility: Some(UtilityInventory::Fuel(0)),
                opening: 1.,
                pump_reversed: false,
                thermal: None,
                reading: None,
            },
        );
        rx
    }

    #[test]
    fn stale_inventory_or_discard_confirmation_cannot_be_silently_refreshed() {
        let mut s = Session::default();
        let mut rx = setup(&mut s);
        let pitch = (0.5 - exa_simulation::EYE_HEIGHT).atan2(3.);
        let target = s.utility_target(0., pitch).unwrap();
        s.model.inventory.slots[0] = Some(InventoryEntry {
            item_id: "exa:wood".into(),
            quantity: 1,
            instance: None,
        });
        let load = UtilityAction::LoadFuel {
            slot: 0,
            expected_inventory_revision: 0,
        };
        s.model.inventory.revision = 1;
        assert!(s.send_utility(&target, load, 0., pitch).is_err());
        let discard = UtilityAction::DiscardFuel {
            expected_millijoules: 10,
        };
        s.model.terrain.equipment.get_mut(&1).unwrap().utility = Some(UtilityInventory::Fuel(9));
        assert!(s.send_utility(&target, discard, 0., pitch).is_err());
        assert_eq!(s.connection.request_ids().unwrap().utility.last(), 0);
        assert!(rx.try_recv().is_err());
        let (_, ids) = s.connection.request_sender().unwrap();
        ids.utility.observe(i64::MAX as u64);
        assert!(s
            .send_utility(
                &target,
                UtilityAction::SetEnabled { enabled: true },
                0.,
                pitch
            )
            .is_err());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn utility_queue_rejects_stale_handles_and_only_advances_on_send() {
        let mut s = Session::default();
        let mut rx = setup(&mut s);
        let pitch = (0.5 - exa_simulation::EYE_HEIGHT).atan2(3.);
        let target = s.utility_target(0., pitch).unwrap();
        let on = UtilityAction::SetEnabled { enabled: true };
        assert!(s.send_utility(&target, on, f32::NAN, pitch).is_err());
        assert_eq!(s.send_utility(&target, on, 0., pitch), Ok(1));
        assert!(s.send_utility(&target, on, 0., pitch).is_err());
        assert_eq!(s.connection.request_ids().unwrap().utility.last(), 1);
        let ClientMessage::Equipment(1, EquipmentCommand::Utility(r)) = rx.try_recv().unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (r.request_id, r.id, r.revision, r.player_id, r.generation),
            (1, 1, 3, 1, 1)
        );
        assert!(s.utility_result().is_none());
        s.model.survival.as_mut().unwrap().utility = Some(UtilityResult {
            request_id: 1,
            id: 1,
            success: false,
            message: "失败".into(),
        });
        assert_eq!(s.utility_result().unwrap().request_id, 1);
        s.model.terrain.equipment.get_mut(&1).unwrap().revision += 1;
        assert!(s.send_utility(&target, on, 0., pitch).is_err());
        s.model.terrain.equipment.get_mut(&1).unwrap().revision = 3;
        s.model.survival.as_mut().unwrap().life.generation += 1;
        assert!(s.send_utility(&target, on, 0., pitch).is_err());
        s.disconnect();
        let _rx = setup(&mut s);
        assert!(s.utility_result().is_none());
        assert!(s.send_utility(&target, on, 0., pitch).is_err());
        let next = s.utility_target(0., pitch).unwrap();
        assert_eq!(s.send_utility(&next, on, 0., pitch), Ok(1));
    }
}
