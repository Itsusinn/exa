//! Static recipes. Decode definitions, then validate them against the same
//! item registry used for settlement. Join other data by recipe ID.
//! Actual slots, revisions, instance allocation and economic balance are
//! outside this catalog.

use crate::item::{ItemDefinition, ItemKind, ItemRegistry, ITEM_STACK_LIMIT};
use crate::progression::PracticeRule;
use serde::{Deserialize, Serialize, Serializer};
use std::collections::BTreeMap;

// The protocol depends on model. Server integration tests exercise both
// sides of this boundary using the protocol's INVENTORY_SLOTS.
const BAG_SLOTS: u32 = 36;
const MAX_ROWS: usize = (BAG_SLOTS * ITEM_STACK_LIMIT) as usize;
const MAX_RECIPES: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeDefinition {
    /// Independent of item IDs, labels and definition order.
    pub id: String,
    pub materials: Vec<ItemAmount>,
    /// Each row binds a distinct instance, separate from any target.
    pub tools: Vec<ToolRequirement>,
    pub operation: RecipeOperation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemAmount {
    pub item_id: String,
    /// Ordinary units, possibly spanning several stacks.
    pub quantity: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolRequirement {
    pub item_id: String,
    pub wear: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeOperation {
    Craft {
        outputs: Vec<RecipeOutput>,
    },
    /// Consume one unit of the target in addition to loose materials.
    Dismantle {
        target: String,
        outputs: Vec<RecipeOutput>,
    },
    /// Restore an exact amount on one existing instance, keeping its identity.
    Repair {
        target: String,
        restore: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeOutput {
    Ordinary(ItemAmount),
    /// One fresh instance per row. The caller supplies its identity and
    /// initializes durability from the item definition's maximum.
    NewTool {
        item_id: String,
    },
}

/// Only definitions deserialize. Building the read-only index always needs
/// an explicit item registry, including after a serialization round trip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeRegistry {
    definitions: BTreeMap<String, RecipeDefinition>,
}

impl Serialize for RecipeRegistry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl RecipeRegistry {
    pub fn new(items: &ItemRegistry, rows: Vec<RecipeDefinition>) -> Result<Self, String> {
        if rows.len() > MAX_RECIPES {
            return Err("too many recipe definitions".into());
        }
        let mut definitions = BTreeMap::new();
        for row in rows {
            let id = &row.id;
            if id.len() > 64
                || !id.strip_prefix("exa:").is_some_and(|key| {
                    !key.is_empty()
                        && key
                            .bytes()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                })
            {
                return Err(format!("invalid recipe id {id:?}"));
            }
            if definitions.contains_key(id) {
                return Err(format!("duplicate recipe id {id}"));
            }
            validate(items, &row).map_err(|error| format!("recipe {id}: {error}"))?;
            definitions.insert(id.clone(), row);
        }
        Ok(Self { definitions })
    }

    pub fn get(&self, id: &str) -> Option<&RecipeDefinition> {
        self.definitions.get(id)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &RecipeDefinition> {
        self.definitions.values()
    }
}

/// A data-driven practice rule joined to one stable recipe ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipePracticeEntry {
    pub recipe_id: String,
    pub rule: PracticeRule,
}

/// Validated recipe definitions and their one-to-one practice rules.
/// Rebuild from source entries and the caller's item registry after decoding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipePracticeTable {
    recipes: RecipeRegistry,
    practice: BTreeMap<String, PracticeRule>,
}

impl RecipePracticeTable {
    pub fn new(
        items: &ItemRegistry,
        definitions: Vec<RecipeDefinition>,
        entries: Vec<RecipePracticeEntry>,
    ) -> Result<Self, String> {
        if definitions.is_empty() {
            return Err("recipe definitions are empty".into());
        }
        if entries.is_empty() {
            return Err("practice rules are empty".into());
        }
        let recipes = RecipeRegistry::new(items, definitions)?;
        let mut practice = BTreeMap::new();
        for entry in entries {
            if !recipes.definitions.contains_key(&entry.recipe_id) {
                return Err(format!(
                    "practice rule references unknown recipe {}",
                    entry.recipe_id
                ));
            }
            if practice
                .insert(entry.recipe_id.clone(), entry.rule)
                .is_some()
            {
                return Err(format!(
                    "duplicate practice rule for recipe {}",
                    entry.recipe_id
                ));
            }
        }
        for id in recipes.definitions.keys() {
            if !practice.contains_key(id) {
                return Err(format!("missing practice rule for recipe {id}"));
            }
        }
        Ok(Self { recipes, practice })
    }

    pub fn recipes(&self) -> &RecipeRegistry {
        &self.recipes
    }

    pub fn get(&self, recipe_id: &str) -> Option<(&RecipeDefinition, PracticeRule)> {
        Some((self.recipes.get(recipe_id)?, *self.practice.get(recipe_id)?))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&RecipeDefinition, PracticeRule)> {
        self.recipes
            .iter()
            .map(|definition| (definition, self.practice[&definition.id]))
    }

    pub fn practice_entries(&self) -> impl ExactSizeIterator<Item = RecipePracticeEntry> + '_ {
        self.practice
            .iter()
            .map(|(recipe_id, rule)| RecipePracticeEntry {
                recipe_id: recipe_id.clone(),
                rule: *rule,
            })
    }
}

fn item<'a>(items: &'a ItemRegistry, id: &str) -> Result<&'a ItemDefinition, String> {
    let def = items
        .get(id)
        .ok_or_else(|| format!("unknown item {id:?}"))?;
    if def.kind == ItemKind::Tool && def.durability_max.is_none() {
        return Err(format!("tool {id} has no durability"));
    }
    Ok(def)
}

fn tool_max(items: &ItemRegistry, id: &str) -> Result<u32, String> {
    item(items, id)?
        .durability_max
        .ok_or_else(|| format!("expected durable tool {id}"))
}

// Count units by ID before rounding to slots. Repeated rows and an ordinary
// dismantle target can share stacks. Durable items always have stack limit 1.
#[derive(Default)]
struct Quantities<'a>(BTreeMap<&'a str, u32>);

impl<'a> Quantities<'a> {
    fn add(&mut self, id: &'a str, quantity: u32) -> Result<(), String> {
        let total = self.0.entry(id).or_default();
        *total = total
            .checked_add(quantity)
            .ok_or_else(|| format!("quantity overflow for {id}"))?;
        Ok(())
    }

    fn ordinary(&mut self, items: &ItemRegistry, amount: &'a ItemAmount) -> Result<(), String> {
        let id = &amount.item_id;
        if item(items, id)?.durability_max.is_some() || amount.quantity == 0 {
            return Err(format!("invalid ordinary item or quantity for {id}"));
        }
        self.add(id, amount.quantity)
    }

    fn check_slots(&self, items: &ItemRegistry, side: &str) -> Result<(), String> {
        let mut remaining = BAG_SLOTS;
        for (&id, &count) in &self.0 {
            let slots = count.div_ceil(items.stack_limit(id));
            remaining = remaining
                .checked_sub(slots)
                .ok_or_else(|| format!("{side} exceed bag capacity at {id}"))?;
        }
        Ok(())
    }
}

fn validate(items: &ItemRegistry, row: &RecipeDefinition) -> Result<(), String> {
    if row.materials.len() > MAX_ROWS || row.tools.len() > BAG_SLOTS as usize {
        return Err("too many materials or tools".into());
    }
    if row.materials.is_empty() && !matches!(row.operation, RecipeOperation::Dismantle { .. }) {
        return Err("materials required".into());
    }
    let mut inputs = Quantities::default();
    for amount in &row.materials {
        inputs.ordinary(items, amount)?;
    }
    for tool in &row.tools {
        if !(1..=tool_max(items, &tool.item_id)?).contains(&tool.wear) {
            return Err(format!("invalid wear for {}", tool.item_id));
        }
        inputs.add(&tool.item_id, 1)?;
    }
    let outputs = match &row.operation {
        RecipeOperation::Craft { outputs } => outputs,
        RecipeOperation::Dismantle { target, outputs } => {
            item(items, target)?;
            inputs.add(target, 1)?;
            outputs
        }
        RecipeOperation::Repair { target, restore } => {
            // The least durable live instance still has one point.
            if !(1..tool_max(items, target)?).contains(restore) {
                return Err(format!("invalid restore amount for {target}"));
            }
            inputs.add(target, 1)?;
            return inputs.check_slots(items, "inputs");
        }
    };
    inputs.check_slots(items, "inputs")?;

    // All consumed items and even worn tools may disappear before insertion.
    // Only reject outputs that cannot fit in an otherwise empty bag.
    if !(1..=MAX_ROWS).contains(&outputs.len()) {
        return Err("invalid outputs length".into());
    }
    let mut products = Quantities::default();
    for output in outputs {
        match output {
            RecipeOutput::Ordinary(amount) => products.ordinary(items, amount)?,
            RecipeOutput::NewTool { item_id } => {
                tool_max(items, item_id)?;
                products.add(item_id, 1)?;
            }
        }
    }
    products.check_slots(items, "outputs")
}
