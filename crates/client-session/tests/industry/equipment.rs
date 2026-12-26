//! Inventory selection and equipment commands shared by the industrial scenarios.
use super::{
    geometry::{aim, device_target},
    peer::Peer,
};
use exa_protocol::*;
use std::time::Duration;

pub(super) fn item_count(bag: &PlayerInventory, name: &str) -> u32 {
    bag.iter()
        .filter(|item| item.item_id == name)
        .map(|item| item.quantity)
        .sum()
}

impl Peer {
    pub(super) async fn kit(&mut self, item: &str) {
        let before = self.quantity(item).await;
        tokio::time::sleep(Duration::from_millis(550)).await;
        self.chat("/industry kit").await;
        self.wait(|m| item_count(&m.inventory, item) > before).await;
    }

    pub(super) async fn quantity(&self, name: &str) -> u32 {
        item_count(&self.model.lock().await.inventory, name)
    }

    async fn item_slot(&self, name: &str) -> u8 {
        self.model
            .lock()
            .await
            .inventory
            .slots
            .iter()
            .position(|item| item.as_ref().is_some_and(|item| item.item_id == name))
            .unwrap() as u8
    }

    pub(super) async fn select_equipment(&mut self, name: &str) -> u8 {
        let slot = self.item_slot(name).await;
        self.select_slot(slot).await;
        slot
    }

    async fn select_slot(&mut self, slot: u8) {
        assert!(slot < HOTBAR_SLOTS as u8);
        self.send(ClientMessage::Inventory(
            0,
            InventoryCommand::Select { slot },
        ))
        .await;
        self.wait(|m| m.inventory.selected == slot).await;
    }

    pub(super) async fn place_command(
        &mut self,
        kind: EquipmentKind,
        origin: [i32; 3],
        design: Option<ColumnDesign>,
    ) -> ClientMessage {
        let slot = self.item_slot(kind.item_id()).await;
        let slot = if usize::from(slot) >= HOTBAR_SLOTS {
            let last = HOTBAR_SLOTS - 1;
            let m = self.model.lock().await;
            let revision = m.inventory.revision;
            let quantity = m.inventory.slots[slot as usize].as_ref().unwrap().quantity;
            drop(m);
            self.send(ClientMessage::Inventory(
                0,
                InventoryCommand::Move {
                    revision,
                    from: slot,
                    to: last as u8,
                    quantity,
                },
            ))
            .await;
            self.wait(|m| {
                m.inventory.slots[last]
                    .as_ref()
                    .is_some_and(|i| i.item_id == kind.item_id())
            })
            .await;
            last as u8
        } else {
            slot
        };
        self.select_slot(slot).await;
        let [x, y, z] = origin;
        self.placement(kind, 0, [x, y - 1, z], None, design, slot)
            .await
    }

    pub(super) async fn wait_for_devices(&self, count: usize) {
        self.wait_for(&format!("{count} visible devices"), |m| {
            m.terrain.equipment.len() == count
        })
        .await;
    }

    pub(super) async fn device(&self, id: u64) -> Equipment {
        self.model.lock().await.terrain.equipment[&id].clone()
    }

    pub(super) async fn device_of_kind(&self, kind: EquipmentKind) -> Equipment {
        self.model
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .find(|d| d.kind == kind)
            .unwrap_or_else(|| panic!("missing {kind:?}"))
            .clone()
    }

    pub(super) async fn placed_id(&self, origin: [i32; 3]) -> u64 {
        self.wait(|m| m.terrain.equipment.values().any(|e| e.origin == origin))
            .await;
        self.model
            .lock()
            .await
            .terrain
            .equipment
            .values()
            .find(|e| e.origin == origin)
            .unwrap()
            .id
    }

    pub(super) async fn place(&mut self, kind: EquipmentKind, axis: u8, target: [i32; 3]) {
        self.place_sized(kind, axis, target, None).await;
    }

    pub(super) async fn place_sized(
        &mut self,
        kind: EquipmentKind,
        axis: u8,
        target: [i32; 3],
        tank_size: Option<TankSize>,
    ) {
        let slot = self.select_equipment(kind.item_id()).await;
        let command = self
            .placement(kind, axis, target, tank_size, None, slot)
            .await;
        self.send(command).await;
    }

    async fn placement(
        &self,
        kind: EquipmentKind,
        axis: u8,
        target: [i32; 3],
        tank_size: Option<TankSize>,
        column_design: Option<ColumnDesign>,
        slot: u8,
    ) -> ClientMessage {
        let m = self.model.lock().await;
        let (yaw, pitch) = aim(
            m.body.position,
            [
                target[0] as f32 + 0.5,
                target[1] as f32 + 1.0,
                target[2] as f32 + 0.5,
            ],
        );
        ClientMessage::Equipment(
            0,
            EquipmentCommand::Place {
                target,
                yaw,
                pitch,
                kind,
                axis,
                tank_size,
                column_design,
                inventory_revision: m.inventory.revision,
                slot,
            },
        )
    }

    pub(super) async fn fill_tank(&mut self, id: u64, liters: u32, temperature: f64) {
        let tank = self.device(id).await;
        assert_eq!(tank.kind, EquipmentKind::Tank);
        self.point_at(&tank).await;
        tokio::time::sleep(Duration::from_millis(550)).await;
        self.chat(&format!("/industry fill {id} {liters} {temperature}"))
            .await;
        self.wait(|m| !m.terrain.equipment[&id].contents.is_empty())
            .await;
    }

    pub(super) async fn configure(&mut self, id: u64, enabled: bool, opening: f64, reversed: bool) {
        let device = self.device(id).await;
        let (yaw, pitch) = self.point_at(&device).await;
        self.send(ClientMessage::Equipment(
            0,
            EquipmentCommand::Configure {
                id,
                revision: device.revision,
                yaw,
                pitch,
                enabled,
                opening,
                pump_reversed: reversed,
            },
        ))
        .await;
        self.wait(|m| m.terrain.equipment[&id].revision > device.revision)
            .await;
    }

    // Column inspections use the command ray directly. The exchanger also exercises input ACKs.
    pub(super) async fn inspect(&mut self, id: u64, request_id: u64) -> AssemblyReport {
        let (revision, angles) = {
            let m = self.model.lock().await;
            let device = &m.terrain.equipment[&id];
            (device.revision, aim(m.body.position, device_target(device)))
        };
        self.request_report(id, revision, request_id, angles).await
    }

    pub(super) async fn check_assembly(&mut self, id: u64, request_id: u64) -> AssemblyReport {
        let device = self.device(id).await;
        let angles = self.point_at(&device).await;
        self.request_report(id, device.revision, request_id, angles)
            .await
    }

    async fn request_report(
        &mut self,
        id: u64,
        revision: u64,
        request_id: u64,
        (yaw, pitch): (f32, f32),
    ) -> AssemblyReport {
        self.send(ClientMessage::Equipment(
            0,
            EquipmentCommand::CheckAssembly {
                request_id,
                id,
                revision,
                yaw,
                pitch,
            },
        ))
        .await;
        self.wait(|m| {
            m.assembly_reply
                .as_ref()
                .is_some_and(|r| r.request_id == request_id)
        })
        .await;
        self.model.lock().await.assembly_reply.clone().unwrap()
    }
}
