use exa_model::{
    item::{ItemInstance, BANDAGE, CROWBAR},
    progression::{Profession, Progression, Skill},
    recipe::{
        RecipeDefinition, RecipeOperation, RecipeOutput, RecipePracticeEntry, RecipePracticeTable,
    },
};
use exa_protocol::{InventoryEntry, PlayerInventory};
use exa_server::{items::registry, recipes};
use exa_simulation::crafting::{CraftError, PracticeError, RecipeRequest};
#[path = "recipe_progression/industry.rs"]
mod industry;
#[path = "support/recipe_balance.rs"]
mod recipe_balance_support;
#[path = "recipe_progression/vehicle.rs"]
mod vehicle;
use recipe_balance_support::{counts, insert_tool, net_increases, settle};
use std::collections::{BTreeMap, BTreeSet};

const WOOD: &str = "exa:wood";
const STONE: &str = "exa:stone";
const PLANK: &str = "exa:plank";
const CLOTH: &str = "exa:craft/cloth";
const SCRAP: &str = "exa:craft/scrap";
const KNIFE: &str = "exa:craft/stone_knife";
const HAMMER: &str = "exa:craft/stone_hammer";

fn stack(id: &str, quantity: u32) -> InventoryEntry {
    InventoryEntry {
        item_id: id.into(),
        quantity,
        instance: None,
    }
}

fn bag(items: &[(&str, u32)]) -> PlayerInventory {
    let mut result = PlayerInventory::default();
    let mut slot = 0;
    for (id, quantity) in items {
        let limit = registry().unwrap().stack_limit(id);
        let mut remaining = *quantity;
        while remaining > 0 {
            let count = remaining.min(limit);
            result.slots[slot] = Some(stack(id, count));
            slot += 1;
            remaining -= count;
        }
    }
    result
}

fn count(inventory: &PlayerInventory, id: &str) -> u32 {
    inventory
        .iter()
        .filter(|entry| entry.item_id == id)
        .map(|entry| entry.quantity)
        .sum()
}

fn instance(inventory: &PlayerInventory, id: &str, uuid: [u8; 16]) -> ItemInstance {
    inventory
        .iter()
        .find(|entry| entry.item_id == id && entry.instance.is_some_and(|item| item.uuid == uuid))
        .expect("tool instance")
        .instance
        .unwrap()
}

fn slot(inventory: &PlayerInventory, id: &str) -> u8 {
    inventory
        .slots
        .iter()
        .position(|entry| entry.as_ref().is_some_and(|item| item.item_id == id))
        .expect("target slot") as u8
}

#[derive(Debug, PartialEq, Eq)]
enum ActionError {
    Practice(PracticeError),
}

fn action(
    table: &exa_model::recipe::RecipePracticeTable,
    inventory: &PlayerInventory,
    progression: &mut Progression,
    id: &str,
    target_slot: Option<u8>,
    next_uuid: &mut u8,
) -> Result<(PlayerInventory, u16), ActionError> {
    let request = RecipeRequest {
        recipe_id: id,
        expected_revision: inventory.revision,
        target_slot,
    };
    let items = registry().unwrap();
    let generation = progression.generation();
    let preview = request
        .preflight_practice(generation, items, table, inventory, progression)
        .map_err(ActionError::Practice)?;
    let mut comparison_next_uuid = *next_uuid;
    let uuids = (0..preview.new_tool_uuid_count)
        .map(|_| {
            *next_uuid += 1;
            [*next_uuid; 16]
        })
        .collect::<Vec<_>>();
    let candidate = request
        .settle_practice(generation, items, table, inventory, progression, &uuids)
        .map_err(ActionError::Practice)?;
    let low_level_candidate = settle(
        table.recipes(),
        inventory,
        id,
        target_slot,
        &mut comparison_next_uuid,
    )
    .expect("formal API preflight guarantees low-level settlement");
    assert_eq!(candidate.inventory, low_level_candidate);
    assert_eq!(comparison_next_uuid, *next_uuid);
    *progression = candidate.progression;
    Ok((candidate.inventory, preview.duration_ticks))
}

fn delta(before: &BTreeMap<String, u32>, after: &BTreeMap<String, u32>) -> BTreeMap<String, i64> {
    before
        .keys()
        .chain(after.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|id| {
            let n = i64::from(after.get(id).copied().unwrap_or(0))
                - i64::from(before.get(id).copied().unwrap_or(0));
            (n != 0).then_some((id.clone(), n))
        })
        .collect()
}

fn declared_delta(definition: &RecipeDefinition) -> BTreeMap<String, i64> {
    let mut result = BTreeMap::new();
    for material in &definition.materials {
        *result.entry(material.item_id.clone()).or_default() -= i64::from(material.quantity);
    }
    match &definition.operation {
        RecipeOperation::Craft { outputs } => add_outputs(&mut result, outputs),
        RecipeOperation::Dismantle { target, outputs } => {
            *result.entry(target.clone()).or_default() -= 1;
            add_outputs(&mut result, outputs);
        }
        RecipeOperation::Repair { .. } => {}
    }
    result.retain(|_, amount| *amount != 0);
    result
}

fn add_outputs(result: &mut BTreeMap<String, i64>, outputs: &[RecipeOutput]) {
    for output in outputs {
        if let RecipeOutput::Ordinary(amount) = output {
            *result.entry(amount.item_id.clone()).or_default() += i64::from(amount.quantity);
        }
    }
}

#[test]
fn practice_table_json_and_messagepack_roundtrip_and_reject_invalid_joins() {
    let definitions: Vec<RecipeDefinition> =
        serde_json::from_str(include_str!("../assets/recipes/crafting.json")).unwrap();
    let rules: Vec<RecipePracticeEntry> =
        serde_json::from_str(include_str!("../assets/recipes/practice.json")).unwrap();
    assert_eq!((definitions.len(), rules.len()), (38, 38));
    for (definition, rule) in definitions.iter().zip(&rules) {
        assert_eq!(definition.id, rule.recipe_id);
    }
    for (definition, part) in definitions[33..]
        .iter()
        .zip(exa_model::vehicle::VehiclePart::ALL)
    {
        assert_eq!(definition.id, part.item_id().replace('/', "_"));
    }
    let packed = rmp_serde::to_vec(&(&definitions, &rules)).unwrap();
    assert!(packed.len() < 1_048_576);
    let table =
        RecipePracticeTable::new(registry().unwrap(), definitions.clone(), rules.clone()).unwrap();
    for (defs, entries) in [
        serde_json::from_slice(&serde_json::to_vec(&(&definitions, &rules)).unwrap()).unwrap(),
        rmp_serde::from_slice(&packed).unwrap(),
    ] {
        assert_eq!(
            RecipePracticeTable::new(registry().unwrap(), defs, entries).unwrap(),
            table
        );
    }
    assert!(
        RecipePracticeTable::new(registry().unwrap(), vec![], vec![])
            .unwrap_err()
            .contains("definitions are empty")
    );
    assert!(
        RecipePracticeTable::new(registry().unwrap(), definitions.clone(), vec![])
            .unwrap_err()
            .contains("rules are empty")
    );
    let mut duplicate = rules.clone();
    duplicate.push(duplicate[0].clone());
    assert!(
        RecipePracticeTable::new(registry().unwrap(), definitions.clone(), duplicate)
            .unwrap_err()
            .contains("duplicate")
    );
    let mut extra = rules.clone();
    extra[0].recipe_id = "exa:typo".into();
    assert!(
        RecipePracticeTable::new(registry().unwrap(), definitions.clone(), extra)
            .unwrap_err()
            .contains("unknown recipe")
    );
    assert!(RecipePracticeTable::new(
        registry().unwrap(),
        definitions.clone(),
        rules[1..].to_vec()
    )
    .unwrap_err()
    .contains("missing"));
    let mut renamed = rules.clone();
    renamed[0].recipe_id.push('x');
    assert!(RecipePracticeTable::new(registry().unwrap(), definitions, renamed).is_err());

    let profession = Progression::new(1).unwrap();
    for state in [profession.clone(), {
        let mut p = profession.clone();
        p.select_profession(Profession::Medic);
        p
    }] {
        let json = serde_json::to_vec(&state).unwrap();
        let msgpack = rmp_serde::to_vec(&state).unwrap();
        assert_eq!(serde_json::from_slice::<Progression>(&json).unwrap(), state);
        assert_eq!(
            rmp_serde::from_slice::<Progression>(&msgpack).unwrap(),
            state
        );
    }
    for invalid in [
        serde_json::json!({"generation":0,"profession":null,"experience":[0,0,0]}),
        serde_json::json!({"generation":1,"profession":"medic","experience":[0,0,0]}),
        serde_json::json!({"generation":1,"profession":null,"experience":[61,0,0]}),
        serde_json::json!({"generation":1,"profession":null,"experience":[0,0,0],"unknown":1}),
    ] {
        assert!(serde_json::from_value::<Progression>(invalid.clone()).is_err());
        assert!(
            rmp_serde::from_slice::<Progression>(&rmp_serde::to_vec_named(&invalid).unwrap())
                .is_err()
        );
    }
    assert!(recipes::practice_table().is_ok());
    println!("recipe+practice compact MessagePack bytes={}", packed.len());
}

#[test]
fn zero_skill_path_recovers_supplies_and_makes_a_crowbar() {
    let table = recipes::practice_table().unwrap();
    let mut progression = Progression::new(1).unwrap();
    let mut next_uuid = 10;
    let mut inventory = bag(&[
        (WOOD, 8),
        (STONE, 8),
        ("exa:furniture/bed", 6),
        ("exa:furniture/toolbox", 3),
        ("exa:furniture/cabinet", 2),
    ]);
    assert_eq!(progression.profession(), None);
    assert_eq!(
        (
            count(&inventory, CLOTH),
            count(&inventory, SCRAP),
            count(&inventory, KNIFE),
            count(&inventory, HAMMER),
            count(&inventory, CROWBAR)
        ),
        (0, 0, 0, 0, 0)
    );
    for (log, recipe) in [
        (WOOD, "exa:plank_from_oak_log"),
        ("exa:birch_wood", "exa:plank_from_birch_log"),
        ("exa:pine_wood", "exa:plank_from_pine_log"),
    ] {
        assert_eq!(table.get(recipe).unwrap().1.skill(), Skill::Carpentry);
        let mut test_bag = bag(&[(log, 1)]);
        let mut test_progress = Progression::new(1).unwrap();
        test_bag = action(
            table,
            &test_bag,
            &mut test_progress,
            recipe,
            None,
            &mut next_uuid,
        )
        .unwrap()
        .0;
        assert_eq!(count(&test_bag, PLANK), 4);
    }
    for _ in 0..8 {
        inventory = action(
            table,
            &inventory,
            &mut progression,
            "exa:plank_from_oak_log",
            None,
            &mut next_uuid,
        )
        .unwrap()
        .0;
    }
    inventory = action(
        table,
        &inventory,
        &mut progression,
        "exa:craft_stone_knife",
        None,
        &mut next_uuid,
    )
    .unwrap()
    .0;
    inventory = action(
        table,
        &inventory,
        &mut progression,
        "exa:craft_stone_hammer",
        None,
        &mut next_uuid,
    )
    .unwrap()
    .0;
    let knife_uuid = [11; 16];
    let hammer_uuid = [12; 16];
    assert_eq!(instance(&inventory, KNIFE, knife_uuid).durability, 24);
    assert_eq!(instance(&inventory, HAMMER, hammer_uuid).durability, 40);

    for (recipe, target, iterations, wear) in [
        ("exa:dismantle_bed", "exa:furniture/bed", 6, 2),
        ("exa:dismantle_toolbox", "exa:furniture/toolbox", 3, 2),
        ("exa:dismantle_cabinet", "exa:furniture/cabinet", 2, 3),
    ] {
        for _ in 0..iterations {
            let before = instance(&inventory, HAMMER, hammer_uuid).durability;
            inventory = action(
                table,
                &inventory,
                &mut progression,
                recipe,
                Some(slot(&inventory, target)),
                &mut next_uuid,
            )
            .unwrap()
            .0;
            assert_eq!(
                instance(&inventory, HAMMER, hammer_uuid).durability,
                before - wear
            );
        }
    }
    assert_eq!(
        (
            count(&inventory, "exa:furniture/bed"),
            count(&inventory, "exa:furniture/toolbox"),
            count(&inventory, "exa:furniture/cabinet")
        ),
        (0, 0, 0)
    );
    assert_eq!(
        (count(&inventory, CLOTH), count(&inventory, SCRAP)),
        (12, 8)
    );
    assert_eq!(instance(&inventory, HAMMER, hammer_uuid).durability, 16);

    let medical = "exa:craft_medical_cabinet";
    let rule = table.get(medical).unwrap().1;
    assert!(!rule.is_unlocked(&progression));
    let request = RecipeRequest {
        recipe_id: medical,
        expected_revision: inventory.revision,
        target_slot: None,
    };
    assert!(
        request
            .preview(registry().unwrap(), table.recipes(), &inventory)
            .is_ok(),
        "materials and hammer are ready before skill gate"
    );
    let old_inventory = inventory.clone();
    let old_progress = progression.clone();
    assert_eq!(
        action(
            table,
            &inventory,
            &mut progression,
            medical,
            None,
            &mut next_uuid
        ),
        Err(ActionError::Practice(PracticeError::SkillLocked {
            skill: Skill::FirstAid,
            required_level: 1,
            current_level: 0,
        }))
    );
    assert_eq!(inventory, old_inventory);
    assert!(net_increases(&old_inventory, &inventory).is_empty());
    assert_eq!(progression, old_progress);
    let mut durations = Vec::new();
    for _ in 0..5 {
        let before = instance(&inventory, KNIFE, knife_uuid).durability;
        let (next, duration) = action(
            table,
            &inventory,
            &mut progression,
            "exa:craft_bandage",
            None,
            &mut next_uuid,
        )
        .unwrap();
        assert_eq!(instance(&next, KNIFE, knife_uuid).durability, before - 1);
        inventory = next;
        durations.push(duration);
    }
    assert_eq!(
        (
            count(&inventory, BANDAGE),
            progression.experience(Skill::FirstAid),
            progression.level(Skill::FirstAid)
        ),
        (5, 10, 1)
    );
    assert!(rule.is_unlocked(&progression));
    let bandage_rule = table.get("exa:craft_bandage").unwrap().1;
    assert_eq!(
        (durations[0], bandage_rule.duration_ticks(&progression)),
        (60, 54)
    );
    inventory = action(
        table,
        &inventory,
        &mut progression,
        medical,
        None,
        &mut next_uuid,
    )
    .unwrap()
    .0;
    assert_eq!(count(&inventory, "exa:furniture/medical_cabinet"), 1);

    for _ in 0..5 {
        inventory = action(
            table,
            &inventory,
            &mut progression,
            "exa:craft_table",
            None,
            &mut next_uuid,
        )
        .unwrap()
        .0;
    }
    assert!(progression.experience(Skill::Carpentry) >= 10);
    let carpentry_rule = table.get("exa:craft_table").unwrap().1;
    assert!(
        carpentry_rule.duration_ticks(&progression)
            < carpentry_rule.duration_ticks(&Progression::new(1).unwrap())
    );
    inventory = action(
        table,
        &inventory,
        &mut progression,
        "exa:craft_toolbox",
        None,
        &mut next_uuid,
    )
    .unwrap()
    .0;
    assert_eq!(count(&inventory, SCRAP), 3);
    let hammer_before = instance(&inventory, HAMMER, hammer_uuid).durability;
    let uuid_before = next_uuid;
    inventory = action(
        table,
        &inventory,
        &mut progression,
        "exa:craft_crowbar",
        None,
        &mut next_uuid,
    )
    .unwrap()
    .0;
    let crowbar_uuid = [uuid_before + 1; 16];
    assert_eq!(instance(&inventory, CROWBAR, crowbar_uuid).durability, 60);
    assert_eq!(
        (
            count(&inventory, CROWBAR),
            instance(&inventory, HAMMER, hammer_uuid).durability
        ),
        (1, hammer_before - 3)
    );
    assert_eq!(
        (
            progression.experience(Skill::Carpentry),
            progression.level(Skill::Carpentry),
            progression.experience(Skill::FirstAid),
            progression.level(Skill::FirstAid),
            progression.experience(Skill::Mechanics),
            progression.level(Skill::Mechanics),
        ),
        (40, 2, 12, 1, 16, 1)
    );
    assert_eq!(instance(&inventory, KNIFE, knife_uuid).durability, 19);
    assert_eq!(instance(&inventory, HAMMER, hammer_uuid).durability, 2);
}

#[test]
fn furniture_round_trips_preserve_exact_item_balance_and_tool_wear() {
    let table = recipes::practice_table().unwrap();
    let mut progression = Progression::new(1).unwrap();
    progression.practice(Skill::Carpentry, 10);
    progression.practice(Skill::FirstAid, 10);
    progression.practice(Skill::Mechanics, 10);
    let hammer_uuid = [41; 16];
    let mut inventory = bag(&[(PLANK, 80), (SCRAP, 20), (CLOTH, 20)]);
    insert_tool(&mut inventory, 4, HAMMER, hammer_uuid, 40);
    let mut next_uuid = 50;
    let pairs = [
        ("exa:craft_bed", "exa:dismantle_bed", "exa:furniture/bed"),
        (
            "exa:craft_table",
            "exa:dismantle_table",
            "exa:furniture/table",
        ),
        (
            "exa:craft_chair",
            "exa:dismantle_chair",
            "exa:furniture/chair",
        ),
        (
            "exa:craft_shelf",
            "exa:dismantle_shelf",
            "exa:furniture/shelf",
        ),
        (
            "exa:craft_cabinet",
            "exa:dismantle_cabinet",
            "exa:furniture/cabinet",
        ),
        (
            "exa:craft_medical_cabinet",
            "exa:dismantle_medical_cabinet",
            "exa:furniture/medical_cabinet",
        ),
        (
            "exa:craft_toolbox",
            "exa:dismantle_toolbox",
            "exa:furniture/toolbox",
        ),
        ("exa:craft_chest", "exa:dismantle_chest", "exa:chest"),
    ];
    let mut wear_sum = 0;
    for (make, dismantle, target) in pairs {
        let round_start = inventory.clone();
        let start = counts(&inventory);
        let make_def = table.get(make).unwrap().0;
        let make_wear = make_def
            .tools
            .iter()
            .find(|tool| tool.item_id == HAMMER)
            .unwrap()
            .wear;
        let before_make = instance(&inventory, HAMMER, hammer_uuid).durability;
        inventory = action(
            table,
            &inventory,
            &mut progression,
            make,
            None,
            &mut next_uuid,
        )
        .unwrap()
        .0;
        assert_eq!(
            instance(&inventory, HAMMER, hammer_uuid).durability,
            before_make - make_wear
        );
        assert_eq!(
            count(&inventory, target),
            start.get(target).copied().unwrap_or(0) + 1
        );
        let dismantle_def = table.get(dismantle).unwrap().0;
        let dismantle_wear = dismantle_def
            .tools
            .iter()
            .find(|tool| tool.item_id == HAMMER)
            .unwrap()
            .wear;
        let before_dismantle = instance(&inventory, HAMMER, hammer_uuid).durability;
        inventory = action(
            table,
            &inventory,
            &mut progression,
            dismantle,
            Some(slot(&inventory, target)),
            &mut next_uuid,
        )
        .unwrap()
        .0;
        assert_eq!(
            instance(&inventory, HAMMER, hammer_uuid).durability,
            before_dismantle - dismantle_wear
        );
        wear_sum += make_wear + dismantle_wear;
        let after = counts(&inventory);
        let mut expected = declared_delta(make_def);
        for (id, n) in declared_delta(dismantle_def) {
            *expected.entry(id).or_default() += n;
        }
        expected.retain(|_, n| *n != 0);
        assert_eq!(delta(&start, &after), expected, "{make} then {dismantle}");
        let increases = net_increases(&round_start, &inventory);
        assert!(
            increases.is_empty(),
            "{make} then {dismantle} increased item IDs and quantities: {increases:?}"
        );
        assert_eq!(
            count(&inventory, target),
            start.get(target).copied().unwrap_or(0)
        );
    }
    assert_eq!(pairs.len(), 8);
    assert_eq!(wear_sum, 32);
    assert_eq!(instance(&inventory, HAMMER, hammer_uuid).durability, 8);
}

#[test]
fn repairs_keep_a_separate_existing_crowbar_uuid_and_add_exact_wear() {
    let table = recipes::practice_table().unwrap();
    let mut progression = Progression::new(1).unwrap();
    progression.practice(Skill::Mechanics, 10);
    let old_uuid = [90; 16];
    let hammer_uuid = [91; 16];
    let mut inventory = bag(&[(SCRAP, 3)]);
    insert_tool(&mut inventory, 2, HAMMER, hammer_uuid, 40);
    insert_tool(&mut inventory, 3, CROWBAR, old_uuid, 20);
    let mut next_uuid = 100;
    let (next, _) = action(
        table,
        &inventory,
        &mut progression,
        "exa:repair_crowbar_small",
        Some(slot(&inventory, CROWBAR)),
        &mut next_uuid,
    )
    .unwrap();
    inventory = next;
    assert_eq!(instance(&inventory, CROWBAR, old_uuid).durability, 28);
    assert_eq!(count(&inventory, CROWBAR), 1);
    let xp = progression.experience(Skill::Mechanics);
    let failed = RecipeRequest {
        recipe_id: "exa:repair_crowbar_standard",
        expected_revision: inventory.revision,
        target_slot: Some(slot(&inventory, CROWBAR)),
    };
    let mut no_scrap = inventory.clone();
    no_scrap
        .slots
        .iter_mut()
        .find(|entry| entry.as_ref().is_some_and(|item| item.item_id == SCRAP))
        .unwrap()
        .take();
    let no_scrap_before = no_scrap.clone();
    let next_uuid_before = next_uuid;
    let mut no_scrap_progress = progression.clone();
    assert_eq!(
        action(
            table,
            &no_scrap,
            &mut no_scrap_progress,
            "exa:repair_crowbar_standard",
            failed.target_slot,
            &mut next_uuid
        ),
        Err(ActionError::Practice(PracticeError::Craft(
            CraftError::MissingMaterial
        )))
    );
    assert_eq!(no_scrap_progress.experience(Skill::Mechanics), xp);
    assert_eq!(no_scrap_progress, progression);
    assert_eq!(no_scrap, no_scrap_before);
    assert_eq!(next_uuid, next_uuid_before);
    assert_eq!(instance(&no_scrap, CROWBAR, old_uuid).durability, 28);
    let (next, _) = action(
        table,
        &inventory,
        &mut progression,
        "exa:repair_crowbar_standard",
        Some(slot(&inventory, CROWBAR)),
        &mut next_uuid,
    )
    .unwrap();
    inventory = next;
    assert_eq!(instance(&inventory, CROWBAR, old_uuid).durability, 52);
    assert_eq!(count(&inventory, CROWBAR), 1);
    assert_eq!(instance(&inventory, HAMMER, hammer_uuid).durability, 37);
    assert_eq!(next_uuid, 100);
}
