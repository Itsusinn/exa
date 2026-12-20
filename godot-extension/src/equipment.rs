//! Stable UI IDs are independent of protocol discriminants and persistence.
use super::{distillation::column_design_dictionary, vector};
use exa_client::presentation;
use exa_protocol::EquipmentKind;
use godot::prelude::*;

macro_rules! equipment_ids {
    ($($kind:ident = $id:literal),+ $(,)?) => {
        pub(super) fn equipment_kind(id: i32) -> Option<EquipmentKind> {
            match id {
                $($id => Some(EquipmentKind::$kind),)+
                _ => None,
            }
        }

        pub(super) fn equipment_kind_id(kind: EquipmentKind) -> i32 {
            match kind {
                $(EquipmentKind::$kind => $id,)+
            }
        }
    };
}

equipment_ids! {
    Tank = 0, Pipe = 1, Pump = 2, Valve = 3, Vessel = 4, HeatExchanger = 5,
    PipeRack = 6, Column = 7, RefluxColumn = 8, Condenser = 9, Reboiler = 10, Tee = 11,
    Generator = 12, Cable = 13, WaterIntake = 14, WaterPurifier = 15,
}

#[test]
fn utility_ui_ids_preserve_the_original_order() {
    use EquipmentKind::*;
    for (id, kind) in [
        Tank,
        Pipe,
        Pump,
        Valve,
        Vessel,
        HeatExchanger,
        PipeRack,
        Column,
        RefluxColumn,
        Condenser,
        Reboiler,
        Tee,
        Generator,
        Cable,
        WaterIntake,
        WaterPurifier,
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(equipment_kind(id as i32), Some(kind));
        assert_eq!(equipment_kind_id(kind), id as i32);
    }
    assert_eq!(equipment_kind(16), None);
}

pub(super) fn is_tank(kind: EquipmentKind) -> bool {
    matches!(kind, EquipmentKind::Tank | EquipmentKind::Vessel)
}

fn port_role(kind: exa_protocol::EquipmentKind, id: u8) -> &'static str {
    use exa_protocol::EquipmentKind::*;
    let roles: &[&str] = match kind {
        Column => &["进料", "塔顶产品", "塔底产品"],
        RefluxColumn => &["进料", "塔顶蒸气", "塔底液", "回流入口", "再沸蒸气返回"],
        Condenser => &["蒸气入口", "工艺出口（可两相）", "冷却水入口", "冷却水出口"],
        Reboiler => &["液体入口", "液体出口", "蒸气出口", "热水入口", "热水出口"],
        Tee => &["主管负面", "主管正面", "支口"],
        _ => &[],
    };
    roles.get(usize::from(id)).copied().unwrap_or("")
}

pub(super) fn equipment_dictionary(
    model: &exa_client::session::Model,
    device: &exa_protocol::Equipment,
) -> VarDictionary {
    let pipe_ends: VarArray = device
        .pipe_ends
        .into_iter()
        .flatten()
        .map(|face| i32::from(face).to_variant())
        .collect();
    let ports: VarArray = presentation::equipment_ports(device).iter().map(|port| {
        vdict! { "id" => i64::from(port.id), "role" => port_role(device.kind,port.id), "circuit" => i64::from(port.circuit), "position" => vector(port.position), "normal" => Vector3i::new(port.normal[0], port.normal[1], port.normal[2]) }.to_variant()
    }).collect();
    let contents: VarArray = device
        .contents
        .iter()
        .map(|item| {
            vdict! { "material" => item.material.as_str(), "moles" => item.moles }.to_variant()
        })
        .collect();
    let utility = match device.utility {
        Some(exa_protocol::UtilityInventory::Fuel(mj)) => vdict! { "fuel_mj" => mj as i64 },
        Some(exa_protocol::UtilityInventory::DrinkingWater(n)) => {
            vdict! { "drinking_water" => i64::from(n) }
        }
        None => VarDictionary::new(),
    };
    vdict! { "utility" => &utility, "id" => device.id as i64, "revision" => device.revision as i64,
    "name" => model.item_label(device.kind.item_id()), "kind" => equipment_kind_id(device.kind), "planning" => device.kind.is_planning(), "process_unit" => device.kind.is_process_unit(),
    "tank" => is_tank(device.kind), "axis_count" => i32::from(device.kind.axis_count()),
    "thermal_control" => device.kind.has_thermal_control(),
    "assembly_check" => device.kind.is_column() || device.kind == EquipmentKind::HeatExchanger,
    "origin" => Vector3i::new(device.origin[0],device.origin[1],device.origin[2]), "axis" => i64::from(device.axis),
    "ports" => &ports, "pipe_ends" => &pipe_ends, "contents" => &contents, "internal_energy_j" => device.internal_energy_j,
    "diameter" => device.size()[0], "height" => device.size()[1], "column_design" => &device.column_design.as_ref().map_or_else(VarDictionary::new,column_design_dictionary),
    "design_capacity_m3" => presentation::process_capacity_m3(device),
    "empty" => device.is_empty(), "enabled" => device.enabled, "unit_enabled" => device.unit_enabled, "opening" => device.opening,
    "pump_reversed" => device.pump_reversed, "thermal" => &thermal_settings_dictionary(device.thermal.as_ref()), "reading" => &reading_dictionary(device.reading.as_ref()) }
}

fn thermal_settings_dictionary(settings: Option<&exa_protocol::ThermalSettings>) -> VarDictionary {
    settings.map_or_else(VarDictionary::new, |settings| vdict! {
        "mode" => match settings.mode { exa_protocol::HeatControlMode::Off => 0i32, exa_protocol::HeatControlMode::Manual => 1, exa_protocol::HeatControlMode::OutletTemperature => 2 },
        "duty_fraction" => settings.duty_fraction, "target_temperature_k" => settings.target_temperature_k,
    })
}

fn thermal_reading_dictionary(reading: Option<&exa_protocol::ThermalReading>) -> VarDictionary {
    reading.map_or_else(VarDictionary::new, |reading| {
        let temperatures = |values: [Option<f64>; 2]| -> VarArray {
            values.into_iter().map(|v| v.map_or(Variant::nil(), |v| v.to_variant())).collect()
        };
        let numbers = |values: [f64; 2]| -> VarArray { values.into_iter().map(|v| v.to_variant()).collect() };
        vdict! {
            "vapor_fraction" => &reading.vapor_fraction.map_or(Variant::nil(), |v| v.to_variant()),
            "liquid_moles" => &numbers(reading.liquid_moles), "vapor_moles" => &numbers(reading.vapor_moles),
            "heat_w" => reading.heat_w, "inlet_temperature_k" => &temperatures(reading.inlet_temperature_k),
            "outlet_temperature_k" => &temperatures(reading.outlet_temperature_k), "flow_m3_s" => &numbers(reading.flow_m3_s),
            "quality" => match reading.quality { exa_protocol::ReadingQuality::Available => "available", exa_protocol::ReadingQuality::NoFlow => "no_flow", exa_protocol::ReadingQuality::Unavailable => "unavailable" },
            "control_state" => match reading.control_state { exa_protocol::ControlState::Off => "off", exa_protocol::ControlState::Manual => "manual", exa_protocol::ControlState::Regulating => "regulating", exa_protocol::ControlState::Limited => "limited" },
            "sampled_at_tick" => reading.sampled_at_tick as i64,
        }
    })
}

fn reading_dictionary(reading: Option<&exa_protocol::EquipmentReading>) -> VarDictionary {
    reading.map_or_else(VarDictionary::new, |reading| vdict! {
        "temperature_k" => &reading.temperature_k.map_or(Variant::nil(), |value| value.to_variant()),
        "pressure_pa" => &reading.pressure_pa.map_or(Variant::nil(), |value| value.to_variant()), "volume_m3" => reading.volume_m3,
        "capacity_m3" => reading.capacity_m3, "flow_m3_s" => reading.flow_m3_s,
        "status" => reading.status.as_str(),
        "thermal" => &thermal_reading_dictionary(reading.thermal.as_ref()),
    })
}
