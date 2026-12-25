//! Flat, ordered device record introduced in protocol 34. Domain layout may evolve independently.
pub use exa_model::equipment::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UtilitySnapshot {
    Fuel(u64),
    DrinkingWater(u32),
}

impl From<UtilityInventory> for UtilitySnapshot {
    fn from(value: UtilityInventory) -> Self {
        match value {
            UtilityInventory::Fuel(mj) => Self::Fuel(mj),
            UtilityInventory::DrinkingWater(n) => Self::DrinkingWater(n),
        }
    }
}

impl From<UtilitySnapshot> for UtilityInventory {
    fn from(value: UtilitySnapshot) -> Self {
        match value {
            UtilitySnapshot::Fuel(mj) => Self::Fuel(mj),
            UtilitySnapshot::DrinkingWater(n) => Self::DrinkingWater(n),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EquipmentSnapshot {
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
    pub utility: Option<UtilitySnapshot>,
}

impl From<Equipment> for EquipmentSnapshot {
    fn from(value: Equipment) -> Self {
        Self {
            id: value.id,
            revision: value.revision,
            kind: value.kind,
            origin: value.origin,
            axis: value.axis,
            pipe_ends: value.pipe_ends,
            tank_size: value.tank_size,
            column_design: value.column_design,
            contents: value.contents,
            internal_energy_j: value.internal_energy_j,
            enabled: value.enabled,
            unit_enabled: value.unit_enabled,
            opening: value.opening,
            pump_reversed: value.pump_reversed,
            thermal: value.thermal,
            reading: value.reading,
            utility: value.utility.map(Into::into),
        }
    }
}

impl EquipmentSnapshot {
    fn into_device(self) -> Equipment {
        let value = self;
        Equipment {
            id: value.id,
            revision: value.revision,
            kind: value.kind,
            origin: value.origin,
            axis: value.axis,
            pipe_ends: value.pipe_ends,
            tank_size: value.tank_size,
            column_design: value.column_design,
            contents: value.contents,
            internal_energy_j: value.internal_energy_j,
            enabled: value.enabled,
            unit_enabled: value.unit_enabled,
            opening: value.opening,
            pump_reversed: value.pump_reversed,
            thermal: value.thermal,
            reading: value.reading,
            utility: value.utility.map(Into::into),
        }
    }

    pub fn valid(&self) -> bool {
        self.clone().into_device().valid()
    }
    pub fn size(&self) -> [i32; 3] {
        self.kind
            .configured_size(self.tank_size, self.column_design.as_ref())
    }
    pub fn tank_size_or_default(&self) -> TankSize {
        self.tank_size.unwrap_or_default()
    }
    pub fn is_empty(&self) -> bool {
        self.contents.is_empty()
            && self
                .utility
                .is_none_or(|s| UtilityInventory::from(s).is_empty())
    }
}

impl TryFrom<EquipmentSnapshot> for Equipment {
    type Error = &'static str;
    fn try_from(snapshot: EquipmentSnapshot) -> Result<Self, Self::Error> {
        let device = snapshot.into_device();
        device
            .valid()
            .then_some(device)
            .ok_or("invalid equipment record")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum EquipmentCommand {
    SetUnitEnabled {
        request_id: u64,
        id: u64,
        revision: u64,
        yaw: f32,
        pitch: f32,
        enabled: bool,
    },
    CheckAssembly {
        request_id: u64,
        id: u64,
        revision: u64,
        yaw: f32,
        pitch: f32,
    },
    BeginPipe {
        request_id: u64,
        yaw: f32,
        pitch: f32,
    },
    LayPipe {
        request_id: u64,
        start: PipeAnchor,
        end: PipeAnchor,
        cells: Vec<[i32; 3]>,
        yaw: f32,
        pitch: f32,
        inventory_revision: u64,
    },
    CancelPipe {
        request_id: u64,
    },
    ConfigureThermal {
        id: u64,
        revision: u64,
        yaw: f32,
        pitch: f32,
        settings: ThermalSettings,
    },
    Place {
        target: [i32; 3],
        yaw: f32,
        pitch: f32,
        kind: EquipmentKind,
        axis: u8,
        tank_size: Option<TankSize>,
        column_design: Option<ColumnDesign>,
        inventory_revision: u64,
        slot: u8,
    },
    Remove {
        id: u64,
        revision: u64,
        yaw: f32,
        pitch: f32,
        inventory_revision: u64,
    },
    Configure {
        id: u64,
        revision: u64,
        yaw: f32,
        pitch: f32,
        enabled: bool,
        opening: f64,
        pump_reversed: bool,
    },
    Utility(crate::UtilityRequest),
}

/// Result of checking a device's physical construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssemblyStatus {
    Complete,
    Incomplete,
    Stale,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssemblyLine {
    /// Logical inspection line, not necessarily a port on the master device.
    pub port: u8,
    pub tank_id: Option<u64>,
    pub pump_id: Option<u64>,
    pub valve_id: Option<u64>,
    pub valid: bool,
    pub message: String,
}

/// An on-demand structural observation, not a persisted machine or a process solve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssemblyReport {
    pub request_id: u64,
    pub master_id: u64,
    pub master_kind: EquipmentKind,
    pub status: AssemblyStatus,
    pub lines: Vec<AssemblyLine>,
    pub message: String,
}
impl AssemblyReport {
    pub fn valid(&self) -> bool {
        let valid_id = |id| id > 0 && id <= i64::MAX as u64;
        let line_count = match self.master_kind {
            EquipmentKind::HeatExchanger => 4,
            EquipmentKind::Column => 3,
            EquipmentKind::RefluxColumn => 9,
            _ => return false,
        };
        valid_id(self.request_id)
            && valid_id(self.master_id)
            && self.message.len() <= 256
            && self.lines.len() <= line_count
            && self.lines.iter().enumerate().all(|(index, line)| {
                usize::from(line.port) < line_count
                    && !self.lines[..index]
                        .iter()
                        .any(|earlier| earlier.port == line.port)
                    && line.tank_id.is_none_or(valid_id)
                    && line.pump_id.is_none_or(valid_id)
                    && line.valve_id.is_none_or(valid_id)
                    && line.message.len() <= 256
            })
            && match self.status {
                AssemblyStatus::Complete => {
                    self.lines.len() == line_count && self.lines.iter().all(|line| line.valid)
                }
                AssemblyStatus::Incomplete => {
                    self.lines.len() == line_count && self.lines.iter().any(|line| !line.valid)
                }
                AssemblyStatus::Stale | AssemblyStatus::Rejected => true,
            }
    }
}

/// A validated interface of an existing device. New route cells exclude anchors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PipeRouteStage {
    Started,
    Laid,
    Cancelled,
    Rejected,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PipeRouteReply {
    pub request_id: u64,
    pub stage: PipeRouteStage,
    pub anchor: Option<PipeAnchor>,
    pub message: String,
}
impl PipeRouteReply {
    pub fn valid(&self) -> bool {
        self.request_id > 0
            && self.request_id <= i64::MAX as u64
            && self.anchor.is_none_or(PipeAnchor::valid)
            && self.message.len() <= 256
            && match self.stage {
                PipeRouteStage::Started => self.anchor.is_some(),
                PipeRouteStage::Laid | PipeRouteStage::Cancelled => self.anchor.is_none(),
                PipeRouteStage::Rejected => true,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflux_components_preserve_geometry_and_bound_operating_facts() {
        for kind in [
            EquipmentKind::RefluxColumn,
            EquipmentKind::Condenser,
            EquipmentKind::Reboiler,
            EquipmentKind::Tee,
        ] {
            let mut d = tank();
            d.kind = kind;
            d.contents.clear();
            d.internal_energy_j = 0.0;
            d.column_design = kind.is_column().then(ColumnDesign::default);
            d.thermal = kind.has_thermal_control().then(Default::default);
            assert_eq!(EquipmentKind::from_item(kind.item_id()), Some(kind));
            for axis in 0..kind.axis_count() {
                d.axis = axis;
                assert!(d.valid(), "{kind:?} {axis}");
                assert_eq!(
                    rmp_serde::from_slice::<EquipmentSnapshot>(&rmp_serde::to_vec(&d).unwrap())
                        .unwrap(),
                    d
                );
            }
            d.axis = kind.axis_count();
            assert!(!d.valid());
            d.axis = 0;
            d.contents = tank().contents;
            assert_eq!(d.valid(), kind == EquipmentKind::Reboiler);
            d.contents.clear();
            d.internal_energy_j = 1.0;
            assert_eq!(d.valid(), kind == EquipmentKind::Reboiler);
            d.internal_energy_j = 0.0;
            d.thermal = Some(Default::default());
            assert_eq!(d.valid(), kind.has_thermal_control());
            d.thermal = None;
            assert_eq!(d.valid(), !kind.has_thermal_control());
            d.thermal = kind.has_thermal_control().then(Default::default);
            d.unit_enabled = true;
            assert_eq!(d.valid(), kind.is_process_unit());
            d.unit_enabled = false;
            d.origin[1] = crate::WORLD_HEIGHT - d.size()[1];
            assert!(d.valid());
            d.origin[1] += 1;
            assert!(!d.valid());
        }
        let anchor = PipeAnchor {
            id: 1,
            revision: 0,
            port: 4,
        };
        assert!(anchor.valid());
        assert!(!PipeAnchor { port: 5, ..anchor }.valid());
        let mut report = AssemblyReport {
            request_id: 1,
            master_id: 1,
            master_kind: EquipmentKind::RefluxColumn,
            status: AssemblyStatus::Complete,
            lines: (0..9)
                .map(|port| AssemblyLine {
                    port,
                    tank_id: None,
                    pump_id: None,
                    valve_id: None,
                    valid: true,
                    message: String::new(),
                })
                .collect(),
            message: String::new(),
        };
        assert!(report.valid());
        report.lines.pop();
        assert!(!report.valid());
    }

    #[test]
    fn column_construction_facts_are_bounded_and_roundtrip_without_process_results() {
        let mut d = tank();
        d.kind = EquipmentKind::Column;
        d.contents.clear();
        d.internal_energy_j = 0.0;
        assert!(!d.valid());
        let mut design = ColumnDesign::default();
        for diameter in 2..=6 {
            for trays in [2, 12] {
                for feed in [1, trays] {
                    design.diameter = diameter;
                    design.spec.trays = trays;
                    design.spec.feed_tray = feed;
                    d.column_design = Some(design.clone());
                    assert!(d.valid());
                    assert_eq!(
                        d.size(),
                        [
                            i32::from(diameter),
                            i32::from(trays) + 2,
                            i32::from(diameter)
                        ]
                    );
                    let bytes = rmp_serde::to_vec(&d).unwrap();
                    assert_eq!(
                        rmp_serde::from_slice::<EquipmentSnapshot>(&bytes).unwrap(),
                        d
                    );
                }
            }
        }
        d.internal_energy_j = 1.0;
        assert!(!d.valid());
        d.internal_energy_j = 0.0;
        d.contents = tank().contents;
        assert!(!d.valid());
        d.contents.clear();
        d.kind = EquipmentKind::Vessel;
        assert!(!d.valid());
        d.kind = EquipmentKind::Column;
        d.column_design.as_mut().unwrap().thermo_revision = "unknown".into();
        assert!(!d.valid());
        d.column_design.as_mut().unwrap().spec.trays = u8::MAX;
        assert_eq!(d.size()[1], 257);
        assert!(!d.valid());
        design.spec.trays = 6;
        design.spec.feed_tray = 7;
        assert!(!design.valid());
        design.spec.feed_tray = 3;
        design.spec.feed_mol_s = f64::NAN;
        assert!(!design.valid());
    }

    fn tank() -> EquipmentSnapshot {
        EquipmentSnapshot {
            id: 1,
            revision: 0,
            kind: EquipmentKind::Tank,
            origin: [-1, 1, -1],
            axis: 0,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            contents: vec![MaterialAmount {
                material: "icheme:water".into(),
                moles: 55.5,
            }],
            internal_energy_j: 1000.0,
            enabled: false,
            unit_enabled: false,
            utility: None,
            opening: 1.0,
            pump_reversed: false,
            thermal: None,
            reading: None,
        }
    }
    #[test]
    fn utility_inventory_roundtrips_and_rejects_invalid_snapshots() {
        use exa_model::utility::{GENERATOR_CAPACITY_MILLIJOULES, PURIFIER_CAPACITY};
        use UtilitySnapshot::{DrinkingWater, Fuel};
        for (kind, stock, bad) in [
            (
                EquipmentKind::Generator,
                Some(Fuel(GENERATOR_CAPACITY_MILLIJOULES)),
                Some(Fuel(GENERATOR_CAPACITY_MILLIJOULES + 1)),
            ),
            (
                EquipmentKind::WaterPurifier,
                Some(DrinkingWater(PURIFIER_CAPACITY)),
                Some(DrinkingWater(PURIFIER_CAPACITY + 1)),
            ),
            (EquipmentKind::WaterIntake, None, Some(DrinkingWater(0))),
            (EquipmentKind::Cable, None, Some(Fuel(0))),
        ] {
            let mut d = tank();
            d.kind = kind;
            d.contents.clear();
            d.internal_energy_j = 0.0;
            d.utility = kind.initial_utility().map(Into::into);
            assert!(d.valid() && d.is_empty());
            d.enabled = kind != EquipmentKind::Cable;
            d.utility = stock;
            let bytes = rmp_serde::to_vec(&d).unwrap();
            let decoded: EquipmentSnapshot = rmp_serde::from_slice(&bytes).unwrap();
            let device = Equipment::try_from(decoded).unwrap();
            assert_eq!(d.is_empty(), stock.is_none());
            assert_eq!(device.is_empty(), d.is_empty());
            assert_eq!(EquipmentSnapshot::from(device), d);
            let reject = |s: EquipmentSnapshot| {
                assert!(!s.valid());
                assert!(Equipment::try_from(s).is_err());
            };
            for utility in [bad, None, Some(Fuel(0)), Some(DrinkingWater(0))] {
                if utility != kind.initial_utility().map(Into::into) {
                    reject(EquipmentSnapshot {
                        utility,
                        ..d.clone()
                    });
                }
            }
            if kind == EquipmentKind::Cable {
                reject(EquipmentSnapshot {
                    enabled: true,
                    ..d.clone()
                });
            }
            reject(EquipmentSnapshot {
                axis: 1,
                ..d.clone()
            });
            reject(EquipmentSnapshot {
                unit_enabled: true,
                ..d.clone()
            });
            reject(EquipmentSnapshot {
                opening: 0.5,
                ..d.clone()
            });
            reject(EquipmentSnapshot {
                pump_reversed: true,
                ..d.clone()
            });
            reject(EquipmentSnapshot {
                thermal: Some(Default::default()),
                ..d.clone()
            });
            reject(EquipmentSnapshot {
                pipe_ends: Some([0, 1]),
                ..d.clone()
            });
            reject(EquipmentSnapshot {
                internal_energy_j: 1.0,
                ..d.clone()
            });
            reject(EquipmentSnapshot {
                contents: tank().contents,
                ..d
            });
        }
        assert!(!EquipmentSnapshot {
            utility: Some(Fuel(0)),
            ..tank()
        }
        .valid());
    }

    #[test]
    fn v34_field_order_and_checked_domain_conversion() {
        let mut d = tank();
        d.kind = EquipmentKind::Vessel;
        d.tank_size = Some(TankSize {
            diameter: 4,
            height: 7,
        });
        d.contents[0].material = "unknown:preserve".into();
        d.internal_energy_j = -456.25;
        d.revision = 314;
        // The first sixteen fields have been stable since v21.
        let legacy = (
            d.id,
            d.revision,
            d.kind,
            d.origin,
            d.axis,
            d.pipe_ends,
            d.tank_size,
            &d.column_design,
            &d.contents,
            d.internal_energy_j,
            d.enabled,
            d.unit_enabled,
            d.opening,
            d.pump_reversed,
            &d.thermal,
            &d.reading,
        );
        let mut bytes = rmp_serde::to_vec(&legacy).unwrap();
        assert_eq!(&bytes[..3], &[0xdc, 0, 16]);
        assert!(rmp_serde::from_slice::<EquipmentSnapshot>(&bytes).is_err());
        bytes[2] = 17;
        bytes.push(0xc0); // v34 appends a required inventory field, nil for legacy kinds.
        let snapshot: EquipmentSnapshot = rmp_serde::from_slice(&bytes).unwrap();
        let device = Equipment::try_from(snapshot).unwrap();
        assert_eq!(
            device.geometry().shape,
            EquipmentShape::Vessel(d.tank_size.unwrap())
        );
        let wire = EquipmentSnapshot::from(device);
        assert_eq!(wire, d);
        assert_eq!(rmp_serde::to_vec(&wire).unwrap(), bytes);
        d.pipe_ends = Some([0, 3]);
        assert!(Equipment::try_from(d).is_err());
    }

    #[test]
    fn equipment_wire_roundtrip_and_invalid_facts() {
        let state = crate::ServerMessage::EquipmentState {
            revision: 9,
            devices: vec![tank()],
        };
        assert_eq!(
            rmp_serde::from_slice::<crate::ServerMessage>(&rmp_serde::to_vec(&state).unwrap())
                .unwrap(),
            state
        );
        for command in [
            EquipmentCommand::SetUnitEnabled {
                request_id: 1,
                id: 4,
                revision: 3,
                yaw: 0.0,
                pitch: 0.0,
                enabled: true,
            },
            EquipmentCommand::Place {
                target: [-1, 0, -1],
                yaw: 0.0,
                pitch: -0.5,
                kind: EquipmentKind::Tank,
                axis: 0,
                tank_size: None,
                column_design: None,
                inventory_revision: 7,
                slot: 1,
            },
            EquipmentCommand::CheckAssembly {
                request_id: 1,
                id: 2,
                revision: 3,
                yaw: 0.0,
                pitch: 0.0,
            },
            EquipmentCommand::Remove {
                id: 1,
                revision: 0,
                yaw: 0.0,
                pitch: 0.0,
                inventory_revision: 8,
            },
            EquipmentCommand::Configure {
                id: 1,
                revision: 2,
                yaw: 0.0,
                pitch: 0.0,
                enabled: true,
                opening: 0.5,
                pump_reversed: true,
            },
            EquipmentCommand::ConfigureThermal {
                id: 2,
                revision: 3,
                yaw: 0.0,
                pitch: 0.0,
                settings: ThermalSettings {
                    mode: HeatControlMode::OutletTemperature,
                    ..Default::default()
                },
            },
        ] {
            let message = crate::ClientMessage::Equipment(0, command);
            assert_eq!(
                rmp_serde::from_slice::<crate::ClientMessage>(
                    &rmp_serde::to_vec(&message).unwrap()
                )
                .unwrap(),
                message
            );
        }
        assert!(tank().valid());
        let mut invalid = tank();
        invalid.contents[0].moles = f64::NAN;
        assert!(!invalid.valid());
        invalid = tank();
        invalid.contents.push(invalid.contents[0].clone());
        assert!(!invalid.valid());
        invalid = tank();
        invalid.origin[0] = crate::WORLD_LIMIT - 1;
        assert!(!invalid.valid());
        invalid = tank();
        invalid.axis = 1;
        assert!(!invalid.valid());
    }

    #[test]
    fn tank_dimensions_are_bounded_and_preserve_legacy_default() {
        let mut device = tank();
        assert_eq!(device.size(), [2, 3, 2]);
        device.tank_size = Some(TankSize::default());
        assert_eq!(device.size(), [2, 3, 2]);
        for kind in [EquipmentKind::Tank, EquipmentKind::Vessel] {
            device.kind = kind;
            for diameter in 2..=6 {
                for height in 3..=12 {
                    device.tank_size = Some(TankSize { diameter, height });
                    assert!(device.valid());
                    assert_eq!(
                        rmp_serde::from_slice::<EquipmentSnapshot>(
                            &rmp_serde::to_vec(&device).unwrap()
                        )
                        .unwrap(),
                        device
                    );
                }
            }
        }
        for (diameter, height) in [(0, 3), (1, 3), (7, 3), (2, 2), (2, 13), (255, 255)] {
            device.tank_size = Some(TankSize { diameter, height });
            assert!(!device.valid());
        }
        device.tank_size = Some(TankSize {
            diameter: 6,
            height: 12,
        });
        device.origin[0] = crate::WORLD_LIMIT - 5;
        assert!(!device.valid());
        device.origin = [0, 1, 0];
        device.kind = EquipmentKind::Pipe;
        assert!(!device.valid());
    }

    #[test]
    fn assembly_reports_validate_bounded_complete_and_incomplete_lines() {
        let mut report = AssemblyReport {
            request_id: 1,
            master_id: 2,
            master_kind: EquipmentKind::HeatExchanger,
            status: AssemblyStatus::Complete,
            lines: (0..4)
                .map(|port| AssemblyLine {
                    port,
                    tank_id: Some(u64::from(port) + 3),
                    pump_id: None,
                    valve_id: Some(8),
                    valid: true,
                    message: "connected".into(),
                })
                .collect(),
            message: "complete".into(),
        };
        assert!(report.valid());
        let message = crate::ServerMessage::AssemblyReport(report.clone());
        assert_eq!(
            rmp_serde::from_slice::<crate::ServerMessage>(&rmp_serde::to_vec(&message).unwrap())
                .unwrap(),
            message
        );
        report.lines[0].valid = false;
        assert!(!report.valid());
        report.status = AssemblyStatus::Incomplete;
        assert!(report.valid());
        report.lines[1].port = 0;
        assert!(!report.valid());
        report.lines[1].port = 1;
        report.lines[0].tank_id = Some(0);
        assert!(!report.valid());
        report.lines[0].tank_id = None;
        report.lines[0].message = "x".repeat(257);
        assert!(!report.valid());
        report.lines.clear();
        assert!(!report.valid());
        report.status = AssemblyStatus::Stale;
        assert!(report.valid());
        report.status = AssemblyStatus::Rejected;
        assert!(report.valid());
        report.master_id = 0;
        assert!(!report.valid());
    }

    #[test]
    fn pipe_faces_and_route_replies_are_bounded_and_roundtrip() {
        let mut pipe = tank();
        pipe.kind = EquipmentKind::Pipe;
        pipe.contents.clear();
        for a in 0..6 {
            for b in a + 1..6 {
                pipe.pipe_ends = Some([a, b]);
                assert!(pipe.valid());
            }
        }
        for ends in [[0, 0], [2, 1], [0, 6]] {
            pipe.pipe_ends = Some(ends);
            assert!(!pipe.valid());
        }
        pipe.pipe_ends = Some([0, 1]);
        pipe.kind = EquipmentKind::Pump;
        assert!(!pipe.valid());
        pipe.pipe_ends = None;
        pipe.kind = EquipmentKind::PipeRack;
        pipe.axis = 1;
        assert!(!pipe.valid());
        pipe.axis = 2;
        assert!(pipe.valid());
        let anchor = PipeAnchor {
            id: 1,
            revision: 2,
            port: 0,
        };
        let reply = PipeRouteReply {
            request_id: 1,
            stage: PipeRouteStage::Started,
            anchor: Some(anchor),
            message: "起点已确认".into(),
        };
        assert!(reply.valid());
        let message = crate::ServerMessage::PipeRouteReply(reply.clone());
        assert_eq!(
            rmp_serde::from_slice::<crate::ServerMessage>(&rmp_serde::to_vec(&message).unwrap())
                .unwrap(),
            message
        );
        assert!(!PipeRouteReply {
            anchor: None,
            ..reply.clone()
        }
        .valid());
        assert!(!PipeRouteReply {
            request_id: 0,
            ..reply.clone()
        }
        .valid());
        assert!(!PipeRouteReply {
            message: "x".repeat(257),
            ..reply
        }
        .valid());
        for command in [
            EquipmentCommand::BeginPipe {
                request_id: 1,
                yaw: 0.0,
                pitch: 0.0,
            },
            EquipmentCommand::LayPipe {
                request_id: 2,
                start: anchor,
                end: PipeAnchor { id: 2, ..anchor },
                cells: (0..MAX_PIPE_ROUTE).map(|x| [x as i32, 2, 0]).collect(),
                yaw: 0.0,
                pitch: 0.0,
                inventory_revision: 7,
            },
            EquipmentCommand::CancelPipe { request_id: 3 },
        ] {
            assert_eq!(
                rmp_serde::from_slice::<EquipmentCommand>(&rmp_serde::to_vec(&command).unwrap())
                    .unwrap(),
                command
            );
        }
    }

    #[test]
    fn maximum_equipment_message_fits_transport_frame() {
        let mut devices = Vec::with_capacity(MAX_EQUIPMENT);
        for i in 0..MAX_EQUIPMENT {
            let mut device = tank();
            device.id = i as u64 + 1;
            device.revision = i64::MAX as u64;
            device.contents = (0..MAX_MATERIAL_COMPONENTS)
                .map(|component| MaterialAmount {
                    material: format!("{component:064}"),
                    moles: 1e12,
                })
                .collect();
            device.internal_energy_j = 1e18;
            device.kind = EquipmentKind::HeatExchanger;
            device.thermal = Some(ThermalSettings {
                mode: HeatControlMode::OutletTemperature,
                ..Default::default()
            });
            device.reading = Some(EquipmentReading {
                temperature_k: Some(1e6),
                pressure_pa: Some(1e12),
                volume_m3: 1e9,
                capacity_m3: 1e9,
                flow_m3_s: 1e9,
                status: "x".repeat(96),
                thermal: Some(ThermalReading {
                    vapor_fraction: Some(0.5),
                    liquid_moles: [1e12; 2],
                    vapor_moles: [1e12; 2],
                    heat_w: 1e15,
                    inlet_temperature_k: [Some(1e6); 2],
                    outlet_temperature_k: [Some(1e6); 2],
                    flow_m3_s: [1e9; 2],
                    quality: ReadingQuality::Unavailable,
                    control_state: ControlState::Regulating,
                    sampled_at_tick: i64::MAX as u64,
                }),
            });
            assert!(device.valid());
            devices.push(device);
        }
        let bytes = rmp_serde::to_vec(&crate::ServerMessage::EquipmentState {
            revision: i64::MAX as u64,
            devices: devices.clone(),
        })
        .unwrap();
        assert!(bytes.len() < 1_048_576, "{} bytes", bytes.len());
        for device in &mut devices {
            device.kind = EquipmentKind::Column;
            device.thermal = None;
            device.contents.clear();
            device.internal_energy_j = 0.0;
            device.column_design = Some(ColumnDesign::default());
            assert!(device.valid());
        }
        let bytes = rmp_serde::to_vec(&crate::ServerMessage::EquipmentState {
            revision: i64::MAX as u64,
            devices,
        })
        .unwrap();
        assert!(bytes.len() < 1_048_576, "{} column bytes", bytes.len());
    }
}
