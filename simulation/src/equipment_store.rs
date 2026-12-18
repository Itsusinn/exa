//! Spatial lookup is derived solely from occupied column footprints. Identity,
//! inventory and control state stay in one ordered map, including at seams.
use crate::equipment::{bounds, connected, ports, rack_compatible, EquipmentPort};
use exa_protocol::{EquipmentReading, EquipmentSnapshot, CHUNK_EDGE};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::{Arc, OnceLock},
};

type Column = [i32; 2];
type Records = BTreeMap<u64, EquipmentSnapshot>;
type Columns = BTreeMap<Column, Vec<u64>>;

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
    type Item = (&'a u64, &'a EquipmentSnapshot);
    type IntoIter = std::collections::btree_map::Iter<'a, u64, EquipmentSnapshot>;
    fn into_iter(self) -> Self::IntoIter {
        self.records.iter()
    }
}

fn footprint(device: &EquipmentSnapshot) -> (Column, Column) {
    let size = device.size();
    let first = [0, 2].map(|i| device.origin[i].div_euclid(CHUNK_EDGE));
    let last = [0, 2].map(|i| {
        device.origin[i]
            .saturating_add(size[i] - 1)
            .div_euclid(CHUNK_EDGE)
    });
    (first, last)
}

fn rectangle([x0, z0]: Column, [x1, z1]: Column) -> impl Iterator<Item = Column> {
    (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| [x, z]))
}

impl EquipmentStore {
    pub fn insert(&mut self, id: u64, device: EquipmentSnapshot) -> Option<EquipmentSnapshot> {
        if self
            .records
            .get(&id)
            .is_none_or(|old| footprint(old) != footprint(&device))
        {
            self.columns.take();
        }
        self.records.insert(id, device)
    }

    pub fn replace(&mut self, records: Records) {
        if self.records.len() != records.len()
            || self
                .records
                .iter()
                .zip(&records)
                .any(|((a, old), (b, new))| a != b || footprint(old) != footprint(new))
        {
            self.columns.take();
        }
        self.records = records;
    }

    pub fn set_readings(&mut self, reading: &EquipmentReading) {
        for device in self.records.values_mut() {
            device.reading = Some(reading.clone());
        }
    }

    fn columns(&self) -> &Columns {
        self.columns.get_or_init(|| {
            let mut columns = Columns::new();
            for (&id, device) in &self.records {
                let (first, last) = footprint(device);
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
    ) -> impl Iterator<Item = &EquipmentSnapshot> {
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
    pub(crate) fn candidates(
        &self,
        a: [f32; 3],
        b: [f32; 3],
    ) -> impl Iterator<Item = &EquipmentSnapshot> {
        let first = [0, 2].map(|i| {
            (a[i].min(b[i]).ceil() as i32)
                .saturating_sub(1)
                .div_euclid(CHUNK_EDGE)
        });
        let last = [0, 2].map(|i| (a[i].max(b[i]).floor() as i32).div_euclid(CHUNK_EDGE));
        self.in_columns(rectangle(first, last))
    }

    /// Occupancy uses the full build volume, unlike precise movement shapes.
    pub fn at_cell(&self, cell: [i32; 3]) -> impl Iterator<Item = &EquipmentSnapshot> {
        let key = [cell[0], cell[2]].map(|v| v.div_euclid(CHUNK_EDGE));
        self.columns()
            .get(&key)
            .into_iter()
            .flatten()
            .map(move |id| &self.records[id])
            .filter(move |device| bounds(device).contains(cell.map(|v| v as f32)))
    }

    pub fn conflicts(&self, proposed: &EquipmentSnapshot) -> bool {
        let (first, last) = footprint(proposed);
        let volume = bounds(proposed);
        self.in_columns(rectangle(first, last))
            .any(|old| volume.overlaps(&bounds(old)) && !rack_compatible(old, proposed))
    }

    pub fn port_connected(&self, id: u64, port: EquipmentPort) -> bool {
        self.candidates(port.position, port.position)
            .filter(|device| device.id != id)
            .flat_map(ports)
            .any(|other| connected(port, other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::EquipmentKind;

    #[test]
    fn readings_and_controls_reuse_index_and_membership_changes_invalidate_it() {
        let mut store = EquipmentStore::default();
        let mut device = EquipmentSnapshot {
            id: 1,
            revision: 1,
            kind: EquipmentKind::Pump,
            origin: [0, 1, 0],
            axis: 0,
            pipe_ends: None,
            tank_size: None,
            column_design: None,
            contents: vec![],
            internal_energy_j: 0.0,
            enabled: false,
            unit_enabled: false,
            opening: 1.0,
            pump_reversed: false,
            thermal: None,
            reading: None,
        };
        store.insert(1, device.clone());
        assert_eq!(store.in_columns([[0, 0]]).count(), 1);
        let original = store.columns.get().unwrap().clone();
        device.enabled = true;
        store.insert(1, device.clone());
        device.reading = Some(EquipmentReading {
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
