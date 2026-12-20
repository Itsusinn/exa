//! The raw blocks and a recovered, emptied toolbox are fixtures. All processing
//! from there uses the embedded catalog and the shared practice transactions.
use super::*;
use exa_model::{item::ItemKind, utility::fuel_millijoules, EquipmentKind};
use exa_protocol::ServerMessage;

const IRON: &str = "exa:iron_ore";
const COPPER: &str = "exa:copper_ore";
const COAL: &str = "exa:coal_ore";
const TOOLBOX: &str = "exa:furniture/toolbox";
const GENERATOR: &str = "exa:utility_generator";

#[test]
fn utility_recipes_fit_the_login_frame_and_preserve_the_r5_prefix() {
    let table = recipes::practice_table().unwrap();
    let message = ServerMessage::RecipeCatalog(table.into());
    let bytes = rmp_serde::to_vec(&message).unwrap();
    println!("RecipeCatalog message bytes={}", bytes.len());
    assert!(bytes.len() < 1_048_576);
    assert!(exa_codec::frame::encode(&bytes).is_some());
    let decoded = rmp_serde::from_slice::<ServerMessage>(&bytes).unwrap();
    assert_eq!(message, decoded);
    let ServerMessage::RecipeCatalog(rows) = decoded else {
        unreachable!()
    };
    assert_eq!((rows.definitions.len(), rows.practice.len()), (38, 38));
    for (index, (definition, practice)) in rows.definitions.iter().zip(&rows.practice).enumerate() {
        assert_eq!(definition.id, practice.recipe_id);
        assert_eq!(
            definition.id.starts_with("exa:utility_"),
            (25..33).contains(&index)
        );
        assert_eq!(definition.id.starts_with("exa:vehicle_"), index >= 33);
    }
    assert_eq!(
        RecipePracticeTable::new(registry().unwrap(), rows.definitions, rows.practice).unwrap(),
        *table
    );
}

#[test]
fn no_profession_builds_a_two_tank_kit_from_raw_blocks_and_one_toolbox() {
    use EquipmentKind::*;
    let table = recipes::practice_table().unwrap();
    let mut progress = Progression::new(1).unwrap();
    let mut next_uuid = 0;
    // Three logs go into construction. Reserve one extra log and one coal
    // for operation; the recipes do not generate either fuel or drinking water.
    let mut inventory = bag(&[
        (WOOD, 4),
        (STONE, 4),
        (IRON, 12),
        (COPPER, 4),
        (TOOLBOX, 1),
        (COAL, 1),
    ]);
    for (index, id) in [
        "exa:plank_from_oak_log",
        "exa:plank_from_oak_log",
        "exa:plank_from_oak_log",
        "exa:craft_stone_hammer",
        "exa:dismantle_toolbox",
    ]
    .into_iter()
    .enumerate()
    {
        let target = (id == "exa:dismantle_toolbox").then(|| slot(&inventory, TOOLBOX));
        inventory = action(table, &inventory, &mut progress, id, target, &mut next_uuid)
            .unwrap()
            .0;
        assert_eq!(inventory.revision, index as u64 + 1);
    }
    assert_eq!(next_uuid, 1);
    assert_eq!(instance(&inventory, HAMMER, [1; 16]).durability, 38);
    assert_eq!(count(&inventory, PLANK), 13);
    assert_eq!(count(&inventory, SCRAP), 2);
    assert_eq!(progress.experience(Skill::Mechanics), 4);

    // Independent per-batch budget. The second tank and cable batch use
    // the same recipe, with one award and one revision per batch.
    type Batch<'a> = (
        &'a str,
        EquipmentKind,
        u32,
        &'a [(&'a str, u32)],
        u32,
        u8,
        u16,
    );
    let tank: Batch = (
        "exa:utility_tank",
        Tank,
        1,
        &[(IRON, 2), (PLANK, 4)],
        3,
        0,
        180,
    );
    let cable: Batch = ("exa:utility_cable", Cable, 12, &[(COPPER, 1)], 1, 0, 90);
    let steps: [Batch; 10] = [
        tank,
        tank,
        ("exa:utility_pipe", Pipe, 8, &[(IRON, 2)], 2, 0, 120),
        (
            "exa:utility_valve",
            Valve,
            1,
            &[(IRON, 1), (PLANK, 1)],
            2,
            0,
            90,
        ),
        cable,
        cable,
        (
            "exa:utility_pump",
            Pump,
            1,
            &[(IRON, 1), (COPPER, 1), (SCRAP, 1)],
            3,
            1,
            180,
        ),
        (
            GENERATOR,
            Generator,
            1,
            &[(IRON, 2), (COPPER, 1), (PLANK, 2), (SCRAP, 1)],
            4,
            1,
            240,
        ),
        (
            "exa:utility_intake",
            WaterIntake,
            1,
            &[(IRON, 1), (PLANK, 2)],
            3,
            1,
            150,
        ),
        (
            "exa:utility_purifier",
            WaterPurifier,
            1,
            &[(IRON, 1), (STONE, 2)],
            3,
            1,
            180,
        ),
    ];
    for (id, kind, quantity, costs, wear, level, ticks) in steps {
        let output = kind.item_id();
        assert_eq!(
            registry().unwrap().get(output).unwrap().kind,
            ItemKind::Equipment(kind)
        );
        let rule = table.get(id).unwrap().1;
        assert_eq!(rule.skill(), Skill::Mechanics);
        assert_eq!(rule.minimum_level(), level);
        assert_eq!(rule.base_duration_ticks(), ticks);
        let xp = progress.experience(Skill::Mechanics);
        let durability = instance(&inventory, HAMMER, [1; 16]).durability;
        let (next, duration) =
            action(table, &inventory, &mut progress, id, None, &mut next_uuid).unwrap();
        let mut expected = BTreeMap::from([(output.to_owned(), i64::from(quantity))]);
        for &(item, units) in costs {
            expected.insert(item.to_owned(), -i64::from(units));
        }
        assert_eq!(delta(&counts(&inventory), &counts(&next)), expected, "{id}");
        assert_eq!(
            instance(&next, HAMMER, [1; 16]).durability,
            durability - wear
        );
        assert_eq!(next.revision, inventory.revision + 1);
        assert_eq!(progress.experience(Skill::Mechanics), xp + 2);
        assert_eq!(duration, if xp < 10 { ticks } else { ticks * 9 / 10 });
        inventory = next;
    }
    assert_eq!(next_uuid, 1);
    assert_eq!(inventory.revision, 15);
    assert_eq!(instance(&inventory, HAMMER, [1; 16]).durability, 13);
    assert_eq!(progress.profession(), None);
    assert_eq!(progress.experience(Skill::Carpentry), 6);
    assert_eq!(progress.experience(Skill::Mechanics), 24);
    assert_eq!(progress.level(Skill::Mechanics), 1);
    let expected = bag(&[
        (Tank.item_id(), 2),
        (Pipe.item_id(), 8),
        (Pump.item_id(), 1),
        (Valve.item_id(), 1),
        (Generator.item_id(), 1),
        (Cable.item_id(), 24),
        (WaterIntake.item_id(), 1),
        (WaterPurifier.item_id(), 1),
        (WOOD, 1),
        (COAL, 1),
    ]);
    let mut expected_counts = counts(&expected);
    expected_counts.insert(HAMMER.into(), 1);
    assert_eq!(counts(&inventory), expected_counts);
    for fuel in [WOOD, COAL] {
        assert!(fuel_millijoules(fuel).is_some_and(|energy| energy > 0));
    }
}

#[test]
fn generator_rechecks_skill_materials_and_hammer_at_settlement() {
    let items = registry().unwrap();
    let table = recipes::practice_table().unwrap();
    let mut inventory = bag(&[(IRON, 2), (COPPER, 1), (PLANK, 2), (SCRAP, 1)]);
    insert_tool(&mut inventory, 4, HAMMER, [7; 16], 4);
    let request = RecipeRequest {
        recipe_id: GENERATOR,
        expected_revision: inventory.revision,
        target_slot: None,
    };
    let novice = Progression::new(1).unwrap();
    let mut mechanic = novice.clone();
    assert!(mechanic.select_profession(Profession::Mechanic));
    let preview = request
        .preflight_practice(1, items, table, &inventory, &mechanic)
        .unwrap();
    assert_eq!(preview.duration_ticks, 216);

    let mut missing = inventory.clone();
    missing.slots[3] = None; // Last material, after the iron, copper and boards.
    let mut worn = inventory.clone();
    insert_tool(&mut worn, 4, HAMMER, [7; 16], 3);
    for (bag, progress, reason) in [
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
            &mechanic,
            PracticeError::Craft(CraftError::MissingMaterial),
        ),
        (
            &worn,
            &mechanic,
            PracticeError::Craft(CraftError::MissingTool),
        ),
    ] {
        let before = (bag.clone(), progress.clone());
        assert_eq!(
            request.preflight_practice(1, items, table, bag, progress),
            Err(reason)
        );
        assert_eq!(
            request.settle_practice(1, items, table, bag, progress, &[]),
            Err(reason)
        );
        assert_eq!((bag, progress), (&before.0, &before.1));
    }
    let result = request
        .settle_practice(1, items, table, &inventory, &mechanic, &[])
        .unwrap();
    assert_eq!(count(&result.inventory, HAMMER), 0);
    assert_eq!(
        count(&result.inventory, EquipmentKind::Generator.item_id()),
        1
    );
    assert_eq!(result.inventory.revision, inventory.revision + 1);
    assert_eq!(result.progression.experience(Skill::Mechanics), 12);
}
