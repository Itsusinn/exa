//! Shared test-only reflux process layout. Coordinates are relative to `offset`.
use super::*;

/// Main equipment IDs 1..8, pump/valve IDs 10..15, pipe IDs >=100.
/// Occupied bounds before offset: x -6..=21, y 0..=9, z -4..=4.
pub fn reflux(offset: [i32; 3]) -> BTreeMap<u64, Equipment> {
    let mut b = Builder::new(&[
        (1, EquipmentKind::RefluxColumn, [0, 0, 0]),
        (2, EquipmentKind::Vessel, [-6, 4, 0]),
        (3, EquipmentKind::Condenser, [6, 6, 0]),
        (4, EquipmentKind::Vessel, [12, 7, 0]),
        (5, EquipmentKind::Tee, [17, 7, 0]),
        (6, EquipmentKind::Vessel, [20, 7, 0]),
        (7, EquipmentKind::Reboiler, [5, 0, 0]),
        (8, EquipmentKind::Vessel, [10, 0, 0]),
    ]);
    b.devices.get_mut(&5).unwrap().axis = 3; // X trunk, +Z branch.
    b.path(
        (1, 0),
        (2, 1),
        &(-4..=-1).rev().map(|x| [x, 4, 0]).collect::<Vec<_>>(),
        &[
            ([-4, 4, 0], 10, EquipmentKind::Pump),
            ([-3, 4, 0], 11, EquipmentKind::Valve),
        ],
    );
    b.path(
        (1, 1),
        (3, 0),
        &(2..=5).map(|x| [x, 7, 0]).collect::<Vec<_>>(),
        &[],
    );
    b.path(
        (3, 1),
        (4, 0),
        &(9..=11).map(|x| [x, 7, 0]).collect::<Vec<_>>(),
        &[],
    );
    b.path(
        (4, 1),
        (5, 0),
        &(14..=16).map(|x| [x, 7, 0]).collect::<Vec<_>>(),
        &[([14, 7, 0], 12, EquipmentKind::Pump)],
    );
    let mut reflux: Vec<_> = (1..=4).map(|z| [17, 7, z]).collect();
    reflux.extend((0..=16).rev().map(|x| [x, 7, 4]));
    reflux.extend([[0, 6, 4], [0, 6, 3], [0, 6, 2]]);
    b.path(
        (5, 2),
        (1, 3),
        &reflux,
        &[([8, 7, 4], 13, EquipmentKind::Valve)],
    );
    b.path(
        (5, 1),
        (6, 0),
        &[[18, 7, 0], [19, 7, 0]],
        &[([18, 7, 0], 14, EquipmentKind::Valve)],
    );
    b.path(
        (1, 2),
        (7, 0),
        &(2..=4).map(|x| [x, 0, 0]).collect::<Vec<_>>(),
        &[],
    );
    let mut vapour = vec![[7, 2, 0], [7, 3, 0]];
    vapour.extend((-4..=-1).rev().map(|z| [7, 3, z]));
    vapour.extend((0..=6).rev().map(|x| [x, 3, -4]));
    vapour.extend([[0, 2, -4], [0, 1, -4], [0, 1, -3], [0, 1, -2], [0, 1, -1]]);
    b.path((7, 2), (1, 4), &vapour, &[]);
    b.path(
        (7, 1),
        (8, 0),
        &[[8, 0, 0], [9, 0, 0]],
        &[([8, 0, 0], 15, EquipmentKind::Valve)],
    );
    b.finish(offset)
}
