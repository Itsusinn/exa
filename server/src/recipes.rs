//! Embedded survival recipe catalog.
use anyhow::{Context, Result};
use exa_model::{
    item::ItemRegistry,
    recipe::{RecipeDefinition, RecipeRegistry},
};
use std::sync::LazyLock;

fn load_from(items: &ItemRegistry, data: &str, file: &str) -> Result<RecipeRegistry> {
    let rows = serde_json::from_str::<Vec<RecipeDefinition>>(data)
        .with_context(|| format!("parse recipe definitions in {file}"))?;
    anyhow::ensure!(!rows.is_empty(), "recipe definitions in {file} are empty");
    RecipeRegistry::new(items, rows)
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("validate recipe definitions in {file}"))
}

fn load() -> Result<RecipeRegistry> {
    load_from(
        crate::items::registry()?,
        include_str!("../assets/recipes/crafting.json"),
        "crafting.json",
    )
}

pub fn registry() -> Result<&'static RecipeRegistry> {
    static REGISTRY: LazyLock<Result<RecipeRegistry>> = LazyLock::new(load);
    REGISTRY
        .as_ref()
        .map_err(|e| anyhow::anyhow!("recipe registry: {e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_model::{item::ItemKind, recipe::RecipeOperation};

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
        assert!(recipes.iter().len() >= 20);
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
        let error = load_from(items, "[]", "empty-test.json").unwrap_err();
        assert!(error.to_string().contains("empty-test.json"));
        assert!(error.to_string().contains("empty"));

        let malformed = r#"[{"id":"exa:invalid_ref","materials":[{"item_id":"exa:craft/unknown","quantity":1}],"tools":[],"operation":{"craft":{"outputs":[{"ordinary":{"item_id":"exa:plank","quantity":1}}]}}}]"#;
        let error = load_from(items, malformed, "bad-test.json").unwrap_err();
        assert!(format!("{error:#}").contains("bad-test.json"));
        assert!(format!("{error:#}").contains("exa:craft/unknown"));
    }
}
