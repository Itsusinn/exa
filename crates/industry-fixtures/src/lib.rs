//! Shared equipment layouts for process, authority and QUIC tests.
//! The layouts contain only model facts and have no runtime dependencies.
mod reflux;
mod units;

pub use reflux::reflux;
pub use units::units;

use exa_model::geometry::{face_normal, ports};
use exa_model::{ColumnDesign, Equipment, EquipmentKind};
use std::collections::BTreeMap;

fn device(id: u64, kind: EquipmentKind, origin: [i32; 3]) -> Equipment {
    Equipment {
        id,
        revision: 0,
        kind,
        origin,
        axis: 0,
        tank_size: None,
        column_design: kind.is_column().then(ColumnDesign::default),
        pipe_ends: None,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: true,
        unit_enabled: false,
        utility: None,
        opening: 1.0,
        pump_reversed: false,
        thermal: kind.has_thermal_control().then(Default::default),
        reading: None,
    }
}

struct Builder {
    devices: BTreeMap<u64, Equipment>,
    next: u64,
}
impl Builder {
    fn new(devices: &[(u64, EquipmentKind, [i32; 3])]) -> Self {
        let mut result = Self {
            devices: BTreeMap::new(),
            next: 100,
        };
        for &(id, kind, origin) in devices {
            assert!(result
                .devices
                .insert(id, device(id, kind, origin))
                .is_none());
        }
        result
    }

    fn finish(mut self, offset: [i32; 3]) -> BTreeMap<u64, Equipment> {
        for d in self.devices.values_mut() {
            d.origin = std::array::from_fn(|i| d.origin[i] + offset[i]);
            assert!(d.valid(), "invalid fixture device {}", d.id);
        }
        self.devices
    }

    fn path(
        &mut self,
        from: (u64, usize),
        to: (u64, usize),
        cells: &[[i32; 3]],
        fittings: &[([i32; 3], u64, EquipmentKind)],
    ) {
        let start = ports(&self.devices[&from.0])[from.1];
        let end = ports(&self.devices[&to.0])[to.1];
        let face = |normal| (0..6).find(|&f| face_normal(f) == Some(normal)).unwrap();
        for (index, &cell) in cells.iter().enumerate() {
            let before = if index == 0 {
                start.normal.map(|v| -v)
            } else {
                std::array::from_fn(|a| cells[index - 1][a] - cell[a])
            };
            let after = if index + 1 == cells.len() {
                end.normal.map(|v| -v)
            } else {
                std::array::from_fn(|a| cells[index + 1][a] - cell[a])
            };
            let (id, kind) = fittings
                .iter()
                .find(|(p, _, _)| *p == cell)
                .map(|(_, id, kind)| (*id, *kind))
                .unwrap_or_else(|| {
                    let id = self.next;
                    self.next += 1;
                    (id, EquipmentKind::Pipe)
                });
            let mut d = device(id, kind, cell);
            let mut ends = [face(before), face(after)];
            ends.sort_unstable();
            if kind == EquipmentKind::Pipe {
                d.pipe_ends = Some(ends);
            } else {
                assert_eq!(
                    before,
                    after.map(|v| -v),
                    "fitting must be on a straight segment"
                );
                d.axis = before.iter().position(|&v| v != 0).unwrap() as u8;
            }
            assert!(self.devices.insert(id, d).is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_model::geometry::connected;
    use exa_model::HeatControlMode;

    #[test]
    fn only_the_expected_process_ports_are_open() {
        fn open_ports(devices: BTreeMap<u64, Equipment>) -> Vec<(u64, u8)> {
            let all: Vec<_> = devices
                .values()
                .flat_map(|d| ports(d).into_iter().map(move |p| (d.id, p)))
                .collect();
            let mut open = Vec::new();
            for &(id, port) in &all {
                let peers = all
                    .iter()
                    .filter(|(_, other)| connected(port, *other))
                    .count();
                assert!(peers <= 1, "ambiguous port {id}/{}", port.id);
                if peers == 0 {
                    open.push((id, port.id));
                }
            }
            open
        }

        assert_eq!(
            open_ports(reflux([-32, 81, 16])),
            [(2, 0), (3, 2), (3, 3), (6, 1), (7, 3), (7, 4), (8, 1)]
        );
        assert_eq!(
            open_ports(units([-32, 81, 16])),
            [
                (3, 0),
                (4, 1),
                (5, 1),
                (6, 0),
                (7, 1),
                (8, 0),
                (9, 1),
                (20, 0),
                (22, 1),
                (23, 1),
            ]
        );
    }

    #[test]
    fn moving_a_layout_only_translates_its_devices() {
        for layout in [reflux, units] {
            let mut original = layout([0, 20, 0]);
            for device in original.values_mut() {
                let [x, y, z] = device.origin;
                device.origin = [x - 32, y + 61, z + 16];
            }
            assert_eq!(layout([-32, 81, 16]), original);
        }
    }

    #[test]
    fn construction_and_process_circuits_keep_distinct_controls() {
        let column = reflux([0, 81, 16]);
        let process = units([0, 81, 16]);
        for (devices, ids, mode) in [
            (&column, [3, 7], HeatControlMode::Off),
            (&process, [1, 2], HeatControlMode::Manual),
        ] {
            for id in ids {
                assert_eq!(devices[&id].thermal.as_ref().unwrap().mode, mode);
                assert!(!devices[&id].unit_enabled);
            }
            assert_eq!(devices[&100].kind, EquipmentKind::Pipe);
            assert!(!devices[&10].pump_reversed);
        }
    }
}
