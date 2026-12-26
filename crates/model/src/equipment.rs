//! Stable equipment identities and facts. Process simulation is not part of the wire layer.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};

pub const COLUMN_THERMO_REVISION: &str = "butane-pentane-pr78-cp298-r1";

/// Construction facts only. Validity does not certify a converged process design.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct ColumnDesign {
    pub diameter: u8,
    pub spec: crate::DistillationSpec,
    pub thermo_revision: String,
}
impl Default for ColumnDesign {
    fn default() -> Self {
        Self {
            diameter: 2,
            spec: Default::default(),
            thermo_revision: COLUMN_THERMO_REVISION.into(),
        }
    }
}
impl ColumnDesign {
    pub fn valid(&self) -> bool {
        (2..=6).contains(&self.diameter)
            && self.spec.valid()
            && self.thermo_revision == COLUMN_THERMO_REVISION
    }
    pub fn size(&self) -> [i32; 3] {
        [
            i32::from(self.diameter),
            i32::from(self.spec.trays) + 2,
            i32::from(self.diameter),
        ]
    }
}

pub const COLUMN_ITEM: &str = "exa:column";
pub const REFLUX_COLUMN_ITEM: &str = "exa:reflux_column";
pub const CONDENSER_ITEM: &str = "exa:condenser";
pub const REBOILER_ITEM: &str = "exa:reboiler";
pub const GENERATOR_ITEM: &str = "exa:utility/generator";
pub const CABLE_ITEM: &str = "exa:utility/cable";
pub const WATER_INTAKE_ITEM: &str = "exa:utility/intake";
pub const WATER_PURIFIER_ITEM: &str = "exa:utility/purifier";
pub const TEE_ITEM: &str = "exa:tee";
pub const TANK_ITEM: &str = "exa:tank";
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const PIPE_ITEM: &str = "exa:pipe";
pub const PUMP_ITEM: &str = "exa:pump";
pub const VALVE_ITEM: &str = "exa:valve";
pub const VESSEL_ITEM: &str = "exa:vessel";
pub const HEAT_EXCHANGER_ITEM: &str = "exa:heat_exchanger";
pub const PIPE_RACK_ITEM: &str = "exa:pipe_rack";
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const MAX_PIPE_ROUTE: usize = 32;
pub const PIPE_START_RANGE: f32 = 32.0;

/// A validated interface of an existing device. New route cells exclude anchors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct PipeAnchor {
    pub id: u64,
    pub revision: u64,
    pub port: u8,
}
impl PipeAnchor {
    pub fn valid(self) -> bool {
        self.id > 0
            && self.id <= i64::MAX as u64
            && self.revision <= i64::MAX as u64
            && self.port < 5
    }
}

// Keep a complete visible equipment message below the transport's 1 MiB frame limit,
// including the worst-case material names and MessagePack overhead.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const MAX_EQUIPMENT: usize = 1024;
pub const MAX_MATERIAL_COMPONENTS: usize = 8;

/// Immutable construction dimensions in metres (one voxel is one metre).
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct TankSize {
    pub diameter: u8,
    pub height: u8,
}
impl Default for TankSize {
    fn default() -> Self {
        Self {
            diameter: 2,
            height: 3,
        }
    }
}
impl TankSize {
    pub fn valid(self) -> bool {
        (2..=6).contains(&self.diameter) && (3..=12).contains(&self.height)
    }
    pub fn size(self) -> [i32; 3] {
        [
            i32::from(self.diameter),
            i32::from(self.height),
            i32::from(self.diameter),
        ]
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub enum EquipmentKind {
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
}
impl EquipmentKind {
    pub fn configured_size(
        self,
        tank: Option<TankSize>,
        design: Option<&ColumnDesign>,
    ) -> [i32; 3] {
        match self {
            Self::Tank | Self::Vessel => tank.unwrap_or_default().size(),
            Self::Column | Self::RefluxColumn => design.map_or(self.size(), ColumnDesign::size),
            _ => self.size(),
        }
    }
    pub fn is_utility(self) -> bool {
        matches!(
            self,
            Self::Generator | Self::Cable | Self::WaterIntake | Self::WaterPurifier
        )
    }

    pub fn initial_utility(self) -> Option<UtilityInventory> {
        match self {
            Self::Generator => Some(UtilityInventory::Fuel(0)),
            Self::WaterPurifier => Some(UtilityInventory::DrinkingWater(0)),
            _ => None,
        }
    }

    pub fn is_column(self) -> bool {
        matches!(self, Self::Column | Self::RefluxColumn)
    }
    pub fn is_process_unit(self) -> bool {
        matches!(self, Self::Condenser | Self::Reboiler | Self::Tee)
    }
    pub fn has_thermal_control(self) -> bool {
        matches!(self, Self::HeatExchanger | Self::Condenser | Self::Reboiler)
    }
    /// Construction-only columns pause their connected process group.
    pub fn is_planning(self) -> bool {
        self.is_column()
    }
    pub fn axis_count(self) -> u8 {
        match self {
            Self::Tee => 12,
            Self::Pipe | Self::Pump | Self::Valve | Self::PipeRack => 3,
            _ => 1,
        }
    }
    pub fn item_id(self) -> &'static str {
        match self {
            Self::RefluxColumn => REFLUX_COLUMN_ITEM,
            Self::Condenser => CONDENSER_ITEM,
            Self::Reboiler => REBOILER_ITEM,
            Self::Tee => TEE_ITEM,
            Self::Column => COLUMN_ITEM,
            Self::Tank => TANK_ITEM,
            Self::Pipe => PIPE_ITEM,
            Self::Pump => PUMP_ITEM,
            Self::Valve => VALVE_ITEM,
            Self::Vessel => VESSEL_ITEM,
            Self::HeatExchanger => HEAT_EXCHANGER_ITEM,
            Self::PipeRack => PIPE_RACK_ITEM,
            Self::Generator => GENERATOR_ITEM,
            Self::Cable => CABLE_ITEM,
            Self::WaterIntake => WATER_INTAKE_ITEM,
            Self::WaterPurifier => WATER_PURIFIER_ITEM,
        }
    }
    pub const ALL: [Self; 16] = [
        Self::Column,
        Self::RefluxColumn,
        Self::Condenser,
        Self::Reboiler,
        Self::Tee,
        Self::Tank,
        Self::Pipe,
        Self::Pump,
        Self::Valve,
        Self::Vessel,
        Self::HeatExchanger,
        Self::PipeRack,
        Self::Generator,
        Self::Cable,
        Self::WaterIntake,
        Self::WaterPurifier,
    ];
    pub fn from_item(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.item_id() == id)
    }
    pub fn size(self) -> [i32; 3] {
        match self {
            Self::Column | Self::RefluxColumn => [2, 8, 2],
            Self::Condenser | Self::Reboiler => [3, 2, 3],
            Self::Tank | Self::Vessel => [2, 3, 2],
            Self::HeatExchanger => [2, 1, 3],
            Self::Pipe
            | Self::Pump
            | Self::Valve
            | Self::PipeRack
            | Self::Tee
            | Self::Generator
            | Self::Cable
            | Self::WaterIntake
            | Self::WaterPurifier => [1; 3],
        }
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct MaterialAmount {
    /// Stable material identifier, independent of display language.
    pub material: String,
    pub moles: f64,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub enum HeatControlMode {
    Off,
    Manual,
    OutletTemperature,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct ThermalSettings {
    pub mode: HeatControlMode,
    pub duty_fraction: f64,
    /// Temperature target on exchanger circuit A, in kelvin.
    pub target_temperature_k: f64,
}
impl Default for ThermalSettings {
    fn default() -> Self {
        Self {
            mode: HeatControlMode::Off,
            duty_fraction: 1.0,
            target_temperature_k: 330.0,
        }
    }
}
impl ThermalSettings {
    pub fn valid(&self) -> bool {
        self.duty_fraction.is_finite()
            && (0.0..=1.0).contains(&self.duty_fraction)
            && self.target_temperature_k.is_finite()
            && (250.0..=600.0).contains(&self.target_temperature_k)
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub enum ReadingQuality {
    Available,
    NoFlow,
    Unavailable,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub enum ControlState {
    Off,
    Manual,
    Regulating,
    Limited,
}

/// Derived observations. Component order is n-butane, n-pentane. Never persisted.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct ThermalReading {
    pub vapor_fraction: Option<f64>,
    pub liquid_moles: [f64; 2],
    pub vapor_moles: [f64; 2],
    /// Positive heat enters circuit A; circuit B receives its exact negative.
    pub heat_w: f64,
    pub inlet_temperature_k: [Option<f64>; 2],
    pub outlet_temperature_k: [Option<f64>; 2],
    pub flow_m3_s: [f64; 2],
    pub quality: ReadingQuality,
    pub control_state: ControlState,
    pub sampled_at_tick: u64,
}
impl ThermalReading {
    pub fn valid(&self) -> bool {
        self.vapor_fraction
            .is_none_or(|v| v.is_finite() && (0.0..=1.0).contains(&v))
            && self
                .liquid_moles
                .iter()
                .chain(&self.vapor_moles)
                .all(|v| v.is_finite() && (0.0..=1e12).contains(v))
            && self.heat_w.is_finite()
            && self.heat_w.abs() <= 1e15
            && self
                .inlet_temperature_k
                .iter()
                .chain(&self.outlet_temperature_k)
                .all(|v| v.is_none_or(|t| t.is_finite() && (0.0..=1e6).contains(&t)))
            && self
                .flow_m3_s
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1e9)
            && self.sampled_at_tick <= i64::MAX as u64
    }
}
impl Default for ThermalReading {
    fn default() -> Self {
        Self {
            vapor_fraction: None,
            liquid_moles: [0.0; 2],
            vapor_moles: [0.0; 2],
            heat_w: 0.0,
            inlet_temperature_k: [None; 2],
            outlet_temperature_k: [None; 2],
            flow_m3_s: [0.0; 2],
            quality: ReadingQuality::Unavailable,
            control_state: ControlState::Off,
            sampled_at_tick: 0,
        }
    }
}

/// Fuel is measured in millijoules, drinking water in whole servings.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UtilityInventory {
    Fuel(u64),
    DrinkingWater(u32),
}

impl UtilityInventory {
    pub fn is_empty(self) -> bool {
        matches!(self, Self::Fuel(0) | Self::DrinkingWater(0))
    }

    #[cfg(not(verus_keep_ghost))]
    fn valid_for(inventory: Option<Self>, kind: EquipmentKind) -> bool {
        use crate::utility::{GeneratorFuel, PurifierStock};
        match (kind, inventory) {
            (EquipmentKind::Generator, Some(Self::Fuel(mj))) => {
                GeneratorFuel::from_millijoules(mj).is_some()
            }
            (EquipmentKind::WaterPurifier, Some(Self::DrinkingWater(n))) => {
                PurifierStock::from_servings(n).is_some()
            }
            (EquipmentKind::Generator | EquipmentKind::WaterPurifier, _) => false,
            (_, other) => other.is_none(),
        }
    }
}

/// In-memory equipment; its layout is neither a message nor a save format.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
pub struct Equipment {
    pub id: u64,
    pub revision: u64,
    pub kind: EquipmentKind,
    pub origin: [i32; 3],
    /// Pipe direction: 0 = X, 1 = Y, 2 = Z. Tanks use 0.
    pub axis: u8,
    /// Explicit sorted faces: -X,+X,-Y,+Y,-Z,+Z. None keeps the legacy axis pair.
    /// Only ordinary pipes may carry these two ends; no branches are implied.
    pub pipe_ends: Option<[u8; 2]>,
    /// None retains the original 2 x 3 x 2 geometry. Only tanks and vessels use this.
    pub tank_size: Option<TankSize>,
    pub column_design: Option<ColumnDesign>,
    pub utility: Option<UtilityInventory>,
    pub contents: Vec<MaterialAmount>,
    pub internal_energy_j: f64,
    pub enabled: bool,
    /// Explicit opt-in for phase-change units and the bounded liquid splitter.
    /// Kept separate from legacy pump controls; migrated units start stopped.
    pub unit_enabled: bool,
    pub opening: f64,
    pub pump_reversed: bool,
    pub thermal: Option<ThermalSettings>,
    /// Derived presentation only; never persisted as an authoritative inventory.
    pub reading: Option<EquipmentReading>,
}

/// Derived process state. Keep the existing status strings at the snapshot
/// boundary, including the UTF-8 byte limit on a pause diagnostic.
pub enum OperatingState<'a> {
    Disconnected,
    Closed,
    Idle,
    Flowing,
    Paused(&'a str),
}

const STATUS_BYTES: usize = 96;

impl OperatingState<'_> {
    pub fn from_flow(rate: f64) -> Self {
        if rate == 0.0 {
            Self::Idle
        } else {
            Self::Flowing
        }
    }

    pub fn status(self) -> String {
        match self {
            Self::Disconnected => "disconnected".into(),
            Self::Closed => "closed".into(),
            Self::Idle => "idle".into(),
            Self::Flowing => "flowing".into(),
            Self::Paused(reason) => {
                let mut status = String::from("暂停：");
                for c in reason.chars() {
                    if status.len() + c.len_utf8() > STATUS_BYTES {
                        break;
                    }
                    status.push(c);
                }
                status
            }
        }
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(verus_keep_ghost), derive(Serialize, Deserialize))]
pub struct EquipmentReading {
    pub temperature_k: Option<f64>,
    pub pressure_pa: Option<f64>,
    pub volume_m3: f64,
    pub capacity_m3: f64,
    /// Tanks report net inflow; inline devices report positive flow from port 0
    /// to port 1 (legacy straight devices: negative axis to positive axis).
    pub flow_m3_s: f64,
    pub status: String,
    pub thermal: Option<ThermalReading>,
}
impl EquipmentReading {
    pub fn valid(&self) -> bool {
        self.temperature_k
            .is_none_or(|v| v.is_finite() && (0.0..=1e6).contains(&v))
            && self
                .pressure_pa
                .is_none_or(|v| v.is_finite() && (0.0..=1e12).contains(&v))
            && self.volume_m3.is_finite()
            && (0.0..=1e9).contains(&self.volume_m3)
            && self.capacity_m3.is_finite()
            && (0.0..=1e9).contains(&self.capacity_m3)
            && self.flow_m3_s.is_finite()
            && self.flow_m3_s.abs() <= 1e9
            && self.status.len() <= STATUS_BYTES
            && self.thermal.as_ref().is_none_or(ThermalReading::valid)
    }
}
impl Equipment {
    /// Empty inventory and inactive controls before applying placement details.
    /// Callers supply the revision, orientation and any required column design
    /// before validating a new installation.
    pub fn empty(id: u64, kind: EquipmentKind, origin: [i32; 3]) -> Self {
        Self {
            id,
            revision: 0,
            kind,
            origin,
            axis: 0,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            utility: kind.initial_utility(),
            contents: Vec::new(),
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            opening: 1.0,
            pump_reversed: false,
            thermal: kind.has_thermal_control().then(Default::default),
            reading: None,
        }
    }

    pub fn tank_size_or_default(&self) -> TankSize {
        self.tank_size.unwrap_or_default()
    }
    pub fn size(&self) -> [i32; 3] {
        self.kind
            .configured_size(self.tank_size, self.column_design.as_ref())
    }
    #[cfg(not(verus_keep_ghost))]
    pub fn valid(&self) -> bool {
        let size = self.size();
        self.id != 0
            && self.id <= i64::MAX as u64
            && self.revision <= i64::MAX as u64
            && self.axis < self.kind.axis_count()
            && UtilityInventory::valid_for(self.utility, self.kind)
            && (!self.kind.is_utility()
                || (self.contents.is_empty()
                    && self.internal_energy_j == 0.0
                    && self.opening == 1.0
                    && !self.pump_reversed
                    && (self.kind != EquipmentKind::Cable || !self.enabled)
                    && self.reading.as_ref().is_none_or(|r| {
                        r.thermal.is_none()
                            && r.temperature_k.is_none()
                            && r.pressure_pa.is_none()
                            && r.volume_m3 == 0.0
                            && r.capacity_m3 == 0.0
                            && r.flow_m3_s == 0.0
                    })))
            && self.tank_size.is_none_or(|size| {
                matches!(self.kind, EquipmentKind::Tank | EquipmentKind::Vessel) && size.valid()
            })
            && match (&self.column_design, self.kind) {
                (Some(design), kind) if kind.is_column() => {
                    design.valid()
                        && self.axis == 0
                        && self.contents.is_empty()
                        && self.internal_energy_j == 0.0
                }
                (None, kind) => !kind.is_column(),
                _ => false,
            }
            && (self.kind != EquipmentKind::PipeRack || self.axis != 1)
            && (!(self.kind.is_planning()
                || matches!(self.kind, EquipmentKind::Condenser | EquipmentKind::Tee))
                || (self.contents.is_empty() && self.internal_energy_j == 0.0))
            && (!self.unit_enabled || self.kind.is_process_unit())
            && match (self.kind, self.pipe_ends) {
                (EquipmentKind::Pipe, Some([a, b])) => a < b && b < 6,
                (_, None) => true,
                _ => false,
            }
            && (!matches!(
                self.kind,
                EquipmentKind::Tank | EquipmentKind::Vessel | EquipmentKind::HeatExchanger
            ) || self.axis == 0)
            && crate::valid_voxel(self.origin)
            && self.origin[1] > 0
            && (0..3).all(|i| {
                self.origin[i].checked_add(size[i] - 1).is_some_and(|last| {
                    let mut corner = self.origin;
                    corner[i] = last;
                    crate::valid_voxel(corner)
                })
            })
            && self.internal_energy_j.is_finite()
            && self.internal_energy_j.abs() <= 1e18
            && self.opening.is_finite()
            && (0.0..=1.0).contains(&self.opening)
            && match (&self.thermal, self.kind) {
                (Some(settings), kind) if kind.has_thermal_control() => settings.valid(),
                (None, kind) => !kind.has_thermal_control(),
                _ => false,
            }
            && self.reading.as_ref().is_none_or(EquipmentReading::valid)
            && self.contents.len() <= MAX_MATERIAL_COMPONENTS
            && self.contents.iter().enumerate().all(|(index, component)| {
                !component.material.is_empty()
                    && component.material.len() <= 64
                    && component
                        .material
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b":_./-".contains(&c))
                    && component.moles.is_finite()
                    && component.moles > 0.0
                    && component.moles <= 1e12
                    && !self.contents[..index]
                        .iter()
                        .any(|earlier| earlier.material == component.material)
            })
    }
    pub fn is_empty(&self) -> bool {
        self.contents.is_empty() && self.utility.is_none_or(UtilityInventory::is_empty)
    }
}

/// Only immutable construction facts can invalidate a port graph or collision shape.
/// Deliberately excludes mutable controls, material inventories and observations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquipmentGeometry {
    pub origin: [i32; 3],
    pub shape: EquipmentShape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquipmentShape {
    Tank(TankSize),
    Vessel(TankSize),
    Pipe {
        axis: u8,
        ends: Option<[u8; 2]>,
    },
    Pump(u8),
    Valve(u8),
    PipeRack(u8),
    Tee(u8),
    Generator,
    Cable,
    WaterIntake,
    WaterPurifier,
    HeatExchanger,
    Condenser,
    Reboiler,
    Column {
        reflux: bool,
        diameter: u8,
        trays: u8,
        feed_tray: u8,
    },
}

impl Equipment {
    /// A geometry key, not validation. Unconfigured placement previews use
    /// the default dimensions; authoritative columns still require a design.
    pub fn geometry(&self) -> EquipmentGeometry {
        use EquipmentKind as K;
        use EquipmentShape as S;
        let shape = match self.kind {
            K::Tank => S::Tank(self.tank_size_or_default()),
            K::Vessel => S::Vessel(self.tank_size_or_default()),
            K::Pipe => S::Pipe {
                axis: self.axis,
                ends: self.pipe_ends,
            },
            K::Pump => S::Pump(self.axis),
            K::Valve => S::Valve(self.axis),
            K::PipeRack => S::PipeRack(self.axis),
            K::Tee => S::Tee(self.axis),
            K::Generator => S::Generator,
            K::Cable => S::Cable,
            K::WaterIntake => S::WaterIntake,
            K::WaterPurifier => S::WaterPurifier,
            K::HeatExchanger => S::HeatExchanger,
            K::Condenser => S::Condenser,
            K::Reboiler => S::Reboiler,
            K::Column | K::RefluxColumn => {
                let (diameter, trays, feed_tray) = self
                    .column_design
                    .as_ref()
                    .map_or((2, 6, 3), |d| (d.diameter, d.spec.trays, d.spec.feed_tray));
                S::Column {
                    reflux: self.kind == K::RefluxColumn,
                    diameter,
                    trays,
                    feed_tray,
                }
            }
        };
        EquipmentGeometry {
            origin: self.origin,
            shape,
        }
    }
}

#[cfg(test)]
mod operating_state_tests {
    use super::OperatingState;

    #[test]
    fn snapshot_labels_and_pause_byte_limit_are_stable() {
        assert_eq!(OperatingState::Disconnected.status(), "disconnected");
        assert_eq!(OperatingState::Closed.status(), "closed");
        assert_eq!(OperatingState::from_flow(-0.0).status(), "idle");
        assert_eq!(OperatingState::from_flow(-0.001).status(), "flowing");
        let status = OperatingState::Paused(&"🙂".repeat(40)).status();
        assert!(
            status == format!("暂停：{}", "🙂".repeat(21)),
            "Paused status was not truncated at the expected character boundary"
        );
    }
}
