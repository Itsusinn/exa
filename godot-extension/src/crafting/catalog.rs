//! One row per login recipe. Target candidates are nested in that row. Only
//! successful Session preflights are retained, and only for this controls version.
use super::*;
use exa_protocol::{RecipeDefinition, RecipeOperation, RecipeOutput, INVENTORY_SLOTS};

pub(super) struct Catalog {
    pub(super) plans: Vec<(i64, CraftPlan)>,
    pub(super) rows: VarDictionary,
}

fn item_name<'a>(session: &'a Session, id: &'a str) -> &'a str {
    session.model.item_label(id)
}

fn item_row(session: &Session, slot: usize, entry: &InventoryEntry) -> VarDictionary {
    let maximum = session
        .model
        .item_registry
        .as_ref()
        .and_then(|r| r.get(&entry.item_id))
        .and_then(|definition| definition.durability_max)
        .unwrap_or_default();
    vdict! {
        "slot" => slot as i64, "item_id" => entry.item_id.as_str(),
        "name" => item_name(session, &entry.item_id), "quantity" => i64::from(entry.quantity),
        "instance_id" => entry.instance.map_or_else(String::new, |instance|
            format!("{:032x}", u128::from_be_bytes(instance.uuid))).as_str(),
        "durability" => entry.instance.map_or(0, |instance| i64::from(instance.durability)),
        "durability_max" => i64::from(maximum)
    }
}

fn outputs(session: &Session, definition: &RecipeDefinition) -> (VarArray, String) {
    let mut text = Vec::new();
    let outputs = match &definition.operation {
        RecipeOperation::Repair { restore, .. } => {
            return (
                VarArray::new().into_read_only(),
                format!("恢复 {restore} 点耐久"),
            );
        }
        RecipeOperation::Craft { outputs } | RecipeOperation::Dismantle { outputs, .. } => outputs,
    };
    let rows = outputs
        .iter()
        .map(|output| {
            let (id, quantity, new_instance) = match output {
                RecipeOutput::Ordinary(amount) => (amount.item_id.as_str(), amount.quantity, false),
                RecipeOutput::NewTool { item_id } => (item_id.as_str(), 1, true),
            };
            let name = item_name(session, id);
            text.push(if new_instance {
                format!("{name} ×1（满耐久新工具）")
            } else {
                format!("{name} ×{quantity}")
            });
            vdict! {
                "item_id" => id, "name" => name, "quantity" => i64::from(quantity),
                "new_instance" => new_instance
            }
            .into_read_only()
            .to_variant()
        })
        .collect::<VarArray>()
        .into_read_only();
    (rows, text.join("、"))
}

fn materials(
    session: &Session,
    controls: &Controls,
    definition: &RecipeDefinition,
) -> (VarArray, String) {
    let mut text = Vec::new();
    let rows = definition
        .materials
        .iter()
        .map(|amount| {
            let have: u64 = controls
                .slots
                .iter()
                .flatten()
                .filter(|entry| entry.item_id == amount.item_id && entry.instance.is_none())
                .map(|entry| u64::from(entry.quantity))
                .sum();
            let name = item_name(session, &amount.item_id);
            text.push(format!("{name} {have}/{}", amount.quantity));
            vdict! {
                "item_id" => amount.item_id.as_str(), "name" => name,
                "have" => have as i64, "required" => i64::from(amount.quantity),
                "enough" => have >= u64::from(amount.quantity)
            }
            .into_read_only()
            .to_variant()
        })
        .collect::<VarArray>()
        .into_read_only();
    (rows, text.join("、"))
}

fn tools(session: &Session, controls: &Controls, definition: &RecipeDefinition) -> VarArray {
    definition
        .tools
        .iter()
        .map(|tool| {
            let instances = controls
                .slots
                .iter()
                .enumerate()
                .filter_map(|(slot, entry)| {
                    let entry = entry.as_ref()?;
                    let instance = entry.instance?;
                    if entry.item_id != tool.item_id {
                        return None;
                    }
                    let mut row = item_row(session, slot, entry);
                    row.set("required_wear", i64::from(tool.wear));
                    row.set("enough", instance.durability >= tool.wear);
                    Some(row.into_read_only().to_variant())
                })
                .collect::<VarArray>()
                .into_read_only();
            vdict! {
                "item_id" => tool.item_id.as_str(), "name" => item_name(session, &tool.item_id),
                "required_wear" => i64::from(tool.wear), "instances" => &instances
            }
            .into_read_only()
            .to_variant()
        })
        .collect::<VarArray>()
        .into_read_only()
}

fn preflight(
    session: &Session,
    controls: &Controls,
    recipe_id: &str,
    target: Option<u8>,
    plans: &mut Vec<(i64, CraftPlan)>,
) -> Result<(i64, String), String> {
    let unavailable = controls.reason();
    if !unavailable.is_empty() {
        return Ok((0, unavailable));
    }
    if controls.inputs.pending.is_some() {
        return Ok((0, "请等待上次制作请求的回复。".into()));
    }
    let Some(context) = controls.context.as_ref() else {
        return Ok((0, STALE.into()));
    };
    match session.preflight_craft(context, recipe_id, target) {
        Ok(plan) => {
            // Catalog size and 36 carried slots bound this collection. The
            // confirmation retains an index into these original plans.
            let id = ticket().ok_or(EXHAUSTED)?;
            plans.push((id, plan));
            Ok((id, String::new()))
        }
        Err(reason) => Ok((0, reason.to_string())),
    }
}

pub(super) fn build(session: &Session, controls: &Controls) -> Result<Catalog, String> {
    let table = session.recipe_table().map_err(str::to_owned)?;
    if session.model.item_registry.is_none() {
        return Err("物品目录不可用。".into());
    }
    let mut plans = Vec::new();
    let rows = table.iter().map(|(definition, rule)| {
        let (operation, verb, target_id, restore) = match &definition.operation {
            RecipeOperation::Craft { .. } => ("craft", "制作", None, 0),
            RecipeOperation::Dismantle { target, .. } => ("dismantle", "拆解", Some(target.as_str()), 0),
            RecipeOperation::Repair { target, restore } => ("repair", "修理", Some(target.as_str()), *restore),
        };
        let (output_rows, output_text) = outputs(session, definition);
        let (material_rows, material_text) = materials(session, controls, definition);
        let tool_rows = tools(session, controls, definition);
        let operation_text = if let Some(target_id) = target_id {
            if restore > 0 {
                format!("{verb} {}（+{restore} 耐久）", item_name(session, target_id))
            } else {
                format!("{verb} {}", item_name(session, target_id))
            }
        } else if definition.materials.is_empty() {
            format!("{verb} {output_text}")
        } else {
            format!("{verb} {output_text}（使用 {material_text}）")
        };
        let mut target_rows = VarArray::new();
        let (choice, available, reason) = if let Some(target_id) = target_id {
            let mut available = false;
            let mut count = 0;
            for (slot, entry) in controls.slots.iter().take(INVENTORY_SLOTS).enumerate() {
                let Some(entry) = entry.as_ref().filter(|entry| entry.item_id == target_id) else { continue };
                let slot_number = u8::try_from(slot).map_err(|_| "目标槽编号无效。")?;
                let (choice, reason) = preflight(session, controls, &definition.id, Some(slot_number), &mut plans)?;
                let mut row = item_row(session, slot, entry);
                row.set("choice_id", choice);
                row.set("available", choice > 0);
                row.set("reason", reason.as_str());
                target_rows.push(&row.into_read_only().to_variant());
                count += 1;
                available |= choice > 0;
            }
            let reason = if count == 0 {
                match &definition.operation {
                    RecipeOperation::Repair { .. } => format!("随身背包缺少修理目标「{}」。", item_name(session, target_id)),
                    _ => format!("随身背包缺少拆解目标「{}」，请先清空家具并收回背包后选择。", item_name(session, target_id)),
                }
            } else if !available {
                "当前没有可操作的随身目标，请查看各槽的原因。".into()
            } else {
                String::new()
            };
            (0, available, reason)
        } else {
            let (choice, reason) = preflight(session, controls, &definition.id, None, &mut plans)?;
            (choice, choice > 0, reason)
        };
        let duration = controls.inputs.progression.as_ref()
            .map_or(rule.base_duration_ticks(), |p| rule.duration_ticks(p));
        let targets = target_rows.into_read_only();
        Ok(vdict! {
            "recipe_id" => definition.id.as_str(), "operation_type" => operation,
            "operation" => operation_text.as_str(), "choice_id" => choice,
            "requires_target" => target_id.is_some(), "target_item_id" => target_id.unwrap_or(""),
            "targets" => &targets, "materials" => &material_rows, "materials_text" => material_text.as_str(),
            "tools" => &tool_rows, "outputs" => &output_rows, "outputs_text" => output_text.as_str(),
            "restore" => i64::from(restore), "skill" => skill_name(rule.skill()),
            "required_level" => rule.minimum_level(),
            "current_level" => controls.inputs.progression.as_ref().map_or(0, |p| p.level(rule.skill())),
            "experience" => rule.success_experience(), "duration_ticks" => i64::from(duration),
            "duration_seconds" => f64::from(duration) / TICKS_PER_SECOND as f64,
            "available" => available, "reason" => reason.as_str()
        }.into_read_only().to_variant())
    }).collect::<Result<VarArray, String>>()?.into_read_only();
    Ok(Catalog {
        plans,
        rows: vdict! {
            "ok" => true, "catalog_version" => controls.version,
            "recipe_count" => table.iter().len() as i64, "rows" => &rows
        }
        .into_read_only(),
    })
}
