//! Per-connection equipment state for the terrain columns already queued.
use super::{BTreeSet, Equipment, EquipmentSnapshot, Result, ServerMessage};
use exa_simulation::grid::EquipmentStore;

#[derive(Default)]
pub(in crate::voxel) struct EquipmentSubscription {
    sent: Option<Baseline>,
}

#[derive(Default)]
struct Baseline {
    columns: BTreeSet<[i32; 2]>,
    devices: Vec<Equipment>,
    // A remote edit can advance this without sending another message.
    checked_revision: u64,
}

impl EquipmentSubscription {
    pub(super) fn publish(
        &mut self,
        columns: &BTreeSet<[i32; 2]>,
        revision: u64,
        equipment: &EquipmentStore,
        enqueue: impl FnOnce(ServerMessage) -> Result<()>,
    ) -> Result<()> {
        let same_columns = match &self.sent {
            None if columns.is_empty() => return Ok(()),
            Some(sent) if sent.columns == *columns => {
                if sent.checked_revision == revision {
                    return Ok(());
                }
                true
            }
            _ => false,
        };

        // The index yields each ID once in order, even across column seams.
        let visible: Vec<_> = equipment.in_columns(columns.iter().copied()).collect();
        let same_devices = self
            .sent
            .as_ref()
            .is_some_and(|sent| visible.iter().copied().eq(&sent.devices));

        // A column change always replaces the client's list, even if identical.
        if !same_columns || !same_devices {
            enqueue(ServerMessage::EquipmentState {
                revision,
                devices: visible
                    .iter()
                    .map(|&d| EquipmentSnapshot::from(d.clone()))
                    .collect(),
            })?;
        }

        let sent = self.sent.get_or_insert_default();
        if !same_columns {
            sent.columns.clone_from(columns);
        }
        if !same_devices {
            sent.devices = visible.into_iter().cloned().collect();
        }
        sent.checked_revision = revision;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembly::tests::device;
    use exa_protocol::{EquipmentKind, EquipmentReading};

    fn publish(
        subscription: &mut EquipmentSubscription,
        columns: &BTreeSet<[i32; 2]>,
        revision: u64,
        equipment: &EquipmentStore,
    ) -> Option<Vec<EquipmentSnapshot>> {
        let mut queued = None;
        subscription
            .publish(columns, revision, equipment, |message| {
                let ServerMessage::EquipmentState {
                    revision: sent,
                    devices,
                } = message
                else {
                    panic!("unexpected subscription message")
                };
                assert_eq!(sent, revision);
                queued = Some(devices);
                Ok(())
            })
            .unwrap();
        queued
    }

    #[test]
    fn first_column_and_last_unload_both_publish_empty_baselines() {
        let mut sub = EquipmentSubscription::default();
        let store = EquipmentStore::default();
        let empty = BTreeSet::new();
        let loaded = BTreeSet::from([[0, 0]]);
        assert_eq!(publish(&mut sub, &empty, 0, &store), None);
        assert!(sub.sent.is_none());
        assert_eq!(publish(&mut sub, &loaded, 0, &store), Some(vec![]));
        assert_eq!(publish(&mut sub, &loaded, 0, &store), None);
        assert_eq!(publish(&mut sub, &empty, 0, &store), Some(vec![]));
        assert!(sub.sent.as_ref().unwrap().columns.is_empty());
        assert_eq!(publish(&mut sub, &empty, 1, &store), None);
    }

    #[test]
    fn rejected_baseline_or_replacement_does_not_advance_any_sent_state() {
        let mut sub = EquipmentSubscription::default();
        let mut store = EquipmentStore::default();
        let columns = BTreeSet::from([[0, 0]]);
        let reject = |_| anyhow::bail!("queue full");
        assert!(sub.publish(&columns, 1, &store, reject).is_err());
        assert!(sub.sent.is_none());
        assert_eq!(publish(&mut sub, &columns, 1, &store), Some(vec![]));

        let other = BTreeSet::from([[-1, 0]]);
        assert!(sub.publish(&other, 1, &store, reject).is_err());
        assert_eq!(sub.sent.as_ref().unwrap().columns, columns);
        store.insert(1, device(1, EquipmentKind::Pump, [-3, 1, 0]));
        assert!(sub.publish(&other, 2, &store, reject).is_err());
        let sent = sub.sent.as_ref().unwrap();
        assert_eq!(sent.checked_revision, 1);
        assert_eq!(sent.columns, columns);
        assert!(sent.devices.is_empty());
        assert_eq!(publish(&mut sub, &other, 2, &store).unwrap()[0].id, 1);
    }

    #[test]
    fn same_revision_column_changes_preserve_id_order_and_unique_seam_devices() {
        let mut sub = EquipmentSubscription::default();
        let mut store = EquipmentStore::default();
        store.insert(9, device(9, EquipmentKind::Pump, [-5, 1, 0]));
        store.insert(5, device(5, EquipmentKind::Tank, [-1, 1, 0]));
        store.insert(2, device(2, EquipmentKind::Pump, [4, 1, 0]));
        let mut ids = |columns| {
            publish(&mut sub, &columns, 1, &store)
                .unwrap()
                .into_iter()
                .map(|d| d.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(BTreeSet::from([[-1, 0]])), [5, 9]);
        assert_eq!(ids(BTreeSet::from([[-1, 0], [0, 0]])), [2, 5, 9]);
        assert_eq!(ids(BTreeSet::from([[0, 0]])), [2, 5]);
    }

    #[test]
    fn remote_revision_is_silent_but_in_place_controls_and_readings_publish() {
        let mut sub = EquipmentSubscription::default();
        let mut store = EquipmentStore::default();
        let columns = BTreeSet::from([[0, 0]]);
        store.insert(1, device(1, EquipmentKind::Pump, [1, 1, 1]));
        let initial = publish(&mut sub, &columns, 1, &store).unwrap();
        store.insert(2, device(2, EquipmentKind::Pump, [100, 1, 1]));
        assert_eq!(publish(&mut sub, &columns, 2, &store), None);
        assert_eq!(sub.sent.as_ref().unwrap().checked_revision, 2);

        // Neither a control nor a derived reading needs a new footprint or ID.
        store.get_mut(&1).unwrap().enabled = true;
        let control = publish(&mut sub, &columns, 3, &store).unwrap();
        assert_eq!(initial[0].revision, control[0].revision);
        assert!(control[0].enabled);
        store.get_mut(&1).unwrap().reading = Some(EquipmentReading {
            temperature_k: None,
            pressure_pa: None,
            volume_m3: 0.,
            capacity_m3: 0.,
            flow_m3_s: 1.,
            status: "flowing".into(),
            thermal: None,
        });
        let readings = publish(&mut sub, &columns, 4, &store).unwrap();
        assert_eq!(readings[0].reading, store[&1].reading);
        store
            .get_mut(&1)
            .unwrap()
            .reading
            .as_mut()
            .unwrap()
            .flow_m3_s = 2.;
        assert_eq!(
            publish(&mut sub, &columns, 5, &store).unwrap()[0].reading,
            store[&1].reading
        );
    }
}
