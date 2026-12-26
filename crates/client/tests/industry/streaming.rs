//! Cross-column equipment identity, inventory rollback and streaming.
use super::{
    checkpoint::{self, facts},
    geometry::{aim, construction_pad},
    peer::start_pair,
};
use exa_protocol::*;
use std::time::Duration;

pub(super) async fn scenario() {
    tokio::time::timeout(Duration::from_secs(45), async {
        let world = construction_pad(-10..10, 10..26, 92);
        let (manager, server, mut first, mut second) = start_pair(world, [81, 82]).await;
        first.teleport([-3.0, 81.0, 16.5]).await;
        second.teleport([-3.0, 81.0, 20.5]).await;
        first.kit(TANK_ITEM).await;
        first.place(EquipmentKind::Tank, 0, [-1, 80, 16]).await;
        first.wait_for_devices(1).await;
        second.wait_for_devices(1).await;
        let tank = first.device_of_kind(EquipmentKind::Tank).await;
        assert_eq!(tank.origin, [-1, 81, 16]);
        assert_eq!(
            facts(&second.model.lock().await.terrain.equipment[&tank.id]),
            facts(&tank)
        );
        assert!(exa_simulation::equipment::occupied_cells(&tank)
            .iter()
            .any(|p| p[0] == -1));
        assert!(exa_simulation::equipment::occupied_cells(&tank)
            .iter()
            .any(|p| p[0] == 0));
        assert_eq!(
            first
                .model
                .lock()
                .await
                .inventory
                .iter()
                .find(|i| i.item_id == TANK_ITEM)
                .unwrap()
                .quantity,
            1
        );

        tokio::time::sleep(Duration::from_millis(250)).await;
        first.place(EquipmentKind::Pipe, 2, [-2, 80, 18]).await;
        first.wait_for_devices(2).await;
        second.wait_for_devices(2).await;
        let pipe = first.device_of_kind(EquipmentKind::Pipe).await;
        assert_eq!(pipe.axis, 2);

        // A stale equipment edit must preserve both the device and its returned item.
        tokio::time::sleep(Duration::from_millis(250)).await;
        let m = first.model.lock().await;
        let before = m.inventory.clone();
        let (yaw, pitch) = aim(m.body.position, [0.0, 82.5, 17.0]);
        drop(m);
        let remove = |revision| {
            ClientMessage::Equipment(
                0,
                EquipmentCommand::Remove {
                    id: tank.id,
                    revision,
                    yaw,
                    pitch,
                    inventory_revision: before.revision,
                },
            )
        };
        first.send(remove(tank.revision + 1)).await;
        first.wait(|m| !m.container_error.is_empty()).await;
        assert_eq!(first.model.lock().await.inventory, before);
        assert_eq!(manager.lock().await.terrain.equipment.len(), 2);

        let restored =
            checkpoint::round_trip(&*manager.lock().await, None, checkpoint::Scenario::Single);
        assert_eq!(facts(&restored.terrain.equipment[&tank.id]), facts(&tank));
        assert_eq!(facts(&restored.terrain.equipment[&pipe.id]), facts(&pipe));
        assert!(restored.terrain.has_column([-1, 1]) && restored.terrain.has_column([0, 1]));

        // Streaming leaves a cross-column instance present until all its columns leave.
        second.chat("/fly on").await;
        second.wait(|m| m.flying).await;
        second.teleport([200.5, 110.0, 200.5]).await;
        second.wait(|m| m.terrain.equipment.is_empty()).await;
        second.teleport([-3.0, 81.0, 20.5]).await;
        second.wait_for_devices(2).await;
        assert_eq!(
            facts(&second.model.lock().await.terrain.equipment[&tank.id]),
            facts(&tank)
        );

        first.send(remove(tank.revision)).await;
        first
            .wait(|m| !m.terrain.equipment.contains_key(&tank.id))
            .await;
        second
            .wait(|m| !m.terrain.equipment.contains_key(&tank.id))
            .await;
        assert_eq!(
            first
                .model
                .lock()
                .await
                .inventory
                .iter()
                .find(|i| i.item_id == TANK_ITEM)
                .unwrap()
                .quantity,
            2
        );
        assert_eq!(manager.lock().await.terrain.equipment.len(), 1);
        drop(first);
        drop(second);
        server.shutdown().await;
    })
    .await
    .expect("industrial multiplayer scenario timed out");
}
