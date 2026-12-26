//! Build the catalogue on first use or preflight changes. Session provides availability and confirmation plans.
use super::{Action, Controls, Operation, Session};
use exa_client_session::session::{CraftFailure, CraftPlan};
use exa_protocol::{InventoryEntry, RecipeOperation, Skill, INVENTORY_SLOTS};

#[derive(Debug)]
pub struct Item {
    pub slot: u8,
    pub entry: InventoryEntry,
    pub durability_max: Option<u32>,
}

#[derive(Debug)]
pub struct Material {
    pub item_id: String,
    pub have: u64,
    pub required: u32,
}

#[derive(Debug)]
pub struct Tool {
    pub item_id: String,
    pub wear: u32,
    /// Show tools in inventory order including those with insufficient durability.
    pub instances: Vec<Item>,
}

#[derive(Debug)]
pub struct Target {
    pub item: Item,
    pub prepare: Result<Action, String>,
}

#[derive(Debug)]
pub struct Recipe {
    pub id: String,
    /// Keep output counts, tool creation, dismantle or repair targets and restoration amounts. Use local captions for item IDs.
    pub operation: RecipeOperation,
    pub skill: Skill,
    pub current_level: u8,
    pub required_level: u8,
    pub experience: u8,
    pub duration_ticks: u16,
    pub materials: Vec<Material>,
    pub tools: Vec<Tool>,
    /// Prepare ordinary crafting from this row. Dismantling and repair require a specific target.
    pub prepare: Option<Action>,
    pub targets: Vec<Target>,
    /// Reason the entire row is unavailable. Individual reasons live in Target.
    pub reason: Option<String>,
}

pub(super) struct Plan {
    pub recipe_id: String,
    pub target_slot: Option<u8>,
    pub original: CraftPlan,
}

#[derive(Default)]
pub(super) struct Catalog {
    pub rows: Vec<Recipe>,
    pub plans: Vec<Plan>,
}

impl Controls {
    fn items<'a>(&'a self, s: &'a Session, id: &'a str) -> impl Iterator<Item = Item> + 'a {
        let durability_max = s
            .model
            .item_registry
            .as_ref()
            .and_then(|items| items.get(id))
            .and_then(|def| def.durability_max);
        self.slots
            .iter()
            .take(INVENTORY_SLOTS)
            .enumerate()
            .filter_map(move |(slot, entry)| {
                let entry = entry.as_ref().filter(|e| e.item_id == id)?;
                Some(Item {
                    slot: u8::try_from(slot).ok()?,
                    entry: entry.clone(),
                    durability_max,
                })
            })
    }

    fn prepare(
        &self,
        session: &Session,
        plans: &mut Vec<Plan>,
        recipe: &str,
        target_slot: Option<u8>,
    ) -> Result<Action, String> {
        let context = self.context.as_ref().map_err(ToString::to_string)?;
        if self.inputs.pending.is_some() {
            return Err(CraftFailure::Pending.to_string());
        }
        let original = session
            .preflight_craft(context, recipe, target_slot)
            .map_err(|error| error.to_string())?;
        let action = self.action(Operation::Prepare(plans.len()));
        plans.push(Plan {
            recipe_id: recipe.to_owned(),
            target_slot,
            original,
        });
        Ok(action)
    }
}

pub(super) fn build(s: &Session, c: &Controls) -> Result<Catalog, String> {
    let table = s.recipe_table()?;
    let mut catalog = Catalog::default();
    let progression = c.inputs.progression.as_ref();
    for (definition, rule) in table.iter() {
        let materials = definition
            .materials
            .iter()
            .map(|amount| Material {
                item_id: amount.item_id.clone(),
                have: c
                    .slots
                    .iter()
                    .flatten()
                    .filter(|e| e.item_id == amount.item_id && e.instance.is_none())
                    .map(|e| u64::from(e.quantity))
                    .sum(),
                required: amount.quantity,
            })
            .collect();
        let tools = definition
            .tools
            .iter()
            .map(|tool| Tool {
                item_id: tool.item_id.clone(),
                wear: tool.wear,
                instances: c
                    .items(s, &tool.item_id)
                    .filter(|item| item.entry.instance.is_some())
                    .collect(),
            })
            .collect();
        let mut targets = Vec::new();
        let mut prepare = |slot| c.prepare(s, &mut catalog.plans, &definition.id, slot);
        let (prepare, reason) = match &definition.operation {
            RecipeOperation::Craft { .. } => match prepare(None) {
                Ok(action) => (Some(action), None),
                Err(reason) => (None, Some(reason)),
            },
            RecipeOperation::Dismantle { target, .. } | RecipeOperation::Repair { target, .. } => {
                for item in c.items(s, target) {
                    targets.push(Target {
                        prepare: prepare(Some(item.slot)),
                        item,
                    });
                }
                let reason = if targets.is_empty() {
                    let name = crate::item_name(&s.model, target);
                    Some(
                        if matches!(definition.operation, RecipeOperation::Repair { .. }) {
                            format!("随身背包缺少修理目标「{name}」。")
                        } else {
                            format!("请先清空「{name}」并收回背包后再拆解。")
                        },
                    )
                } else if targets.iter().all(|t| t.prepare.is_err()) {
                    Some("当前没有可操作的随身目标，请查看各槽的原因。".into())
                } else {
                    None
                };
                (None, reason)
            }
        };
        catalog.rows.push(Recipe {
            id: definition.id.clone(),
            operation: definition.operation.clone(),
            skill: rule.skill(),
            current_level: progression.map_or(0, |p| p.level(rule.skill())),
            required_level: rule.minimum_level(),
            experience: rule.success_experience(),
            duration_ticks: progression
                .map_or(rule.base_duration_ticks(), |p| rule.duration_ticks(p)),
            materials,
            tools,
            prepare,
            targets,
            reason,
        });
    }
    Ok(catalog)
}
