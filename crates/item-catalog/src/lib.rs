//! Embedded to keep the authority and offline demo self-contained.
use anyhow::{Context, Result};
use exa_model::item::{ItemDefinition, ItemRegistry};
use std::sync::LazyLock;

fn load() -> Result<ItemRegistry> {
    let mut definitions = Vec::new();
    for (file, data) in [
        ("blocks.json", include_str!("../items/blocks.json")),
        ("equipment.json", include_str!("../items/equipment.json")),
        ("supplies.json", include_str!("../items/supplies.json")),
        ("crafting.json", include_str!("../items/crafting.json")),
    ] {
        definitions.extend(
            serde_json::from_str::<Vec<ItemDefinition>>(data)
                .with_context(|| format!("parse item definitions in {file}"))?,
        );
    }
    ItemRegistry::try_from(definitions).map_err(anyhow::Error::msg)
}

pub fn registry() -> Result<&'static ItemRegistry> {
    static REGISTRY: LazyLock<Result<ItemRegistry>> = LazyLock::new(load);
    REGISTRY
        .as_ref()
        .map_err(|e| anyhow::anyhow!("item registry: {e:#}"))
}
