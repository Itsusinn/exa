//! Only mined blocks and an emptied, recovered toolbox are fixtures.
use super::*;
use exa_model::vehicle::{ServiceContext, VehicleAssembly, VehiclePart, VehicleSlot, CARGO_SLOTS};

const IRON: &str = "exa:iron_ore";
const COPPER: &str = "exa:copper_ore";
const COAL: &str = "exa:coal_ore";
const TOOLBOX: &str = "exa:furniture/toolbox";
const ENGINE: &str = "exa:vehicle_engine";
const PARKED: ServiceContext = ServiceContext {
    occupied: false,
    moving: false,
    cargo_nonempty: false,
};

#[test]
fn no_profession_reaches_pedals_before_salvage_then_power_and_cargo() {
    use VehiclePart::*;
    let table = recipes::practice_table().unwrap();
    let mut progress = Progression::new(1).unwrap();
    let mut next_uuid = 0;
    let mut inventory = bag(&[(WOOD, 3), (STONE, 2), (IRON, 7)]);
    // Independent expected inventory deltas, remaining hammer life and actual ticks.
    type Step = (&'static str, &'static [(&'static str, i64)], u32, u16);
    const BOARDS: Step = ("exa:plank_from_oak_log", &[(WOOD, -1), (PLANK, 4)], 0, 60);
    const AXLE: Step = (
        "exa:vehicle_axle",
        &[(IRON, -2), (PLANK, -1), (Axle.item_id(), 1)],
        35,
        120,
    );
    const ROUTE: [Step; 11] = [
        BOARDS,
        BOARDS,
        BOARDS,
        (
            "exa:craft_stone_hammer",
            &[(STONE, -2), (PLANK, -1), (HAMMER, 1)],
            40,
            120,
        ),
        (
            "exa:vehicle_frame",
            &[(IRON, -2), (PLANK, -4), (Frame.item_id(), 1)],
            37,
            180,
        ),
        AXLE,
        (AXLE.0, AXLE.1, 33, AXLE.3),
        (
            "exa:vehicle_seat",
            &[(IRON, -1), (PLANK, -3), (Seat.item_id(), 1)],
            31,
            120,
        ),
        (
            "exa:dismantle_toolbox",
            &[(TOOLBOX, -1), (PLANK, 2), (SCRAP, 2)],
            29,
            81,
        ),
        (
            ENGINE,
            &[(IRON, -2), (COPPER, -1), (SCRAP, -2), (Engine.item_id(), 1)],
            25,
            216,
        ),
        (
            "exa:vehicle_cargo_box",
            &[(IRON, -1), (PLANK, -4), (CargoBox.item_id(), 1)],
            23,
            135,
        ),
    ];
    let mut assembly = VehicleAssembly::default();
    for (id, changes, durability, ticks) in ROUTE {
        let target = (id == "exa:dismantle_toolbox").then(|| slot(&inventory, TOOLBOX));
        let skill = if id == BOARDS.0 {
            Skill::Carpentry
        } else {
            Skill::Mechanics
        };
        let xp = progress.experience(skill);
        let rule = table.get(id).unwrap().1;
        assert_eq!(rule.skill(), skill);
        assert_eq!(rule.minimum_level(), u8::from(id == ENGINE));
        assert_eq!(rule.success_experience(), 2);
        let (next, duration) =
            action(table, &inventory, &mut progress, id, target, &mut next_uuid).unwrap();
        let expected = changes
            .iter()
            .map(|&(item, units)| (item.to_owned(), units))
            .collect();
        assert_eq!(delta(&counts(&inventory), &counts(&next)), expected, "{id}");
        assert_eq!(next.revision, inventory.revision + 1);
        assert_eq!(duration, ticks, "{id}");
        assert_eq!(progress.experience(skill), xp + 2);
        assert_eq!(next_uuid, u8::from(durability != 0));
        if durability != 0 {
            assert_eq!(instance(&next, HAMMER, [1; 16]).durability, durability);
        }
        inventory = next;
        if id == "exa:vehicle_seat" {
            assert_eq!(progress.experience(Skill::Mechanics), 10);
            assert_eq!(count(&inventory, Frame.item_id()), 1);
            assert_eq!(count(&inventory, Axle.item_id()), 2);
            assert_eq!(count(&inventory, Seat.item_id()), 1);
            for mount in [
                VehicleSlot::FrontAxle,
                VehicleSlot::RearAxle,
                VehicleSlot::Seat,
            ] {
                assembly.install(PARKED, mount, mount.part()).unwrap();
            }
            assembly.check_pedal().unwrap();
            assert!(assembly.check_boost().is_err());
            assert_eq!(assembly.cargo_slots(), 0);
            // Extra raw supplies for the optional stages, including fuel.
            for (item, quantity) in [(IRON, 3), (COPPER, 1), (TOOLBOX, 1), (COAL, 1)] {
                *inventory.slots.iter_mut().find(|s| s.is_none()).unwrap() =
                    Some(stack(item, quantity));
            }
            inventory.revision += 1;
        }
    }
    assert_eq!(progress.profession(), None);
    assert_eq!(progress.experience(Skill::Carpentry), 6);
    assert_eq!(progress.experience(Skill::Mechanics), 16);
    let mut expected = bag(&[
        (Frame.item_id(), 1),
        (Axle.item_id(), 2),
        (Seat.item_id(), 1),
        (Engine.item_id(), 1),
        (CargoBox.item_id(), 1),
        (COAL, 1),
    ]);
    insert_tool(&mut expected, 6, HAMMER, [1; 16], 23);
    assert_eq!(counts(&inventory), counts(&expected));
    for part in VehiclePart::ALL {
        let entry = inventory.slots[slot(&inventory, part.item_id()) as usize]
            .as_ref()
            .unwrap();
        assert_eq!(
            entry,
            &stack(part.item_id(), if part == Axle { 2 } else { 1 })
        );
    }
    // Model-only compatibility check, not an inventory-to-world transaction.
    assembly
        .install(PARKED, VehicleSlot::Engine, Engine)
        .unwrap();
    assembly
        .install(PARKED, VehicleSlot::CargoBox, CargoBox)
        .unwrap();
    assembly.load_one(PARKED, COAL).unwrap();
    assembly.check_boost().unwrap();
    assembly.check_deposit().unwrap();
    assert_eq!(assembly.cargo_slots(), CARGO_SLOTS);
}

#[test]
fn engine_settlement_rechecks_skill_scrap_wear_capacity_and_revision() {
    let items = registry().unwrap();
    let table = recipes::practice_table().unwrap();
    let novice = Progression::new(1).unwrap();
    let mut trained = novice.clone();
    assert!(trained.practice(Skill::Mechanics, 10));
    let mut inventory = bag(&[(IRON, 3), (COPPER, 2), (SCRAP, 3)]);
    insert_tool(&mut inventory, 3, HAMMER, [1; 16], 5);
    let request = RecipeRequest {
        recipe_id: ENGINE,
        expected_revision: inventory.revision,
        target_slot: None,
    };
    let preview = request
        .preflight_practice(1, items, table, &inventory, &trained)
        .unwrap();
    assert_eq!(
        (preview.duration_ticks, preview.new_tool_uuid_count),
        (216, 0)
    );
    let mut missing = inventory.clone();
    missing.slots[2] = Some(stack(SCRAP, 1));
    let mut worn = inventory.clone();
    insert_tool(&mut worn, 3, HAMMER, [1; 16], 3);
    let mut full = inventory.clone();
    full.slots[4..].fill(Some(stack(STONE, 64)));
    let mut stale = inventory.clone();
    stale.revision += 1;
    for (bag, state, reason) in [
        (
            &inventory,
            &novice,
            PracticeError::SkillLocked {
                skill: Skill::Mechanics,
                required_level: 1,
                current_level: 0,
            },
        ),
        (
            &missing,
            &trained,
            PracticeError::Craft(CraftError::MissingMaterial),
        ),
        (
            &worn,
            &trained,
            PracticeError::Craft(CraftError::MissingTool),
        ),
        (&full, &trained, PracticeError::Craft(CraftError::NoSpace)),
        (
            &stale,
            &trained,
            PracticeError::Craft(CraftError::RevisionMismatch),
        ),
    ] {
        let before = (bag.clone(), state.clone());
        assert_eq!(
            request.preflight_practice(1, items, table, bag, state),
            Err(reason)
        );
        assert_eq!(
            request.settle_practice(1, items, table, bag, state, &[]),
            Err(reason)
        );
        assert_eq!((bag, state), (&before.0, &before.1));
    }
}
