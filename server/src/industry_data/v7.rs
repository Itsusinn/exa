//! Frozen rkyv layout for worlds 14–27. Versions 3–6 share only the old ledger.
use super::*;

const MAGIC_V7: &[u8; 8] = b"DNGIND07";

#[derive(Archive, Serialize, Deserialize)]
pub(super) struct LegacyLedger {
    injected_moles: f64,
    drained_moles: f64,
    injected_energy_j: f64,
    drained_energy_j: f64,
    pump_work_j: f64,
    hydro_injected_moles: [f64; 2],
    hydro_drained_moles: [f64; 2],
    hydro_injected_energy_j: f64,
    hydro_drained_energy_j: f64,
    heat_added_j: f64,
    heat_removed_j: f64,
}

impl From<LegacyLedger> for ExchangeLedger {
    fn from(old: LegacyLedger) -> Self {
        Self {
            injected_moles: old.injected_moles,
            drained_moles: old.drained_moles,
            injected_energy_j: old.injected_energy_j,
            drained_energy_j: old.drained_energy_j,
            pump_work_j: old.pump_work_j,
            hydro_injected_moles: old.hydro_injected_moles,
            hydro_drained_moles: old.hydro_drained_moles,
            hydro_injected_energy_j: old.hydro_injected_energy_j,
            hydro_drained_energy_j: old.hydro_drained_energy_j,
            heat_added_j: old.heat_added_j,
            heat_removed_j: old.heat_removed_j,
            utility: UtilityLedger::default(),
        }
    }
}

#[cfg(test)]
impl From<&ExchangeLedger> for LegacyLedger {
    fn from(current: &ExchangeLedger) -> Self {
        assert_eq!(current.utility, UtilityLedger::default());
        Self {
            injected_moles: current.injected_moles,
            drained_moles: current.drained_moles,
            injected_energy_j: current.injected_energy_j,
            drained_energy_j: current.drained_energy_j,
            pump_work_j: current.pump_work_j,
            hydro_injected_moles: current.hydro_injected_moles,
            hydro_drained_moles: current.hydro_drained_moles,
            hydro_injected_energy_j: current.hydro_injected_energy_j,
            hydro_drained_energy_j: current.hydro_drained_energy_j,
            heat_added_j: current.heat_added_j,
            heat_removed_j: current.heat_removed_j,
        }
    }
}

#[derive(Archive, Serialize, Deserialize)]
struct V7Equipment {
    id: u64,
    revision: u64,
    /// Stable name; never the enum ordinal or a scene/ECS handle.
    kind: String,
    origin: [i32; 3],
    axis: u8,
    contents: Vec<Component>,
    internal_energy_j: f64,
    enabled: bool,
    opening: f64,
    pump_reversed: bool,
    thermal: Option<ThermalData>,
    pipe_ends: Option<[u8; 2]>,
    tank_size: Option<[u8; 2]>,
    /// Bounded MessagePack design facts; numerical results are never archived.
    column_design: Option<Vec<u8>>,
    unit_enabled: bool,
}

#[derive(Archive, Serialize, Deserialize)]
struct V7Archive {
    data_version: u32,
    thermo_revision: String,
    generation: String,
    seed: u64,
    last_update: u64,
    revision: u64,
    next_id: u64,
    equipment: Vec<V7Equipment>,
    ledger: LegacyLedger,
}

pub fn read_v7(path: &Path) -> Result<IndustryArchive> {
    let mapped = MappedArchive::open(path, MAGIC_V7)?;
    let old = rkyv::from_bytes::<V7Archive, Error>(mapped.payload())
        .context("decode version-seven industry archive")?;
    anyhow::ensure!(
        old.data_version == 7,
        "unsupported version-seven industry archive"
    );
    let equipment = old
        .equipment
        .into_iter()
        .map(|e| {
            legacy_kind(&e.kind)?;
            Ok(EquipmentData {
                id: e.id,
                revision: e.revision,
                kind: e.kind,
                origin: e.origin,
                axis: e.axis,
                contents: e.contents,
                internal_energy_j: e.internal_energy_j,
                enabled: e.enabled,
                opening: e.opening,
                pump_reversed: e.pump_reversed,
                thermal: e.thermal,
                pipe_ends: e.pipe_ends,
                tank_size: e.tank_size,
                column_design: e.column_design,
                unit_enabled: e.unit_enabled,
                utility: None,
            })
        })
        .collect::<Result<_>>()?;
    Ok(IndustryArchive {
        data_version: DATA_VERSION,
        thermo_revision: old.thermo_revision,
        generation: old.generation,
        seed: old.seed,
        last_update: old.last_update,
        revision: old.revision,
        next_id: old.next_id,
        equipment,
        ledger: old.ledger.into(),
    })
}

#[cfg(test)]
pub(crate) fn write_v7_fixture(path: &Path, archive: IndustryArchive) -> Result<()> {
    let old = V7Archive {
        data_version: 7,
        thermo_revision: archive.thermo_revision,
        generation: archive.generation,
        seed: archive.seed,
        last_update: archive.last_update,
        revision: archive.revision,
        next_id: archive.next_id,
        ledger: LegacyLedger::from(&archive.ledger),
        equipment: archive
            .equipment
            .into_iter()
            .map(|e| {
                assert!(e.utility.is_none());
                V7Equipment {
                    id: e.id,
                    revision: e.revision,
                    kind: e.kind,
                    origin: e.origin,
                    axis: e.axis,
                    contents: e.contents,
                    internal_energy_j: e.internal_energy_j,
                    enabled: e.enabled,
                    opening: e.opening,
                    pump_reversed: e.pump_reversed,
                    thermal: e.thermal,
                    pipe_ends: e.pipe_ends,
                    tank_size: e.tank_size,
                    column_design: e.column_design,
                    unit_enabled: e.unit_enabled,
                }
            })
            .collect(),
    };
    archive_io::write_new(path, MAGIC_V7, &rkyv::to_bytes::<Error>(&old)?)
}
