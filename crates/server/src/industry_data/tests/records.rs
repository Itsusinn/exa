use super::*;
use crate::archive_io::snapshot_files;
use exa_model::{EquipmentReading, HeatControlMode, MaterialAmount, UtilityInventory};
use exa_protocol::EquipmentSnapshot;

// Freeze v8 keys independently of item names, model order and MessagePack tags.
const KINDS: [(EquipmentKind, &str); EquipmentKind::ALL.len()] = {
    use EquipmentKind::*;
    [
        (Tank, "game:tank"),
        (Pipe, "game:pipe"),
        (Pump, "game:pump"),
        (Valve, "game:valve"),
        (Vessel, "game:vessel"),
        (HeatExchanger, "game:heat_exchanger"),
        (PipeRack, "game:pipe_rack"),
        (Column, "game:column"),
        (RefluxColumn, "game:reflux_column"),
        (Condenser, "game:condenser"),
        (Reboiler, "game:reboiler"),
        (Tee, "game:tee"),
        (Generator, "game:generator"),
        (Cable, "game:cable"),
        (WaterIntake, "game:water_intake"),
        (WaterPurifier, "game:water_purifier"),
    ]
};

fn sample(kind: EquipmentKind) -> Equipment {
    let mut e = device(kind);
    e.id = 157;
    e.revision = 93;
    e.reading = Some(EquipmentReading {
        temperature_k: None,
        pressure_pa: None,
        volume_m3: 0.0,
        capacity_m3: 0.0,
        flow_m3_s: 0.0,
        status: "idle".into(),
        thermal: None,
    });
    use EquipmentKind::*;
    match kind {
        Generator => e.utility = Some(UtilityInventory::Fuel(241)),
        WaterPurifier => e.utility = Some(UtilityInventory::DrinkingWater(3)),
        Pipe => {
            e.axis = 2;
            e.pipe_ends = Some([4, 5]);
        }
        Pump => {
            e.enabled = true;
            e.pump_reversed = true;
        }
        Valve => e.opening = 0.125,
        Tank => {
            e.internal_energy_j = 97.75;
            e.contents.push(MaterialAmount {
                material: "water".into(),
                moles: 1.25,
            });
        }
        HeatExchanger | Condenser | Reboiler => {
            let settings = e.thermal.as_mut().unwrap();
            settings.mode = match kind {
                HeatExchanger => HeatControlMode::Manual,
                Reboiler => HeatControlMode::OutletTemperature,
                _ => HeatControlMode::Off,
            };
            settings.duty_fraction = 0.75;
            settings.target_temperature_k = 311.25;
        }
        Tee => e.axis = 11,
        _ => {}
    }
    e.unit_enabled = kind.is_process_unit();
    e
}

#[test]
fn v8_retains_device_facts_and_only_network_records_retain_readings() {
    for kind in EquipmentKind::ALL {
        assert!(KINDS.iter().any(|&(k, _)| kind == k));
    }
    for (kind, key) in KINDS {
        let mut device = sample(kind);
        let saved = EquipmentData::capture(&device).unwrap();
        assert_eq!(saved.kind, key);
        let bytes = rmp_serde::to_vec(&EquipmentSnapshot::from(device.clone())).unwrap();
        let received: EquipmentSnapshot = rmp_serde::from_slice(&bytes).unwrap();
        assert_eq!(Equipment::try_from(received).unwrap(), device);
        device.reading = None;
        assert_eq!(saved.restore().unwrap(), device);
        assert_eq!(EquipmentData::capture(&device).unwrap(), saved);
    }
}

#[test]
fn invalid_archive_names_are_not_item_or_control_aliases() {
    let mut saved = EquipmentData::capture(&sample(EquipmentKind::HeatExchanger)).unwrap();
    assert_eq!(saved.thermal.as_ref().unwrap().mode, "manual");
    saved.thermal.as_mut().unwrap().mode = "Manual".into();
    assert_eq!(
        saved.restore().unwrap_err().to_string(),
        "unknown heat control mode"
    );
    saved.kind = EquipmentKind::HeatExchanger.item_id().into();
    assert_eq!(
        saved.restore().unwrap_err().to_string(),
        "unknown saved equipment kind"
    );
}

#[test]
fn column_design_must_be_one_complete_message_in_a_valid_archive() {
    let grid = terrain();
    let original = device(EquipmentKind::RefluxColumn);
    let mut saved = archive(&[&original]);
    let dir = crate::test_dir("industry-design");
    let encoded = saved.equipment[0].column_design.clone().unwrap();
    assert_eq!(saved.restore(&grid).unwrap()[&1], original);

    // A named map still encodes one valid design even though the writer emits a tuple.
    saved.equipment[0].column_design =
        Some(rmp_serde::to_vec_named(original.column_design.as_ref().unwrap()).unwrap());
    assert_eq!(saved.restore(&grid).unwrap()[&1], original);

    // Preserve a valid outer header, rkyv layout, geometry and ledger for each case.
    for (case, suffix) in [("nil", &[0xc0][..]), ("second", encoded.as_slice())] {
        let path = dir.path().join(case);
        saved.equipment[0].column_design = Some([encoded.as_slice(), suffix].concat());
        write_new(&path, &saved).unwrap();
        let before = snapshot_files(dir.path());
        let restored = read(&path).unwrap();
        assert_eq!(
            restored.restore(&grid).unwrap_err().to_string(),
            "trailing column design data"
        );
        assert_eq!(snapshot_files(dir.path()), before);
    }
    saved.equipment[0].column_design = Some(encoded[..encoded.len() - 1].to_vec());
    assert!(saved.restore(&grid).is_err());
    saved.equipment[0].column_design = Some(vec![0xc0; 1025]);
    assert_eq!(
        saved.restore(&grid).unwrap_err().to_string(),
        "oversized column design"
    );
}
