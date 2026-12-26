//! Optional near-field diagnostics. Call for the inspected ID or a changed
//! placement (kind/origin), then on terrain/equipment revision or login
//! changes. Never run a graph traversal per visible device or render frame.
use super::*;
use exa_industry::power::{Connection as Wiring, PowerBudget, PowerNode, PowerRole};
use exa_simulation::utility::{water_connection, WaterConnectionError};

/// Show server_status first. The other lines describe visible geometry and
/// stocks only. No client grid ID, allocation, or placement decision escapes.
#[derive(Debug, PartialEq, Eq)]
pub struct UtilityHints {
    pub server_status: Option<String>,
    pub water: Option<String>,
    pub power: String,
}

impl Session {
    pub fn utility_hints(&self, id: u64) -> Option<UtilityHints> {
        self.describe_utility(self.model.terrain.equipment.get(&id)?, false)
    }

    /// Pass the current equipment_preview candidate; keep its placement
    /// rejection separate. No hypothetical edit is applied to the live grid.
    pub fn utility_preview_hints(&self, preview: &Equipment) -> Option<UtilityHints> {
        self.describe_utility(preview, true)
    }

    fn describe_utility(&self, device: &Equipment, preview: bool) -> Option<UtilityHints> {
        if !self.model.ready || !device.valid() {
            return None;
        }
        role(device.kind)?;
        let grid = &self.model.terrain;
        let mode = self.model.calendar?.0;
        let (power, water) = match mode {
            GameMode::Sandbox => ("沙盒使用测试动力，无需生存供电。".into(), None),
            GameMode::Survival => {
                let power = wiring(grid, device, preview)
                    .unwrap_or_else(|| "无法判断接线，请检查位置和附近设备。".into());
                (
                    format!("近区推断（范围外接线未知，以服务端为准）· {power}"),
                    water_hint(grid, device),
                )
            }
        };
        Some(UtilityHints {
            server_status: device
                .reading
                .as_ref()
                .filter(|r| !preview && !r.status.is_empty())
                .map(|r| r.status.clone()),
            water,
            power,
        })
    }
}

fn water_hint(grid: &Grid, device: &Equipment) -> Option<String> {
    use WaterConnectionError::*;
    if !matches!(
        device.kind,
        EquipmentKind::WaterIntake | EquipmentKind::WaterPurifier
    ) {
        return None;
    }
    Some(match water_connection(grid, device.kind, device.origin) {
        Ok(c) => match c.source {
            Some([x, y, z]) => format!("近区常压罐 #{} · 水源 ({x}, {y}, {z})", c.tank_id),
            None => format!("近区常压罐 #{} · 使用罐内原水", c.tank_id),
        },
        Err(MissingWater) => "近区已邻接常压罐，未找到可用水源，请检查正下方、同层或岸边。".into(),
        Err(MissingTank) => "近区未接罐，请与一台常压罐底层侧面相邻。".into(),
        Err(AmbiguousTank) => "近区邻接多台常压罐，无法确定接罐。".into(),
        Err(UnknownArea) => "周围尚未加载，接罐或水源未知。".into(),
        Err(OutOfBounds | WrongKind) => "无法判断接罐或水源。".into(),
    })
}

// Only connectivity is queried. Do not estimate dispatch or allocate power.
fn role(kind: EquipmentKind) -> Option<PowerRole> {
    use EquipmentKind::*;
    Some(match kind {
        Cable => PowerRole::Cable,
        Generator => PowerRole::Generator { available_mj: 0 },
        Pump | WaterIntake | WaterPurifier => PowerRole::Load,
        _ => return None,
    })
}

fn wiring(grid: &Grid, device: &Equipment, preview: bool) -> Option<String> {
    let devices = &grid.equipment;
    let mut nodes: Vec<_> = devices
        .values()
        .filter_map(|d| {
            Some(PowerNode {
                id: d.id,
                role: role(d.kind)?,
                position: d.origin,
            })
        })
        .collect();
    // equipment_preview uses a placeholder ID which can already be occupied.
    let id = if preview {
        let id = (1..=i64::MAX as u64)
            .rev()
            .find(|id| !devices.contains_key(id))?;
        nodes.push(PowerNode {
            id,
            position: device.origin,
            role: role(device.kind)?,
        });
        id
    } else {
        device.id
    };
    let budget = PowerBudget::new(&nodes).ok()?;
    let adjacent = nodes
        .iter()
        .filter(|node| {
            node.role == PowerRole::Cable
                && node
                    .position
                    .iter()
                    .zip(device.origin)
                    .map(|(&a, b)| u64::from(a.abs_diff(b)))
                    .sum::<u64>()
                    == 1
        })
        .count();
    let connection = budget.connection(id)?;
    let mut message = format!("相邻电缆 {adjacent} 段");
    match connection {
        Wiring::Disconnected => message.push_str("，未见接线，需与电缆面相邻。"),
        Wiring::Ambiguous => message.push_str("，端点邻接多个不同电网，可能在远处相连。"),
        Wiring::Connected { .. } => {
            let mut count = 0;
            let mut enabled_fueled = 0;
            let mut examples = Vec::new();
            for d in devices.values().filter(|d| {
                d.kind == EquipmentKind::Generator && budget.connection(d.id) == Some(connection)
            }) {
                let Some(UtilityInventory::Fuel(mj)) = d.utility else {
                    continue;
                };
                count += 1;
                if d.enabled && mj > 0 {
                    enabled_fueled += 1;
                }
                if count <= 3 {
                    let state = if d.enabled { "开启" } else { "关闭" };
                    examples.push(format!("#{} {state} {mj} mJ", d.id));
                }
            }
            if count == 0 {
                message.push_str("，同网未见发电机。");
            } else {
                message.push_str(&format!(
                    "，同网可见 {count} 台发电机，开启且有燃料 {enabled_fueled} 台。{}",
                    examples.join("、")
                ));
                if count > examples.len() {
                    message.push_str(" 等");
                }
            }
        }
    }
    Some(message)
}
