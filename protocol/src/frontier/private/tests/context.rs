use super::*;
use crate::{
    inventory_block,
    vehicle::{Driver, VehicleSnapshot, VehicleTarget},
    EquipmentKind, InventoryEntry, ItemDefinition, ItemInstance, ItemKind, UseEffect, AIR, BANDAGE,
    BERRIES, BLOCK_IDS, CROWBAR, DRINK, FIELD_SUPPLIES, LEGACY_PREFIX, MAX_ITEM_KEY, RATION, WATER,
};
use exa_model::vehicle::VehiclePart;

const TARGET: VehicleTarget = VehicleTarget {
    id: MAX,
    revision: MAX - 1,
};

// Build a real login registry with tighter stack/durability limits. No server assets.
fn catalog() -> ItemRegistry {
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

fn car(driver: Option<u32>) -> VehicleSnapshot {
    VehicleSnapshot {
        target: TARGET,
        anchor: [2., 26., 0.],
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100), Some(100), Some(100), Some(100), Some(0)],
        fuel_millijoules: 0,
        driver: driver.map(|player_id| Driver {
            player_id,
            yaw: 0.,
            pitch: 0.,
        }),
    }
}

fn cargo() -> VehicleCargo {
    let mut slots = std::array::from_fn(|_| None);
    slots[8] = Some(InventoryEntry {
        item_id: CROWBAR.into(),
        quantity: 1,
        instance: Some(ItemInstance {
            uuid: [255; 16],
            durability: 60,
        }),
    });
    VehicleCargo {
        target: TARGET,
        slots: Some(slots),
    }
}

fn selected(cargo: VehicleCargo) -> PrivateSnapshot {
    PrivateSnapshot {
        selection: Some(Selection::Vehicle(Box::new(cargo))),
        ..snapshot(BASE, 0)
    }
}

fn check(s: &PrivateSnapshot, scene: &PublicScene, items: &ItemRegistry) -> Result<(), Error> {
    let bytes = roundtrip(s);
    let decoded: PrivateSnapshot = rmp_serde::from_slice(&bytes).unwrap();
    let result = s.validate_for(PLAYER, LIFE, NOW, scene, items);
    assert_eq!(
        decoded.validate_for(PLAYER, LIFE, NOW, scene, items),
        result
    );
    result
}

fn replies(s: &mut PrivateSnapshot) {
    s.receipt = Some(Receipt {
        player_id: PLAYER,
        generation: LIFE,
        request_id: MAX - 2,
        id: LAST,
        success: false,
        message: "a".repeat(128),
    });
    s.vehicle_result = Some(VehicleResult {
        request_id: MAX - 2,
        id: Some(TARGET.id),
        revision: Some(TARGET.revision - 1),
        success: true,
        message: "b".repeat(128),
    });
}

#[test]
fn independent_receiver_generation_and_calendar_are_required_even_on_empty_pages() {
    let items = catalog();
    let empty = PublicScene::default();
    let s = snapshot(BASE, 0);
    check(&s, &empty, &items).unwrap();
    assert_eq!(
        s.validate_for(PLAYER - 1, LIFE, NOW, &empty, &items),
        Err(Error::Recipient)
    );
    assert_eq!(
        s.validate_for(PLAYER, LIFE - 1, NOW, &empty, &items),
        Err(Error::Recipient)
    );
    assert_eq!(
        s.validate_for(PLAYER, LIFE, NOW + 1, &empty, &items),
        Err(Error::Clock)
    );
}

#[test]
fn distant_tracking_is_allowed_but_public_positions_and_visible_panels_must_match() {
    let items = catalog();
    let empty = PublicScene::default();
    let near = PublicScene::new(vec![], vec![person(BASE)]).unwrap();
    near.validate_for(person(BASE).position, &[]).unwrap();
    let mut s = snapshot(BASE, 16);
    check(&s, &empty, &items).unwrap();
    check(&s, &near, &items).unwrap();
    s.selection = Some(panel(BASE, claim(BASE, me().owner), me()));
    assert_eq!(check(&s, &empty, &items), Err(Error::ResidentMismatch));
    check(&s, &near, &items).unwrap();
    s.tracking.rows[0].position[0] += 0.5;
    assert_eq!(check(&s, &near, &items), Err(Error::ResidentMismatch));
    s.selection = None;
    assert_eq!(check(&s, &near, &items), Err(Error::ResidentMismatch));
}

#[test]
fn both_late_replies_survive_revocation_missing_targets_revision_changes_and_driving() {
    let items = catalog();
    let mut s = selected(cargo());
    replies(&mut s);
    let parked = PublicScene::new(vec![car(None)], vec![]).unwrap();
    check(&s, &parked, &items).unwrap();
    let mut driven = car(Some(PLAYER));
    driven.target.id -= 1;
    let driving = PublicScene::new(vec![driven, car(None)], vec![person(BASE)]).unwrap();
    assert_eq!(check(&s, &driving, &items), Err(Error::Driving));
    s.selection = Some(panel(
        BASE,
        claim(BASE, Character::new([7; 16], 1).unwrap()),
        me(),
    ));
    assert_eq!(check(&s, &driving, &items), Err(Error::Driving));
    s.selection = None;
    check(&s, &driving, &items).unwrap();
    check(&s, &PublicScene::default(), &items).unwrap();
    s.vehicle_result.as_mut().unwrap().request_id = 1;
    s.vehicle_result.as_mut().unwrap().revision = None;
    check(&s, &PublicScene::default(), &items).unwrap();
}

#[test]
fn vehicle_selection_needs_the_exact_parked_unoccupied_row_and_preserves_broken_boxes() {
    let items = catalog();
    let view = |car| PublicScene::new(vec![car], vec![]).unwrap();
    let s = selected(cargo());
    check(&s, &view(car(None)), &items).unwrap();
    assert_eq!(
        check(&s, &PublicScene::default(), &items),
        Err(Error::Cargo)
    );
    let mut stale = car(None);
    stale.target.revision += 1;
    let mut absent = car(None);
    absent.durability[4] = None;
    let mut moving = car(Some(2));
    moving.speed_mm_s = 100;
    moving.fuel_millijoules = 1_000_000;
    for bad in [stale, absent, car(Some(2)), moving] {
        assert_eq!(check(&s, &view(bad), &items), Err(Error::Cargo));
    }
    let no_box = selected(VehicleCargo {
        target: TARGET,
        slots: None,
    });
    check(&no_box, &view(absent), &items).unwrap();
    assert_eq!(check(&no_box, &view(car(None)), &items), Err(Error::Cargo));
    let unselected = snapshot(BASE, 0);
    check(&unselected, &view(car(None)), &items).unwrap();
    assert_ne!(roundtrip(&no_box), roundtrip(&unselected));
}

#[test]
fn item_specific_limits_are_checked_against_the_login_catalog() {
    let items = catalog();
    let parked = PublicScene::new(vec![car(None)], vec![]).unwrap();
    let tool = ItemInstance {
        uuid: [42; 16],
        durability: 61,
    };
    for (key, quantity, instance) in [
        (BANDAGE, 3, None),
        (CROWBAR, 1, None),
        (BANDAGE, 1, Some(tool)),
        (CROWBAR, 1, Some(tool)),
    ] {
        let mut c = cargo();
        c.slots.as_mut().unwrap()[0] = Some(InventoryEntry {
            item_id: key.into(),
            quantity,
            instance,
        });
        assert_eq!(check(&selected(c), &parked, &items), Err(Error::Cargo));
    }
}

#[test]
fn target_stack_and_instance_shape_fail_without_external_information() {
    for bad in [0, MAX + 1] {
        for target in [
            VehicleTarget { id: bad, ..TARGET },
            VehicleTarget {
                revision: bad,
                ..TARGET
            },
        ] {
            reject(&selected(VehicleCargo { target, ..cargo() }), Error::Cargo);
        }
    }
    let tool = ItemInstance {
        uuid: [42; 16],
        durability: 1,
    };
    for (quantity, instance) in [
        (0, None),
        (ITEM_STACK_LIMIT + 1, None),
        (2, Some(tool)),
        (
            1,
            Some(ItemInstance {
                uuid: [0; 16],
                ..tool
            }),
        ),
        (
            1,
            Some(ItemInstance {
                durability: 0,
                ..tool
            }),
        ),
        (
            1,
            Some(ItemInstance {
                uuid: [255; 16],
                ..tool
            }),
        ),
    ] {
        let mut c = cargo();
        c.slots.as_mut().unwrap()[0] = Some(InventoryEntry {
            item_id: CROWBAR.into(),
            quantity,
            instance,
        });
        reject(&selected(c), Error::Cargo);
    }
}

#[test]
fn malformed_cargo_cannot_be_hidden_in_a_private_selection() {
    #[derive(Serialize)]
    enum RawSelection {
        Vehicle((VehicleTarget, Vec<Option<InventoryEntry>>)),
    }
    let s = snapshot(BASE, 0);
    let invalid = InventoryEntry {
        item_id: "exa:vehicle/unknown".into(),
        quantity: 1,
        instance: None,
    };
    let mut bad = cargo();
    bad.slots.as_mut().unwrap()[0] = Some(invalid.clone());
    assert!(rmp_serde::to_vec(&selected(bad)).is_err());
    for slots in [vec![None; 8], vec![Some(invalid); 9], vec![None; 10]] {
        let raw = rmp_serde::to_vec(&(
            PLAYER,
            LIFE,
            NOW,
            s.scores,
            (0, None::<u32>, 0, &s.tracking.rows, None::<u32>),
            Some(RawSelection::Vehicle((TARGET, slots))),
            &s.receipt,
            &s.vehicle_result,
        ))
        .unwrap();
        assert!(rmp_serde::from_slice::<PrivateSnapshot>(&raw).is_err());
    }
}

#[test]
fn compact_messagepack_sizes_for_two_private_samples_only() {
    let items = catalog();
    let mut s = snapshot(BASE, 16);
    s.tracking.request_id = MAX;
    s.tracking.after = Some(BASE - 1);
    s.tracking.next_after = Some(BASE + 15);
    s.tracking.total = MAX_TRACKING_TOTAL;
    let unselected = roundtrip(&s).len();
    replies(&mut s);
    let receipt = rmp_serde::to_vec(s.receipt.as_ref().unwrap())
        .unwrap()
        .len();
    let result = rmp_serde::to_vec(s.vehicle_result.as_ref().unwrap())
        .unwrap()
        .len();
    let rows = rmp_serde::to_vec(&s.tracking.rows).unwrap().len();
    println!("16 rows={rows}, unselected without receipts={unselected}, community receipt={receipt}, vehicle result={result}");
    let key = format!(
        "{LEGACY_PREFIX}{}",
        "x".repeat(MAX_ITEM_KEY - LEGACY_PREFIX.len())
    );
    let c = VehicleCargo {
        target: TARGET,
        slots: Some(std::array::from_fn(|_| {
            Some(InventoryEntry {
                item_id: key.clone(),
                quantity: ITEM_STACK_LIMIT,
                instance: None,
            })
        })),
    };
    let nearby = || (BASE..=BASE + 3).map(person).collect();
    for (label, selection, scene) in [
        (
            "cargo",
            Selection::Vehicle(Box::new(c)),
            PublicScene::new(vec![car(None)], nearby()).unwrap(),
        ),
        (
            "resident",
            panel(BASE, claim(BASE, me().owner), me()),
            PublicScene::new(vec![], nearby()).unwrap(),
        ),
    ] {
        let payload = match &selection {
            Selection::Vehicle(cargo) => rmp_serde::to_vec(cargo).unwrap(),
            Selection::Resident(panel) => rmp_serde::to_vec(panel).unwrap(),
        };
        let tagged = rmp_serde::to_vec(&selection).unwrap().len();
        println!(
            "{label} payload={}, tagged selection={tagged}",
            payload.len()
        );
        s.selection = Some(selection);
        scene.validate_for(person(BASE).position, &[]).unwrap();
        check(&s, &scene, &items).unwrap();
        let bytes = roundtrip(&s);
        // Replace three one-byte nil fields in the unselected sample.
        assert_eq!(bytes.len(), unselected - 3 + receipt + result + tagged);
        println!(
            "private snapshot only: 16 tracking rows + {label} + both receipts = {} bytes",
            bytes.len()
        );
        assert!(bytes.len() < 4096);
    }
}
