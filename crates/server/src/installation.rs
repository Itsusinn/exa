//! Immutable device facts shared by control, process and inspection checks.
//! Keep the raw configuration, including an omitted size vs. an explicit default.
use exa_model::{ColumnDesign, Equipment, EquipmentKind, TankSize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mount {
    id: u64,
    kind: EquipmentKind,
    origin: [i32; 3],
    axis: u8,
    ends: Option<[u8; 2]>,
    size: Option<TankSize>,
}

fn installation(d: &Equipment) -> (Mount, Option<&ColumnDesign>) {
    let mount = Mount {
        id: d.id,
        kind: d.kind,
        origin: d.origin,
        axis: d.axis,
        ends: d.pipe_ends,
        size: d.tank_size,
    };
    (mount, d.column_design.as_ref())
}

pub(crate) fn same_installation(old: &Equipment, device: &Equipment) -> bool {
    installation(old) == installation(device)
}

/// Assembly reports also depend on pump direction. Racks have no process ports.
#[derive(Clone, Debug, PartialEq)]
pub struct Structure {
    mount: Mount,
    design: Option<ColumnDesign>,
    reversed: bool,
}

fn inspected(
    devices: &BTreeMap<u64, Equipment>,
) -> impl Iterator<Item = (Mount, Option<&ColumnDesign>, bool)> {
    devices
        .values()
        .filter(|d| d.kind != EquipmentKind::PipeRack)
        .map(|d| {
            let (mount, design) = installation(d);
            (
                mount,
                design,
                d.kind == EquipmentKind::Pump && d.pump_reversed,
            )
        })
}

/// Capture the facts shared by all currently displayed reports.
pub fn structure(devices: &BTreeMap<u64, Equipment>) -> Vec<Structure> {
    inspected(devices)
        .map(|(mount, design, reversed)| Structure {
            mount,
            design: design.cloned(),
            reversed,
        })
        .collect()
}

/// Compare in ID order without copying a design or allocating another baseline.
pub(crate) fn matches_structure(
    previous: &[Structure],
    devices: &BTreeMap<u64, Equipment>,
) -> bool {
    inspected(devices).eq(previous
        .iter()
        .map(|s| (s.mount, s.design.as_ref(), s.reversed)))
}
