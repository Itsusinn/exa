use super::{placement_origin_configured, WorldHit};
use exa_model::{ColumnDesign, Equipment, EquipmentKind, TankSize};

/// Construction inputs shared by placement previews and authoritative edits.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub kind: EquipmentKind,
    pub axis: u8,
    pub tank_size: Option<TankSize>,
    pub column_design: Option<ColumnDesign>,
}

impl Placement {
    /// Preserve the supplied configuration for the caller's `Equipment::valid` check.
    pub fn at(self, hit: WorldHit, id: u64, revision: u64) -> Equipment {
        let origin = placement_origin_configured(
            hit,
            self.kind,
            self.tank_size,
            self.column_design.as_ref(),
        );
        self.at_origin(origin, None, id, revision)
    }

    pub(super) fn at_origin(
        self,
        origin: [i32; 3],
        pipe_ends: Option<[u8; 2]>,
        id: u64,
        revision: u64,
    ) -> Equipment {
        Equipment {
            id,
            revision,
            kind: self.kind,
            origin,
            axis: self.axis,
            pipe_ends,
            tank_size: self.tank_size,
            column_design: self.column_design,
            utility: self.kind.initial_utility(),
            contents: Vec::new(),
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            opening: 1.0,
            pump_reversed: false,
            thermal: self.kind.has_thermal_control().then(Default::default),
            reading: None,
        }
    }
}

/// Keep both route faces in their supplied order for validation.
pub fn routed_pipe(origin: [i32; 3], pipe_ends: [u8; 2], id: u64, revision: u64) -> Equipment {
    Placement {
        kind: EquipmentKind::Pipe,
        axis: pipe_ends[0] / 2,
        tank_size: None,
        column_design: None,
    }
    .at_origin(origin, Some(pipe_ends), id, revision)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_model::{EquipmentKind::*, ThermalSettings, UtilityInventory};

    const HIT: WorldHit = WorldHit {
        position: [-17, 30, -1],
        normal: [0, 1, 0],
        equipment: None,
        distance: 1.0,
    };

    #[test]
    fn every_kind_starts_empty_with_its_configured_controls() {
        for kind in EquipmentKind::ALL {
            for axis in 0..kind.axis_count() {
                if kind == PipeRack && axis == 1 {
                    continue;
                }
                let placement = Placement {
                    kind,
                    axis,
                    tank_size: matches!(kind, Tank | Vessel).then_some(TankSize {
                        diameter: 5,
                        height: 12,
                    }),
                    column_design: kind.is_column().then(|| ColumnDesign {
                        diameter: 6,
                        ..Default::default()
                    }),
                };
                let device = placement.clone().at(HIT, 37, 13);
                assert!(device.valid(), "{kind:?} axis {axis}");
                assert_eq!((device.id, device.revision), (37, 13));
                assert_eq!((device.kind, device.axis), (kind, axis));
                assert_eq!(device.pipe_ends, None);
                assert_eq!(device.tank_size, placement.tank_size);
                assert_eq!(device.column_design, placement.column_design);
                assert_eq!(
                    device.thermal,
                    matches!(kind, HeatExchanger | Condenser | Reboiler)
                        .then(ThermalSettings::default)
                );
                assert_eq!(
                    device.utility,
                    match kind {
                        Generator => Some(UtilityInventory::Fuel(0)),
                        WaterPurifier => Some(UtilityInventory::DrinkingWater(0)),
                        _ => None,
                    }
                );
                assert!(device.contents.is_empty());
                assert_eq!(device.internal_energy_j, 0.0);
                assert!(!device.enabled && !device.unit_enabled && !device.pump_reversed);
                assert_eq!(device.opening, 1.0);
                assert_eq!(device.reading, None);
            }
        }
    }

    #[test]
    fn placement_anchors_the_configured_footprint_outside_the_hit_face() {
        let tank = Placement {
            kind: Tank,
            axis: 0,
            tank_size: Some(TankSize {
                diameter: 5,
                height: 12,
            }),
            column_design: None,
        };
        let column = Placement {
            kind: RefluxColumn,
            axis: 0,
            tank_size: None,
            column_design: Some(ColumnDesign {
                diameter: 6,
                ..Default::default()
            }),
        };
        for (placement, normal, expected) in [
            (tank.clone(), [0, 1, 0], [-17, 31, -1]),
            (tank, [0, -1, 0], [-17, 18, -1]),
            (column.clone(), [1, 0, 0], [-16, 30, -1]),
            (column, [-1, 0, 0], [-23, 30, -1]),
        ] {
            let device = placement.at(WorldHit { normal, ..HIT }, 1, 0);
            assert_eq!(device.origin, expected);
            assert!(device.valid());
        }
    }

    #[test]
    fn routed_pipes_keep_their_faces_and_use_the_first_axis() {
        for first in 0..6 {
            for second in first + 1..6 {
                let ends = [first, second];
                let pipe = routed_pipe([-17, 31, -1], ends, 37, 13);
                let mut expected = Placement {
                    kind: Pipe,
                    axis: first / 2,
                    tank_size: None,
                    column_design: None,
                }
                .at(HIT, 37, 13);
                expected.pipe_ends = Some(ends);
                assert_eq!(pipe, expected);
                assert!(pipe.valid());
            }
        }
    }

    #[test]
    fn invalid_inputs_survive_construction_for_validation() {
        let pipe = Placement {
            kind: Pipe,
            axis: 0,
            tank_size: None,
            column_design: None,
        };
        for placement in [
            Placement {
                axis: 3,
                ..pipe.clone()
            },
            Placement {
                kind: PipeRack,
                axis: 1,
                ..pipe.clone()
            },
            Placement {
                tank_size: Some(TankSize::default()),
                ..pipe.clone()
            },
            Placement {
                column_design: Some(ColumnDesign::default()),
                ..pipe.clone()
            },
            Placement {
                kind: Column,
                ..pipe.clone()
            },
            Placement {
                kind: Tank,
                tank_size: Some(TankSize {
                    diameter: 1,
                    height: 3,
                }),
                ..pipe.clone()
            },
            Placement {
                kind: Column,
                column_design: Some(ColumnDesign {
                    diameter: 7,
                    ..Default::default()
                }),
                ..pipe
            },
        ] {
            let device = placement.clone().at(HIT, 1, 0);
            assert_eq!(device.axis, placement.axis);
            assert_eq!(device.tank_size, placement.tank_size);
            assert_eq!(device.column_design, placement.column_design);
            assert!(!device.valid(), "{placement:?}");
        }
        for ends in [[5, 0], [2, 2], [1, 6], [255, 1]] {
            let device = routed_pipe(HIT.position, ends, 37, 13);
            assert_eq!(device.pipe_ends, Some(ends));
            assert_eq!(device.axis, ends[0] / 2);
            assert!(!device.valid());
        }
    }
}
