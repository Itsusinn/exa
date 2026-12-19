use super::GameBridge;
use godot::prelude::*;

#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn container_target(&self, yaw: f32, pitch: f32) -> VarDictionary {
        let m = &self.session.model;
        if self.session.demo() || !m.ready {
            return VarDictionary::new();
        }
        self.session.container_target(yaw, pitch).map_or_else(
            VarDictionary::new,
            |p| vdict! { "position" => Vector3i::new(p[0],p[1],p[2]) },
        )
    }

    #[func]
    fn open_container(&mut self, position: Vector3i) {
        self.session
            .container(exa_protocol::ContainerCommand::Open {
                position: [position.x, position.y, position.z],
            });
    }

    #[func]
    fn close_container(&mut self) {
        self.session
            .container(exa_protocol::ContainerCommand::Close);
    }

    #[func]
    fn transfer_container(&mut self, request: VarDictionary) {
        let get = |key: &str| request.get(key).and_then(|v| v.try_to::<i64>().ok());
        let Some(position) = request
            .get("position")
            .and_then(|v| v.try_to::<Vector3i>().ok())
        else {
            return;
        };
        let (Some(revision), Some(inventory_revision), Some(slot), Some(quantity)) = (
            get("revision"),
            get("inventory_revision"),
            get("slot"),
            get("quantity"),
        ) else {
            return;
        };
        let (Ok(revision), Ok(inventory_revision), Ok(slot), Ok(quantity)) = (
            u64::try_from(revision),
            u64::try_from(inventory_revision),
            u8::try_from(slot),
            u32::try_from(quantity),
        ) else {
            return;
        };
        let target = match get("target") {
            Some(-1) | None => None,
            Some(i) => {
                let Ok(i) = u8::try_from(i) else {
                    return;
                };
                Some(i)
            }
        };
        let Some(deposit) = request.get("deposit").and_then(|v| v.try_to::<bool>().ok()) else {
            return;
        };
        self.session
            .container(exa_protocol::ContainerCommand::Transfer {
                position: [position.x, position.y, position.z],
                revision,
                inventory_revision,
                slot,
                target,
                quantity,
                deposit,
            });
    }

    #[func]
    fn select_hotbar(&mut self, slot: i64) {
        if let Ok(slot) = u8::try_from(slot) {
            self.session
                .inventory(exa_protocol::InventoryCommand::Select { slot });
        }
    }

    #[func]
    fn move_inventory(&mut self, revision: i64, from: i64, to: i64, quantity: i64) {
        if let (Ok(revision), Ok(from), Ok(to), Ok(quantity)) = (
            u64::try_from(revision),
            u8::try_from(from),
            u8::try_from(to),
            u32::try_from(quantity),
        ) {
            self.session
                .inventory(exa_protocol::InventoryCommand::Move {
                    revision,
                    from,
                    to,
                    quantity,
                });
        }
    }

    #[func]
    fn quick_move_inventory(&mut self, revision: i64, slot: i64) {
        if let (Ok(revision), Ok(slot)) = (u64::try_from(revision), u8::try_from(slot)) {
            self.session
                .inventory(exa_protocol::InventoryCommand::QuickMove { revision, slot });
        }
    }
}
