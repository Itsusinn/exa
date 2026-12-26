use super::*;
use exa_model::{EquipmentKind, MaterialAmount};

fn pipe(id: u64, revision: u64, origin: [i32; 3]) -> Equipment {
    Equipment {
        id,
        revision,
        kind: EquipmentKind::Pipe,
        origin,
        axis: 0,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        utility: None,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: false,
        unit_enabled: false,
        opening: 1.0,
        pump_reversed: false,
        thermal: None,
        reading: None,
    }
}

#[test]
fn industry_rejected_commit_does_not_change_state() {
    let mut state = IndustryState::default();
    let mut records = BTreeMap::new();
    let original = pipe(1, 0, [0, 1, 0]);
    records.insert(1, original.clone());
    let mut candidate_device = original.clone();
    candidate_device.revision = 1;
    candidate_device.opening = 0.5;
    let mut ledger = state.ledger();
    ledger.pump_work_j = 17.0;
    ledger.injected_moles = f64::NAN;
    assert!(state
        .commit_device_ledger(&mut records, candidate_device, 1, Some(ledger))
        .is_err());
    assert_eq!(state.revision(), 0);
    assert_eq!(state.ledger(), ExchangeLedger::default());
    assert_eq!(records.get(&1), Some(&original));
}

#[test]
fn industry_device_and_ledger_commit_publishes_together() {
    let mut state = IndustryState::default();
    let mut records = BTreeMap::new();
    let original = pipe(1, 0, [0, 1, 0]);
    records.insert(1, original.clone());
    let mut candidate = original;
    candidate.revision = 1;
    candidate.opening = 0.5;
    let ledger = ExchangeLedger {
        pump_work_j: 17.0,
        ..Default::default()
    };

    state
        .commit_device_ledger(&mut records, candidate.clone(), 1, Some(ledger.clone()))
        .unwrap();

    assert_eq!(state.revision(), 1);
    assert_eq!(state.ledger(), ledger);
    assert_eq!(records.get(&1), Some(&candidate));
}

#[test]
fn equipment_set_rejects_before_touching_records_or_sequence() {
    let mut state = IndustryState::default();
    let mut records = BTreeMap::new();
    for candidate in [
        pipe(2, 1, [2, 1, 0]),
        pipe(1, 2, [2, 1, 0]),
        pipe(1, 0, [2, 1, 0]),
        pipe(1, 1, [2, 0, 0]),
    ] {
        assert!(state.commit_placement(&mut records, candidate).is_err());
    }
    assert!(state.commit_removal(&mut records, 1, 1).is_err());

    assert!(records.is_empty());
    assert_eq!(state.revision(), 0);
    assert_eq!(state.next_equipment_id(), 1);
    assert_eq!(state.ledger(), ExchangeLedger::default());
}

#[test]
fn equipment_set_add_and_remove_commit_revision_with_records() {
    let mut state = IndustryState::default();
    let mut records = BTreeMap::new();
    let candidate = pipe(1, 1, [0, 1, 0]);
    state
        .commit_placement(&mut records, candidate.clone())
        .unwrap();
    assert_eq!(records.get(&1), Some(&candidate));
    assert_eq!(state.revision(), 1);
    assert_eq!(state.next_equipment_id(), 2);

    assert!(state.commit_removal(&mut records, 1, 3).is_err());
    assert_eq!(records.get(&1), Some(&candidate));
    assert_eq!(state.revision(), 1);
    state.commit_removal(&mut records, 1, 2).unwrap();
    assert!(records.is_empty());
    assert_eq!(state.revision(), 2);
    assert_eq!(state.next_equipment_id(), 2);
}

#[test]
fn owner_rejects_exhausted_sequence_and_revision_even_without_world_preflight() {
    let max = i64::MAX as u64;
    let mut state = IndustryState {
        next_equipment_id: max,
        revision: max - 1,
        ..Default::default()
    };
    let mut records = BTreeMap::from([(1, pipe(1, 0, [0, 1, 0]))]);
    let before = records.clone();
    assert!(state
        .commit_placement(&mut records, pipe(max, max, [1, 1, 0]))
        .is_err());
    assert_eq!(records, before);
    assert_eq!(state.revision(), max - 1);
    assert_eq!(state.next_equipment_id(), max);
    state.revision = max;
    assert!(state.commit_removal(&mut records, 1, max + 1).is_err());
    assert_eq!(records, before);
    assert_eq!(state.revision(), max);
    assert_eq!(state.next_equipment_id(), max);
}

#[test]
fn control_rejects_valid_but_changed_geometry_material_or_energy() {
    let mut state = IndustryState::default();
    let mut records = BTreeMap::new();
    let original = pipe(1, 1, [2, 1, 0]);
    state
        .commit_placement(&mut records, original.clone())
        .unwrap();
    let mut candidate = original.clone();
    candidate.revision = 2;
    let mut rerouted = candidate.clone();
    rerouted.pipe_ends = Some([0, 4]);
    let mut charged = candidate.clone();
    charged.contents.push(MaterialAmount {
        material: "game:water".into(),
        moles: 1.0,
    });
    let mut heated = candidate;
    heated.internal_energy_j = 1.0;
    for changed in [rerouted, charged, heated] {
        assert!(changed.valid());
        assert!(state
            .commit_device_ledger(&mut records, changed, 2, None)
            .is_err());
        assert_eq!(records.get(&1), Some(&original));
        assert_eq!(state.revision(), 1);
        assert_eq!(state.next_equipment_id(), 2);
        assert_eq!(state.ledger(), ExchangeLedger::default());
    }
}
