use super::*;
use crate::{
    community::{Notice, Receipt, Resident, Tracking},
    frontier::private::TrackingPage,
    vehicle::{Driver, VehicleCargo, VehicleResult, VehicleSnapshot, VehicleTarget},
    Actor3d, Body, CharacterLife, CraftView, DeathCause,
    GameMode::{Sandbox, Survival},
    InventoryEntry, Progression, SurvivalSnapshot, BANDAGE,
};
use exa_model::{
    community::{Faction, Reputation, Stock},
    relief::{Character, Relief, Standing},
};
use rmp_serde::{from_slice, to_vec};

mod encoding;
mod owner;

const ALICE: u32 = 17;
const BOB: u32 = 18;
const LIFE: u32 = 7;
const NOW: u64 = (1 << 53) + 1;
const TARGET: VehicleTarget = VehicleTarget {
    id: 8,
    revision: 11,
};

fn clock(tick: u64) -> WorldClock {
    from_slice(&to_vec(&tick).unwrap()).unwrap()
}

fn actor(id: u32) -> Actor3d {
    Actor3d {
        id,
        kind: 0,
        position: [if id == ALICE { 3. } else { 5. }, 26., 3.],
        yaw: 0.,
        hp: 90,
        max_hp: 100,
    }
}

fn world(id: u32) -> Snapshot3d {
    Snapshot3d {
        survival: Some(Box::new(SurvivalSnapshot {
            life: CharacterLife {
                generation: LIFE,
                died_at: None,
            },
            death_cause: None,
            craft: Some(CraftView {
                progression: Progression::new(LIFE).unwrap(),
                request_id: 0,
                active: None,
                result: None,
            }),
            utility: None,
            needs: Default::default(),
            remains: vec![],
        })),
        seq: 11,
        body: Body {
            position: actor(id).position,
            grounded: true,
            ..Default::default()
        },
        flying: false,
        actors: vec![actor(ALICE), actor(BOB)],
        items: vec![],
        hp: actor(id).hp,
        inventory: Default::default(),
        log: vec![],
        container: None,
        container_error: String::new(),
    }
}

fn car(driver: Option<u32>) -> VehicleSnapshot {
    VehicleSnapshot {
        target: TARGET,
        anchor: [5., 26., 1.],
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100); 5],
        fuel_millijoules: 0,
        driver: driver.map(|player_id| Driver {
            player_id,
            yaw: 0.,
            pitch: 0.,
        }),
    }
}

fn resident() -> Resident {
    Resident {
        id: 0x8280_0800,
        faction: Faction::ValleyAid as u8,
        position: [2., 26., 2.],
        yaw: 0.,
        greeting: false,
    }
}

fn viewer(id: u32) -> Standing {
    Standing {
        owner: Character::new([id as u8; 16], LIFE).unwrap(),
        reputation: Reputation::default(),
    }
}

fn empty() -> FrontierSnapshot {
    FrontierSnapshot {
        tick: NOW + 123,
        clock: clock(NOW),
        scene: PublicScene::default(),
        notices: Notices::new(vec![]).unwrap(),
        private: None,
    }
}

// Project the same settled claim twice. Alice tracks it. Bob sees the
// public claim but has a parked car selected and two unrelated old replies.
fn frame(id: u32) -> FrontierSnapshot {
    let npc = resident();
    let alice = viewer(ALICE).owner;
    let ledger = Relief::new(Stock::new(Faction::ValleyAid), NOW)
        .unwrap()
        .accept(NOW, 1, alice)
        .unwrap();
    let mut view = PrivateSnapshot {
        player_id: id,
        generation: LIFE,
        elapsed_ticks: NOW,
        scores: viewer(id).into(),
        tracking: TrackingPage::default(),
        selection: None,
        receipt: None,
        vehicle_result: None,
    };
    if id == ALICE {
        view.tracking.total = 1;
        view.tracking
            .rows
            .push(Tracking::from_ledger(npc.id, npc.position, ledger, alice).unwrap());
    } else {
        let mut slots = std::array::from_fn(|_| None);
        slots[8] = Some(InventoryEntry {
            item_id: BANDAGE.into(),
            quantity: 2,
            instance: None,
        });
        view.selection = Some(Selection::Vehicle(Box::new(VehicleCargo {
            target: TARGET,
            slots: Some(slots),
        })));
        view.receipt = Some(Receipt {
            player_id: id,
            generation: LIFE,
            request_id: 99,
            id: 0x83ff_ffff,
            success: false,
            message: "closed".into(),
        });
        view.vehicle_result = Some(VehicleResult {
            request_id: 3,
            id: Some(1),
            revision: Some(2),
            success: true,
            message: "done".into(),
        });
    }
    FrontierSnapshot {
        scene: PublicScene::new(vec![car(None)], vec![npc]).unwrap(),
        notices: Notices::new(vec![Notice::from_ledger(npc.id, ledger).unwrap()]).unwrap(),
        private: Some(Box::new(view)),
        ..empty()
    }
}

fn cargo(frame: &mut FrontierSnapshot) -> &mut VehicleCargo {
    match frame.private.as_mut().unwrap().selection.as_mut().unwrap() {
        Selection::Vehicle(cargo) => cargo,
        _ => panic!("expected selected vehicle"),
    }
}

#[test]
fn two_recipients_share_public_bytes_but_cannot_swap_streams() {
    let items = catalog();
    let mut a = frame(ALICE);
    let b = frame(BOB);
    for (id, f) in [(ALICE, &a), (BOB, &b)] {
        let snapshot = world(id);
        f.validate_for(Survival, id, &snapshot, &items).unwrap();
        let bytes = to_vec(&(&snapshot, f)).unwrap();
        let decoded: (Snapshot3d, FrontierSnapshot) = from_slice(&bytes).unwrap();
        assert_eq!(decoded.0, snapshot);
        assert_eq!(&decoded.1, f);
        decoded
            .1
            .validate_for(Survival, id, &decoded.0, &items)
            .unwrap();
        eprintln!(
            "player={id} world={} frontier={} pair={}",
            to_vec(&snapshot).unwrap().len(),
            to_vec(f).unwrap().len(),
            bytes.len()
        );
    }
    assert_eq!(to_vec(&a.scene).unwrap(), to_vec(&b.scene).unwrap());
    assert_eq!(to_vec(&a.notices).unwrap(), to_vec(&b.notices).unwrap());
    assert_ne!(to_vec(&a.private).unwrap(), to_vec(&b.private).unwrap());
    a.private = b.private;
    assert_eq!(
        a.validate_for(Survival, ALICE, &world(ALICE), &items),
        Err(Error::Private(private::Error::Recipient))
    );
}

#[test]
fn full_frames_and_standalone_notices_keep_their_validation_order() {
    let mut f = frame(ALICE);
    let snapshot = world(ALICE);
    let items = catalog();
    let check = |f: &FrontierSnapshot| f.validate_for(Survival, ALICE, &snapshot, &items);
    let notices = |f: &FrontierSnapshot| {
        f.notices
            .validate_for(&f.scene, snapshot.body.position, NOW, f.private.as_deref())
    };

    f.private.as_mut().unwrap().tracking.total = 0;
    let original = std::mem::replace(&mut f.notices, Notices::new(vec![]).unwrap());
    assert_eq!(check(&f), Err(Error::Private(private::Error::Page)));
    assert_eq!(notices(&f), Err(notices::Error::ResidentMismatch));
    f.notices = original;
    assert_eq!(
        notices(&f),
        Err(notices::Error::Private(private::Error::Page))
    );

    f.private.as_mut().unwrap().tracking.total = 1;
    f.private.as_mut().unwrap().tracking.rows[0].position[0] += 0.25;
    assert_eq!(
        check(&f),
        Err(Error::Private(private::Error::ResidentMismatch))
    );
    f.private.as_mut().unwrap().tracking.rows[0].position = resident().position;
    check(&f).unwrap();
    notices(&f).unwrap();
}

#[test]
fn cargo_requires_same_revision_and_login_catalog_even_with_valid_old_replies() {
    let items = catalog();
    let mut f = frame(BOB);
    let check = |f: &FrontierSnapshot| f.validate_for(Survival, BOB, &world(BOB), &items);
    check(&f).unwrap();
    for (id, revision) in [
        (0, TARGET.revision),
        (TARGET.id, VehicleTarget::MAX_REVISION + 1),
    ] {
        cargo(&mut f).target = VehicleTarget { id, revision };
        assert_eq!(
            f.private.as_ref().unwrap().validate(),
            Err(private::Error::Cargo)
        );
        assert_eq!(check(&f), Err(Error::Private(private::Error::Cargo)));
    }
    cargo(&mut f).target = TARGET;
    cargo(&mut f).target.revision -= 1;
    assert_eq!(check(&f), Err(Error::Private(private::Error::Cargo)));
    cargo(&mut f).target = TARGET;
    cargo(&mut f).slots.as_mut().unwrap()[8]
        .as_mut()
        .unwrap()
        .quantity = 3;
    f.private.as_ref().unwrap().validate().unwrap();
    assert_eq!(check(&f), Err(Error::Private(private::Error::Cargo)));
    f.private.as_mut().unwrap().selection = None;
    f.scene = PublicScene::default();
    f.notices = Notices::new(vec![]).unwrap();
    check(&f).unwrap();
}

#[test]
fn only_authoritative_feet_decide_whether_missing_tracking_is_nearby() {
    let mut f = frame(ALICE);
    f.scene = PublicScene::default();
    f.notices = Notices::new(vec![]).unwrap();
    let decoded: FrontierSnapshot = from_slice(&to_vec(&f).unwrap()).unwrap();
    let items = catalog();
    let mut w = world(ALICE);
    assert_eq!(
        decoded.validate_for(Survival, ALICE, &w, &items),
        Err(Error::Notices(notices::Error::ResidentMismatch))
    );
    w.body.position[0] = 64.;
    w.actors[0].position = w.body.position;
    decoded.validate_for(Survival, ALICE, &w, &items).unwrap();
}

// Same registry as the private stream tests, including a two-bandage limit.
fn catalog() -> ItemRegistry {
    use crate::{
        inventory_block, EquipmentKind, ItemDefinition, ItemKind, UseEffect, AIR, BERRIES,
        BLOCK_IDS, CROWBAR, DRINK, FIELD_SUPPLIES, ITEM_STACK_LIMIT, RATION, WATER,
    };
    use exa_model::vehicle::VehiclePart;
    let item = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        kind,
        legacy_name: None,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut items = vec![
        item(FIELD_SUPPLIES, ItemKind::Supply),
        ItemDefinition {
            stack_limit: 2,
            ..item(BANDAGE, ItemKind::Supply)
        },
        ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..item(CROWBAR, ItemKind::Tool)
        },
    ];
    for (index, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = index as u8;
        if !matches!(block, AIR | WATER) && inventory_block(block) == block {
            items.push(item(
                &key.replace("game:", "exa:"),
                ItemKind::Block(key.into()),
            ));
        }
    }
    for kind in EquipmentKind::ALL {
        items.push(item(kind.item_id(), ItemKind::Equipment(kind)));
    }
    for part in VehiclePart::ALL {
        items.push(item(part.item_id(), ItemKind::Supply));
    }
    for id in [RATION, BERRIES, DRINK] {
        items.push(ItemDefinition {
            effect: Some(if id == DRINK {
                UseEffect::Water(1)
            } else {
                UseEffect::Food(1)
            }),
            ..item(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(items).unwrap()
}
