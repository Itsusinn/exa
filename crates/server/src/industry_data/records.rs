//! Convert domain devices to and from v8, excluding transient instrumentation.
use super::{Component, EquipmentData, ThermalData, UtilityData};
use crate::archive_io;
use anyhow::{ensure, Context, Result};
use exa_model::{
    ColumnDesign, Equipment, EquipmentKind, HeatControlMode, MaterialAmount, TankSize,
    ThermalSettings, UtilityInventory,
};

const MAX_DESIGN_BYTES: usize = 1024;

// Saved names are independent of item IDs and wire tags.
fn saved_name(kind: EquipmentKind) -> &'static str {
    match kind {
        EquipmentKind::Tank => "game:tank",
        EquipmentKind::Pipe => "game:pipe",
        EquipmentKind::Pump => "game:pump",
        EquipmentKind::Valve => "game:valve",
        EquipmentKind::Vessel => "game:vessel",
        EquipmentKind::HeatExchanger => "game:heat_exchanger",
        EquipmentKind::PipeRack => "game:pipe_rack",
        EquipmentKind::Column => "game:column",
        EquipmentKind::RefluxColumn => "game:reflux_column",
        EquipmentKind::Condenser => "game:condenser",
        EquipmentKind::Reboiler => "game:reboiler",
        EquipmentKind::Tee => "game:tee",
        EquipmentKind::Generator => "game:generator",
        EquipmentKind::Cable => "game:cable",
        EquipmentKind::WaterIntake => "game:water_intake",
        EquipmentKind::WaterPurifier => "game:water_purifier",
    }
}

fn encode_design(design: &ColumnDesign) -> Result<Vec<u8>> {
    let bytes = rmp_serde::to_vec(design).context("encode column design")?;
    ensure!(bytes.len() <= MAX_DESIGN_BYTES, "oversized column design");
    Ok(bytes)
}

fn decode_design(bytes: &[u8]) -> Result<ColumnDesign> {
    ensure!(bytes.len() <= MAX_DESIGN_BYTES, "oversized column design");
    archive_io::decode_exact(bytes, "decode column design", "trailing column design data")
}

impl ThermalData {
    fn capture(t: &ThermalSettings) -> Self {
        Self {
            mode: match t.mode {
                HeatControlMode::Off => "off",
                HeatControlMode::Manual => "manual",
                HeatControlMode::OutletTemperature => "outlet_temperature",
            }
            .into(),
            duty_fraction: t.duty_fraction,
            target_temperature_k: t.target_temperature_k,
        }
    }

    fn restore(&self) -> Result<ThermalSettings> {
        Ok(ThermalSettings {
            mode: match self.mode.as_str() {
                "off" => HeatControlMode::Off,
                "manual" => HeatControlMode::Manual,
                "outlet_temperature" => HeatControlMode::OutletTemperature,
                _ => anyhow::bail!("unknown heat control mode"),
            },
            duty_fraction: self.duty_fraction,
            target_temperature_k: self.target_temperature_k,
        })
    }
}

impl EquipmentData {
    pub(super) fn capture(value: &Equipment) -> Result<Self> {
        ensure!(value.valid(), "invalid equipment facts");
        Ok(Self {
            id: value.id,
            revision: value.revision,
            kind: saved_name(value.kind).into(),
            origin: value.origin,
            axis: value.axis,
            contents: value
                .contents
                .iter()
                .map(|c| Component {
                    material: c.material.clone(),
                    moles: c.moles,
                })
                .collect(),
            internal_energy_j: value.internal_energy_j,
            enabled: value.enabled,
            unit_enabled: value.unit_enabled,
            utility: value.utility.map(|stock| match stock {
                UtilityInventory::Fuel(mj) => UtilityData::Fuel(mj),
                UtilityInventory::DrinkingWater(n) => UtilityData::DrinkingWater(n),
            }),
            opening: value.opening,
            pump_reversed: value.pump_reversed,
            thermal: value.thermal.as_ref().map(ThermalData::capture),
            pipe_ends: value.pipe_ends,
            tank_size: value.tank_size.map(|s| [s.diameter, s.height]),
            column_design: value
                .column_design
                .as_ref()
                .map(encode_design)
                .transpose()?,
        })
    }

    pub(super) fn restore(&self) -> Result<Equipment> {
        let kind = EquipmentKind::ALL
            .into_iter()
            .find(|&kind| saved_name(kind) == self.kind)
            .context("unknown saved equipment kind")?;
        let value = Equipment {
            id: self.id,
            revision: self.revision,
            kind,
            origin: self.origin,
            axis: self.axis,
            contents: self
                .contents
                .iter()
                .map(|c| MaterialAmount {
                    material: c.material.clone(),
                    moles: c.moles,
                })
                .collect(),
            internal_energy_j: self.internal_energy_j,
            enabled: self.enabled,
            unit_enabled: self.unit_enabled,
            utility: self.utility.map(|stock| match stock {
                UtilityData::Fuel(mj) => UtilityInventory::Fuel(mj),
                UtilityData::DrinkingWater(n) => UtilityInventory::DrinkingWater(n),
            }),
            opening: self.opening,
            pump_reversed: self.pump_reversed,
            thermal: self
                .thermal
                .as_ref()
                .map(ThermalData::restore)
                .transpose()?,
            reading: None,
            column_design: self
                .column_design
                .as_deref()
                .map(decode_design)
                .transpose()?,
            pipe_ends: self.pipe_ends,
            tank_size: self
                .tank_size
                .map(|[diameter, height]| TankSize { diameter, height }),
        };
        ensure!(value.valid(), "invalid equipment facts");
        Ok(value)
    }
}
