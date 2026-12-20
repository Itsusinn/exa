//! Synthetic survival projection. The parent's layers, dense actors and
//! simultaneous claims do not demonstrate a reachable terrain or history.

use super::{FrontierSnapshot, ServerMessage, Snapshot3d};
use crate::{
    community::{Notice, Receipt, Tracking},
    frontier::{
        notices::Notices,
        private::{PrivateSnapshot, Selection, TrackingPage},
        PublicScene,
    },
    vehicle::{VehicleCargo, VehicleResult},
    Body, CraftResult, CraftStatus, CraftView, InventoryEntry, ItemInstance, LogEntry, Progression,
    RemainsView, UtilityResult, BANDAGE, CROWBAR,
};
use exa_model::{
    community::{Faction, Reputation, Stock},
    relief::{Character, Relief, Standing},
};
use rmp_serde::{from_slice, to_vec};

const NOW: u64 = (1 << 53) + 1;
const TICK: u64 = NOW + 123;

#[derive(Clone, Copy, Debug)]
pub(super) enum View {
    Driving,
    Cargo,
}

fn fill_owner(world: &mut Snapshot3d) {
    let owner = world.survival.as_mut().unwrap();
    owner.craft = Some(CraftView {
        progression: Progression::new(owner.life.generation).unwrap(),
        active: None,
        request_id: 21,
        result: Some(CraftResult {
            request_id: 21,
            status: CraftStatus::Rejected,
            message: "材料不足。".into(),
        }),
    });
    owner.utility = Some(UtilityResult {
        request_id: 7,
        id: 8,
        success: false,
        message: "设备已变更。".into(),
    });
    owner.needs.food = 8500;
    owner.needs.water = 9000;
    owner.needs.thermal.temperature = 3680;
    owner.needs.request_id = 5;
    owner.needs.feedback = "已饮水。".into();
    // Within 16 m but away from the pickup point. No access assertion.
    owner.remains = (0..32)
        .map(|i| RemainsView {
            id: NOW + i,
            position: [5. + (i % 8) as f32, 32., 5. + (i / 8) as f32],
            stacks: 1,
            reachable: false,
        })
        .collect();
    world.inventory.revision = 12;
    world.inventory.slots[0] = Some(InventoryEntry {
        item_id: BANDAGE.into(),
        quantity: 12,
        instance: None,
    });
    // Eight public and four private log slots share this one ordered list.
    world.log = (0..12)
        .map(|i| LogEntry {
            text: format!("补给记录 {i}"),
            color: 0xffff_ffff,
            turn: TICK - 11 + i,
        })
        .collect();
}

fn project(
    scene: PublicScene,
    me: Standing,
    player_id: u32,
    selection: Option<Selection>,
) -> FrontierSnapshot {
    let mut notices = Vec::new();
    let mut rows = Vec::new();
    for (i, npc) in scene.residents().iter().enumerate() {
        let faction = Faction::from_id(npc.faction).unwrap();
        let mut ledger = Relief::new(Stock::new(faction), NOW).unwrap();
        if i < 16 {
            ledger = ledger.accept(NOW, 1, me.owner).unwrap();
            rows.push(Tracking::from_ledger(npc.id, npc.position, ledger, me.owner).unwrap());
        }
        notices.push(Notice::from_ledger(npc.id, ledger).unwrap());
    }
    let generation = me.owner.generation();
    let private = PrivateSnapshot {
        player_id,
        generation,
        elapsed_ticks: NOW,
        scores: me.into(),
        tracking: TrackingPage {
            total: 16,
            rows,
            ..Default::default()
        },
        selection,
        // Two independent replies from this life, unrelated to the selection.
        receipt: Some(Receipt {
            player_id,
            generation,
            request_id: 99,
            id: 0x83ff_ffff,
            success: false,
            message: "委托已关闭。".into(),
        }),
        vehicle_result: Some(VehicleResult {
            request_id: 3,
            id: Some(1),
            revision: Some(2),
            success: true,
            message: "操作成功。".into(),
        }),
    };
    FrontierSnapshot {
        tick: TICK,
        clock: from_slice(&to_vec(&NOW).unwrap()).unwrap(),
        scene,
        notices: Notices::new(notices).unwrap(),
        private: Some(Box::new(private)),
    }
}

pub(super) fn recipient(view: View) -> (u32, ServerMessage, FrontierSnapshot) {
    let (mut scene, mut world) = super::sample();
    fill_owner(&mut world);
    let me = Standing {
        owner: Character::new([0xa7; 16], world.survival.as_ref().unwrap().life.generation)
            .unwrap(),
        reputation: Reputation::default(),
    };
    let actor = &mut world.actors[0];
    let car = scene.vehicles()[0];
    assert_eq!(car.driver.unwrap().player_id, actor.id);
    let [x, y, z] = car.anchor;
    let selection = match view {
        View::Driving => {
            // VehiclePose::driver_feet, forward and server/voxel/driving.rs.
            // The protocol crate cannot depend on simulation.
            assert_eq!(actor.position, [x, y + 0.3, z]);
            assert_eq!(actor.yaw, car.driver.unwrap().yaw);
            world.body = Body {
                position: actor.position,
                velocity: [car.yaw.sin(), 0., -car.yaw.cos()]
                    .map(|v| v * car.speed_mm_s as f32 / 1000.),
                grounded: false,
            };
            None
        }
        View::Cargo => {
            // Park the first car square to the grid. Stand beside it facing
            // -X, inside the same home column. Access rays require a world.
            let mut cars = scene.vehicles().to_vec();
            cars[0].driver = None;
            cars[0].speed_mm_s = 0;
            cars[0].yaw = 0.;
            scene = PublicScene::new(cars, scene.residents().to_vec()).unwrap();
            actor.position = [x + 1.2, y, z];
            actor.yaw = -std::f32::consts::FRAC_PI_2;
            world.body = Body {
                position: actor.position,
                velocity: [0.; 3],
                grounded: true,
            };
            let slots = std::array::from_fn(|i| {
                Some(InventoryEntry {
                    item_id: CROWBAR.into(),
                    quantity: 1,
                    instance: Some(ItemInstance {
                        uuid: [0x80 + i as u8; 16],
                        durability: 53,
                    }),
                })
            });
            Some(Selection::Vehicle(Box::new(VehicleCargo {
                target: car.target,
                slots: Some(slots),
            })))
        }
    };
    let id = actor.id;
    let frame = project(scene, me, id, selection);
    assert!(world.items.is_empty());
    assert!(!world.inventory.is_empty());
    assert_eq!(world.log.len(), 12);
    let owner = world.survival.as_ref().unwrap();
    assert_eq!(owner.remains.len(), 32);
    assert!(owner.craft.is_some() && owner.utility.is_some());
    assert_eq!(frame.scene.vehicles().len(), 4096);
    assert_eq!(frame.scene.residents().len(), 98);
    for faction in Faction::ALL {
        assert_eq!(
            frame
                .scene
                .residents()
                .iter()
                .filter(|npc| npc.faction == faction as u8)
                .count(),
            49
        );
    }
    assert_eq!(frame.notices.rows().len(), 98);
    assert_eq!(world.actors.iter().filter(|a| a.kind == 0).count(), 16);
    assert_eq!(world.actors.iter().filter(|a| a.kind == 1).count(), 9902);
    let private = frame.private.as_ref().unwrap();
    assert_eq!(private.tracking.rows.len(), 16);
    assert!(private.receipt.is_some() && private.vehicle_result.is_some());
    let drivers = frame
        .scene
        .vehicles()
        .iter()
        .filter(|v| v.driver.is_some())
        .count();
    match (&private.selection, view) {
        (None, View::Driving) => assert_eq!(drivers, 16),
        (Some(Selection::Vehicle(cargo)), View::Cargo) => {
            assert_eq!(drivers, 15);
            assert_eq!(cargo.slots.as_ref().unwrap().iter().flatten().count(), 9);
        }
        _ => panic!("unexpected recipient selection"),
    }
    (id, ServerMessage::World3d(world), frame)
}
