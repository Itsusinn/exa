//! Embedded survival recipe catalog.
use anyhow::{Context, Result};
use exa_model::{
    item::ItemRegistry,
    recipe::{RecipeDefinition, RecipePracticeEntry, RecipePracticeTable, RecipeRegistry},
};
use std::sync::LazyLock;

fn load_from(
    items: &ItemRegistry,
    data: &str,
    file: &str,
    practice_data: &str,
    practice_file: &str,
) -> Result<RecipePracticeTable> {
    let rows = serde_json::from_str::<Vec<RecipeDefinition>>(data)
        .with_context(|| format!("parse recipe definitions in {file}"))?;
    anyhow::ensure!(!rows.is_empty(), "recipe definitions in {file} are empty");
    let practice =
        serde_json::from_str::<Vec<RecipePracticeEntry>>(practice_data).map_err(|error| {
            let recipe_id = serde_json::from_str::<Vec<serde_json::Value>>(practice_data)
                .ok()
                .and_then(|rows| {
                    rows.into_iter().find_map(|row| {
                        serde_json::from_value::<RecipePracticeEntry>(row.clone())
                            .err()
                            .and_then(|_| {
                                row.get("recipe_id")
                                    .and_then(serde_json::Value::as_str)
                                    .map(str::to_owned)
                            })
                    })
                })
                .unwrap_or_else(|| "<unknown recipe_id>".to_owned());
            anyhow::Error::new(error).context(format!(
                "parse practice rule for {recipe_id} in {practice_file}"
            ))
        })?;
    RecipePracticeTable::new(items, rows, practice)
        .map_err(anyhow::Error::msg)
        .with_context(|| {
            format!("validate recipe definitions in {file} and rules in {practice_file}")
        })
}

fn load() -> Result<RecipePracticeTable> {
    load_from(
        crate::items::registry()?,
        include_str!("../assets/recipes/crafting.json"),
        "crafting.json",
        include_str!("../assets/recipes/practice.json"),
        "practice.json",
    )
}

pub fn practice_table() -> Result<&'static RecipePracticeTable> {
    static TABLE: LazyLock<Result<RecipePracticeTable>> = LazyLock::new(load);
    TABLE
        .as_ref()
        .map_err(|e| anyhow::anyhow!("recipe practice table: {e:#}"))
}

pub fn registry() -> Result<&'static RecipeRegistry> {
    Ok(practice_table()?.recipes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_model::{
        item::ItemKind,
        recipe::{RecipeOperation, RecipeOutput},
        vehicle::VehiclePart,
    };

    #[test]
    fn vehicle_recipes_bind_exactly_one_ordinary_part_and_never_allocate_an_instance() {
        let items = crate::items::registry().unwrap();
        let table = practice_table().unwrap();
        for (part, ticks) in VehiclePart::ALL.into_iter().zip([180, 120, 120, 240, 150]) {
            let item_id = part.item_id();
            let id = item_id.replace('/', "_");
            let (definition, practice) = table.get(&id).unwrap();
            assert_eq!(practice.base_duration_ticks(), ticks);
            let mut invalid = definition.clone();
            let RecipeOperation::Craft { outputs } = &mut invalid.operation else {
                panic!("{id} must be crafted");
            };
            assert!(
                matches!(outputs.as_slice(), [RecipeOutput::Ordinary(amount)]
                if amount.item_id == item_id && amount.quantity == 1)
            );
            outputs[0] = RecipeOutput::NewTool {
                item_id: item_id.into(),
            };
            assert!(RecipeRegistry::new(items, vec![invalid])
                .unwrap_err()
                .contains(item_id));
        }
    }

    #[test]
    fn embedded_catalog_and_crafting_definitions_load() {
        let items = crate::items::registry().unwrap();
        for id in ["exa:craft/cloth", "exa:craft/scrap"] {
            assert_eq!(items.get(id).unwrap().kind, ItemKind::Supply);
            assert!(items.get(id).unwrap().mass_g.unwrap() > 0);
            assert!(items.get(id).unwrap().volume_ml.unwrap() > 0);
        }
        for id in ["exa:craft/stone_knife", "exa:craft/stone_hammer"] {
            let item = items.get(id).unwrap();
            assert_eq!(item.kind, ItemKind::Tool);
            assert_eq!(item.stack_limit, 1);
            assert_eq!(
                item.durability_max,
                Some(if id.ends_with("knife") { 24 } else { 40 })
            );
            assert!(item.mass_g.unwrap() > 0 && item.volume_ml.unwrap() > 0);
        }
        assert!(ItemRegistry::valid_saved_id("exa:craft"));
        assert!(ItemRegistry::valid_saved_id("legacy:exa:craft/cloth"));
        assert!(items.get("exa:craft").is_none());
        assert!(items.get("exa:craft/unknown").is_none());
        assert!(items.get("legacy:exa:craft/cloth").is_none());

        let recipes = registry().unwrap();
        assert_eq!(recipes.iter().len(), 38);
        let mut operations = [0; 3];
        for recipe in recipes.iter() {
            match recipe.operation {
                RecipeOperation::Craft { .. } => operations[0] += 1,
                RecipeOperation::Dismantle { .. } => operations[1] += 1,
                RecipeOperation::Repair { .. } => operations[2] += 1,
            }
        }
        assert_eq!(operations, [28, 8, 2]);
        for id in [
            "exa:plank_from_oak_log",
            "exa:plank_from_birch_log",
            "exa:plank_from_pine_log",
            "exa:craft_stone_knife",
            "exa:craft_stone_hammer",
            "exa:craft_bandage",
            "exa:craft_chest",
            "exa:craft_shelf",
            "exa:craft_cabinet",
            "exa:craft_crowbar",
            "exa:repair_crowbar_small",
            "exa:repair_crowbar_standard",
        ] {
            assert!(recipes.get(id).is_some(), "missing recipe {id}");
        }
        for id in [
            "bed",
            "table",
            "chair",
            "shelf",
            "cabinet",
            "medical_cabinet",
            "toolbox",
        ] {
            assert!(recipes.get(&format!("exa:dismantle_{id}")).is_some());
        }
        assert!(recipes.get("exa:dismantle_chest").is_some());
        assert!(matches!(
            recipes.get("exa:repair_crowbar_small").unwrap().operation,
            RecipeOperation::Repair { restore: 8, .. }
        ));
    }

    #[test]
    fn empty_and_invalid_catalogs_are_rejected_with_file_context() {
        let items = crate::items::registry().unwrap();
        let error =
            load_from(items, "[]", "empty-test.json", "[]", "practice-test.json").unwrap_err();
        assert!(error.to_string().contains("empty-test.json"));
        assert!(error.to_string().contains("empty"));

        let malformed = r#"[{"id":"exa:invalid_ref","materials":[{"item_id":"exa:craft/unknown","quantity":1}],"tools":[],"operation":{"craft":{"outputs":[{"ordinary":{"item_id":"exa:plank","quantity":1}}]}}}]"#;
        let valid_rules = include_str!("../assets/recipes/practice.json");
        let error = load_from(
            items,
            malformed,
            "bad-test.json",
            valid_rules,
            "practice-test.json",
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("bad-test.json"));
        assert!(format!("{error:#}").contains("exa:craft/unknown"));

        let bad_rule = r#"[{"recipe_id":"exa:craft_bandage","rule":{"skill":"first_aid","minimum_level":4,"base_duration_ticks":60,"success_experience":2}}]"#;
        let error = load_from(
            items,
            include_str!("../assets/recipes/crafting.json"),
            "crafting.json",
            bad_rule,
            "bad-practice.json",
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("exa:craft_bandage"));
        assert!(message.contains("bad-practice.json"));

        let invalid_later_rule = r#"[
            {"recipe_id":"exa:plank_from_oak_log","rule":{"skill":"carpentry","minimum_level":0,"base_duration_ticks":60,"success_experience":2}},
            {"recipe_id":"exa:craft_bandage","rule":{"skill":"first_aid","minimum_level":4,"base_duration_ticks":60,"success_experience":2}}
        ]"#;
        let error = load_from(
            items,
            include_str!("../assets/recipes/crafting.json"),
            "crafting.json",
            invalid_later_rule,
            "later-rule-test.json",
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains("exa:craft_bandage"), "{message}");
        assert!(message.contains("later-rule-test.json"), "{message}");
        assert!(!message.contains("exa:plank_from_oak_log"), "{message}");

        for source in [
            r#"[{"recipe_id":"exa:craft_bandage","recipe_id":"exa:craft_bandage","rule":{"skill":"first_aid","minimum_level":0,"base_duration_ticks":60,"success_experience":2}}]"#,
            r#"[{"recipe_id":"exa:craft_bandage","rule":{"skill":"first_aid","minimum_level":0,"minimum_level":0,"base_duration_ticks":60,"success_experience":2}}]"#,
        ] {
            let error = load_from(
                items,
                include_str!("../assets/recipes/crafting.json"),
                "crafting.json",
                source,
                "duplicate-fields.json",
            )
            .unwrap_err();
            let message = format!("{error:#}");
            assert!(message.contains("duplicate field"), "{message}");
            assert!(message.contains("<unknown recipe_id>"), "{message}");
        }
    }
}
