//! Spatial lookup is derived solely from occupied column footprints. Identity,
//! inventory and control state stay in one ordered map, including at seams.
use crate::equipment::{connected, ports, rack_compatible, EquipmentPort, Footprint};
use exa_model::{Equipment, CHUNK_EDGE, WORLD_LIMIT};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
};

type Column = [i32; 2];
type Records = BTreeMap<u64, Equipment>;
type Columns = BTreeMap<Column, Vec<u64>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EquipmentChange {
    Unchanged,
    StateOnly,
    /// Map keys or device geometry changed, even if the same columns remain occupied.
    Geometry,
}

#[derive(Clone, Debug, Default)]
pub struct EquipmentStore {
    records: Records,
    columns: OnceLock<Arc<Columns>>,
}

// Cache population never changes world equality.
impl PartialEq for EquipmentStore {
    fn eq(&self, other: &Self) -> bool {
        self.records == other.records
    }
}

impl Deref for EquipmentStore {
    type Target = Records;
    fn deref(&self) -> &Records {
        &self.records
    }
}

impl DerefMut for EquipmentStore {
    fn deref_mut(&mut self) -> &mut Records {
        // Unrestricted map access (remove, retain, get_mut, etc.) may relocate
        // a device. Invalidate before granting the reference, even on panic.
        self.columns.take();
        &mut self.records
    }
}

impl<'a> IntoIterator for &'a EquipmentStore {
    type Item = (&'a u64, &'a Equipment);
    type IntoIter = std::collections::btree_map::Iter<'a, u64, Equipment>;
    fn into_iter(self) -> Self::IntoIter {
        self.records.iter()
    }
}

fn column_bounds(device: &Equipment) -> (Column, Column) {
    Footprint::of(device).column_bounds()
}

fn rectangle([x0, z0]: Column, [x1, z1]: Column) -> impl Iterator<Item = Column> {
    (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
}

impl EquipmentStore {
    pub fn insert(&mut self, id: u64, device: Equipment) -> Option<Equipment> {
        if self
            .records
            .get(&id)
            .is_none_or(|old| column_bounds(old) != column_bounds(&device))
        {
            self.columns.take();
        }
        self.records.insert(id, device)
    }

    /// Always install the supplied records, even when only the sign of zero differs.
    pub fn replace(&mut self, records: Records) {
        if self.columns.get().is_some() {
            // Treat state as replaced so only geometry and column membership need checking.
            self.prepare_replacement(&records, EquipmentChange::StateOnly);
        }
        self.records = records;
    }

    /// Keep the current map if equal, otherwise replace it and report what changed.
    pub fn replace_if_changed(&mut self, records: Records) -> EquipmentChange {
        let change = self.prepare_replacement(&records, EquipmentChange::Unchanged);
        if change != EquipmentChange::Unchanged {
            self.records = records;
        }
        change
    }

    fn prepare_replacement(
        &mut self,
        records: &Records,
        mut change: EquipmentChange,
    ) -> EquipmentChange {
        if self.records.len() != records.len() {
            self.columns.take();
            return EquipmentChange::Geometry;
        }
        for ((a, old), (b, new)) in self.records.iter().zip(records) {
            // The index uses map keys, which can differ from device IDs in drafts.
            if a != b {
                self.columns.take();
                return EquipmentChange::Geometry;
            }
            if change == EquipmentChange::Unchanged {
                if old == new {
                    continue;
                }
                change = EquipmentChange::StateOnly;
            }
            if old.geometry() != new.geometry() {
                change = EquipmentChange::Geometry;
                if self.columns.get().is_none() || column_bounds(old) != column_bounds(new) {
                    self.columns.take();
                    break;
                }
            }
        }
        change
    }

    /// A streamed device remains visible while any section of its footprint is loaded.
    /// Return whether records were removed. Unrelated unloads preserve the column index.
    pub fn retain_in_sections(&mut self, mut loaded: impl FnMut([i32; 3]) -> bool) -> bool {
        let before = self.records.len();
        self.records.retain(|_, device| {
            let keep = Footprint::of(device).sections().any(&mut loaded);
            if !keep {
                self.columns.take();
            }
            keep
        });
        self.records.len() != before
    }

    fn columns(&self) -> &Columns {
        self.columns.get_or_init(|| {
            let mut columns = Columns::new();
            for (&id, device) in &self.records {
                let (first, last) = column_bounds(device);
                for key in rectangle(first, last) {
                    columns.entry(key).or_default().push(id);
                }
            }
            Arc::new(columns)
        })
    }

    /// Stable order also preserves equal-distance ray tie breaking.
    pub fn in_columns(
        &self,
        keys: impl IntoIterator<Item = Column>,
    ) -> impl Iterator<Item = &Equipment> {
        let columns = self.columns();
        let mut ids = Vec::new();
        for key in keys {
            if let Some(bucket) = columns.get(&key) {
                ids.extend_from_slice(bucket);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter().map(move |id| &self.records[&id])
    }

    /// Broad phase only. Include both sides of a boundary because a ray can
    /// hit a closed face on an exact chunk edge, in either direction.
    pub(crate) fn candidates(&self, a: [f32; 3], b: [f32; 3]) -> impl Iterator<Item = &Equipment> {
        let first = [0, 2].map(|i| {
            (a[i].min(b[i]).ceil() as i32)
                .saturating_sub(1)
                .div_euclid(CHUNK_EDGE)
        });
        let last = [0, 2].map(|i| (a[i].max(b[i]).floor() as i32).div_euclid(CHUNK_EDGE));
        self.in_columns(rectangle(first, last))
    }

    /// Occupancy uses the full build volume, unlike precise movement shapes.
    pub fn at_cell(&self, cell: [i32; 3]) -> impl Iterator<Item = &Equipment> {
        let key = [cell[0], cell[2]].map(|v| v.div_euclid(CHUNK_EDGE));
        self.columns()
            .get(&key)
            .into_iter()
            .flatten()
            .map(move |id| &self.records[id])
            .filter(move |device| Footprint::of(device).contains(cell))
    }

    pub fn conflicts(&self, proposed: &Equipment) -> bool {
        let volume = Footprint::of(proposed);
        let (first, last) = volume.column_bounds();
        self.in_columns(rectangle(first, last))
            .any(|old| volume.overlaps(Footprint::of(old)) && !rack_compatible(old, proposed))
    }

    pub fn port_connected(&self, id: u64, port: EquipmentPort) -> bool {
        let matches = |device: &Equipment| {
            device.id != id
                && ports(device)
                    .into_iter()
                    .any(|other| connected(port, other))
        };
        // Out-of-world drafts can lose half-cell precision. Keep the closed-face
        // search for them, including both columns at a seam.
        if port.position.iter().any(|p| p.abs() > WORLD_LIMIT as f32) {
            return self.candidates(port.position, port.position).any(matches);
        }
        // An opposing port must belong to the cell just beyond this face.
        self.at_cell(crate::equipment::adjacent_cell(port))
            .any(matches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::Grid;
    use exa_model::{ColumnDesign, EquipmentKind, TankSize, WORLD_HEIGHT};

    fn pump() -> Equipment {
        Equipment {
            revision: 1,
            ..Equipment::empty(1, EquipmentKind::Pump, [0, 1, 0])
        }
    }

    fn check_all_ports(store: &EquipmentStore) {
        let all: Vec<_> = store
            .values()
            .flat_map(|device| ports(device).into_iter().map(|port| (device.id, port)))
            .collect();
        for &(id, port) in &all {
            let expected = all
                .iter()
                .any(|&(other, candidate)| other != id && connected(port, candidate));
            assert_eq!(store.port_connected(id, port), expected, "{id} {port:?}");
        }
    }

    #[test]
    fn connections_match_full_scan_for_every_face_across_seams() {
        use EquipmentKind::*;
        for kind in EquipmentKind::ALL {
            for axis in 0..kind.axis_count() {
                if kind == PipeRack && axis == 1 {
                    continue;
                }
                for (origin, diameter) in [([-17, 15, -1], 6), ([16, 32, 16], 3)] {
                    let device = Equipment {
                        origin,
                        kind,
                        axis,
                        tank_size: matches!(kind, Tank | Vessel).then_some(TankSize {
                            diameter,
                            height: 12,
                        }),
                        column_design: kind.is_column().then(|| ColumnDesign {
                            diameter,
                            ..Default::default()
                        }),
                        utility: kind.initial_utility(),
                        thermal: kind.has_thermal_control().then(Default::default),
                        ..pump()
                    };
                    assert!(device.valid());
                    let mut store = EquipmentStore::default();
                    store.insert(device.id, device.clone());
                    check_all_ports(&store);
                    for port in ports(&device) {
                        let axis = port.normal.iter().position(|&n| n != 0).unwrap();
                        let mut origin = port.position.map(|v| v.floor() as i32);
                        if port.normal[axis] < 0 {
                            origin[axis] -= 1;
                        }
                        let pipe = Equipment {
                            id: 2 + u64::from(port.id),
                            origin,
                            kind: Pipe,
                            axis: axis as u8,
                            ..pump()
                        };
                        if axis != 1 {
                            let rack = Equipment {
                                id: pipe.id + 10,
                                kind: PipeRack,
                                ..pipe.clone()
                            };
                            store.insert(rack.id, rack);
                            assert!(!store.port_connected(device.id, port));
                        }
                        store.insert(pipe.id, pipe);
                        assert!(store.port_connected(device.id, port), "{kind:?} {port:?}");
                    }
                    check_all_ports(&store);
                }
            }
        }
    }

    #[test]
    fn connections_follow_same_column_replacements_and_cross_column_moves() {
        let mut store = EquipmentStore::default();
        let left = Equipment {
            origin: [-1, 15, 0],
            ..pump()
        };
        let port = ports(&left)[1];
        store.insert(left.id, left.clone());
        let mut elbow = crate::equipment::routed_pipe([0, 15, 0], [0, 3], 2, 1);
        store.insert(elbow.id, elbow.clone());
        check_all_ports(&store);
        assert!(store.port_connected(1, port));
        elbow.pipe_ends = Some([1, 3]);
        store.insert(elbow.id, elbow.clone());
        check_all_ports(&store);
        assert!(!store.port_connected(1, port));
        elbow.pipe_ends = Some([0, 3]);
        elbow.origin[0] = 16;
        let moved = Equipment {
            origin: [15, 15, 0],
            ..pump()
        };
        let moved_port = ports(&moved)[1];
        store.replace([(1, moved), (2, elbow)].into());
        check_all_ports(&store);
        assert!(!store.port_connected(1, port));
        assert!(store.port_connected(1, moved_port));
        store.insert(left.id, left);
        store.get_mut(&2).unwrap().origin[0] = 0;
        check_all_ports(&store);
        assert!(store.port_connected(1, port));
        store.remove(&2);
        check_all_ports(&store);
        assert!(!store.port_connected(1, port));
    }

    #[test]
    fn external_ports_match_only_exact_opposing_faces_even_at_world_limits() {
        for origin in [
            [-WORLD_LIMIT, 1, -WORLD_LIMIT],
            [WORLD_LIMIT - 1, WORLD_HEIGHT - 1, WORLD_LIMIT - 1],
            [(1 << 24) + 1, 1, 0], // A draft whose origin rounds to a column edge.
        ] {
            for axis in 0..3 {
                let device = Equipment {
                    origin,
                    axis,
                    ..pump()
                };
                let mut store = EquipmentStore::default();
                store.insert(device.id, device.clone());
                for port in ports(&device) {
                    let probe = EquipmentPort {
                        id: u8::MAX,
                        circuit: u8::MAX,
                        normal: port.normal.map(|n| -n),
                        ..port
                    };
                    assert!(store.port_connected(99, probe));
                    assert!(!store.port_connected(device.id, probe));
                    for normal in [[0; 3], [1, 1, 0], [i32::MIN, 0, 0]] {
                        assert!(!store.port_connected(99, EquipmentPort { normal, ..probe }));
                    }
                    for y in [probe.position[1] + 0.125, f32::NAN, f32::INFINITY] {
                        let mut offset = probe;
                        offset.position[1] = y;
                        assert!(!store.port_connected(99, offset));
                    }
                }
            }
        }
    }

    #[test]
    fn unload_checks_each_touched_section_once_including_negative_and_vertical_seams() {
        use std::collections::BTreeSet;

        let tank = Equipment {
            origin: [-1, 15, -17],
            kind: EquipmentKind::Tank,
            tank_size: Some(exa_model::TankSize {
                diameter: 6,
                height: 12,
            }),
            ..pump()
        };
        let sections: BTreeSet<_> = crate::equipment::occupied_cells(&tank)
            .into_iter()
            .map(Grid::origin)
            .collect();
        assert_eq!(sections.len(), 8);
        let mut store = EquipmentStore::default();
        store.insert(tank.id, tank.clone());
        assert_eq!(store.at_cell(tank.origin).next(), Some(&tank));
        let index = store.columns.get().unwrap().clone();
        for &only in &sections {
            assert!(!store.retain_in_sections(|section| section == only));
            assert!(Arc::ptr_eq(&index, store.columns.get().unwrap()));
        }
        let mut visited = BTreeSet::new();
        assert!(store.retain_in_sections(|section| {
            assert!(visited.insert(section));
            section == [-16, 32, -32]
        }));
        assert_eq!(visited, sections);
        assert!(store.columns.get().is_none());
        assert!(store.at_cell(tank.origin).next().is_none());
    }

    #[test]
    fn readings_and_controls_reuse_index_and_membership_changes_invalidate_it() {
        let mut store = EquipmentStore::default();
        let mut device = pump();
        store.insert(1, device.clone());
        assert_eq!(store.in_columns([[0, 0]]).count(), 1);
        let original = store.columns.get().unwrap().clone();
        device.enabled = true;
        store.insert(1, device.clone());
        device.reading = Some(exa_model::EquipmentReading {
            temperature_k: None,
            pressure_pa: None,
            volume_m3: 0.0,
            capacity_m3: 0.0,
            flow_m3_s: 0.01,
            status: String::new(),
            thermal: None,
        });
        store.replace([(1, device.clone())].into_iter().collect());
        assert_eq!(store.at_cell(device.origin).next(), Some(&device));
        assert!(Arc::ptr_eq(&original, store.columns.get().unwrap()));
        device.id = 2;
        store.replace([(2, device.clone())].into_iter().collect());
        assert_eq!(store.at_cell(device.origin).next(), Some(&device));
        assert!(!Arc::ptr_eq(&original, store.columns.get().unwrap()));
    }
}
