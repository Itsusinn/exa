//! Test-only process units and finite utility circuits; no production fixture API.
use exa_protocol::{EquipmentKind, EquipmentSnapshot, HeatControlMode, ThermalSettings};
use exa_simulation::equipment::{face_normal, ports};
use std::collections::BTreeMap;

fn device(id: u64, kind: EquipmentKind, origin: [i32; 3]) -> EquipmentSnapshot {
    EquipmentSnapshot {
        id,
        revision: 0,
        kind,
        origin,
        axis: 0,
        tank_size: None,
        column_design: None,
        pipe_ends: None,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: true,
        unit_enabled: false,
        opening: 1.0,
        pump_reversed: false,
        thermal: matches!(kind, EquipmentKind::Condenser | EquipmentKind::Reboiler).then_some(
            ThermalSettings {
                mode: HeatControlMode::Manual,
                ..Default::default()
            },
        ),
        reading: None,
    }
}

struct Builder {
    devices: BTreeMap<u64, EquipmentSnapshot>,
    next: u64,
}
impl Builder {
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
                assert_eq!(before, after.map(|v| -v));
                d.axis = before.iter().position(|&v| v != 0).unwrap() as u8;
                d.pump_reversed = before[usize::from(d.axis)] > 0;
            }
            assert!(self.devices.insert(id, d).is_none());
        }
    }
}

/// IDs: reboiler 1, condenser 2, feed/bottom/condensate 3/4/5,
/// hot supply/return 6/7, cold supply/return 8/9, pumps 10/11/12,
/// valves 13..16. Independent liquid tee is 21, vessels 20/22/23,
/// pump 24, valves 25..27. Pipes start at 100. All units start stopped.
pub fn fixture(offset: [i32; 3]) -> BTreeMap<u64, EquipmentSnapshot> {
    use EquipmentKind::*;
    let mut b = Builder {
        devices: BTreeMap::new(),
        next: 100,
    };
    for (id, kind, origin) in [
        (1, Reboiler, [0, 0, 0]),
        (2, Condenser, [6, 1, 0]),
        (3, Vessel, [-5, 0, 0]),
        (4, Vessel, [7, 0, -4]),
        (5, Vessel, [12, 2, 0]),
        (6, Tank, [-5, 0, 2]),
        (7, Tank, [6, 0, 6]),
        (8, Tank, [0, 1, 4]),
        (9, Tank, [12, 1, 2]),
        (20, Vessel, [20, 0, 0]),
        (21, Tee, [24, 0, 0]),
        (22, Vessel, [29, 0, 0]),
        (23, Vessel, [29, 0, 4]),
    ] {
        b.devices.insert(id, device(id, kind, origin));
    }
    b.devices.get_mut(&21).unwrap().axis = 3; // X trunk and +Z branch.
    b.path(
        (3, 1),
        (1, 0),
        &[[-3, 0, 0], [-2, 0, 0], [-1, 0, 0]],
        &[([-3, 0, 0], 10, Pump), ([-2, 0, 0], 13, Valve)],
    );
    b.path(
        (1, 2),
        (2, 0),
        &[[2, 2, 0], [3, 2, 0], [4, 2, 0], [5, 2, 0]],
        &[],
    );
    b.path((2, 1), (5, 0), &[[9, 2, 0], [10, 2, 0], [11, 2, 0]], &[]);
    b.path(
        (1, 1),
        (4, 0),
        &[
            [3, 0, 0],
            [4, 0, 0],
            [4, 0, -1],
            [4, 0, -2],
            [4, 0, -3],
            [4, 0, -4],
            [5, 0, -4],
            [6, 0, -4],
        ],
        &[([3, 0, 0], 14, Valve)],
    );
    b.path(
        (6, 1),
        (1, 3),
        &[[-3, 0, 2], [-2, 0, 2], [-1, 0, 2]],
        &[([-3, 0, 2], 11, Pump), ([-2, 0, 2], 15, Valve)],
    );
    b.path(
        (1, 4),
        (7, 0),
        &[
            [3, 0, 2],
            [3, 0, 3],
            [3, 0, 4],
            [3, 0, 5],
            [3, 0, 6],
            [4, 0, 6],
            [5, 0, 6],
        ],
        &[],
    );
    b.path(
        (8, 1),
        (2, 2),
        &[
            [2, 1, 4],
            [3, 1, 4],
            [4, 1, 4],
            [4, 1, 3],
            [4, 1, 2],
            [5, 1, 2],
        ],
        &[([2, 1, 4], 12, Pump), ([3, 1, 4], 16, Valve)],
    );
    b.path((2, 3), (9, 0), &[[9, 1, 2], [10, 1, 2], [11, 1, 2]], &[]);
    let tee_port = |normal| {
        ports(&b.devices[&21])
            .iter()
            .position(|p| p.normal == normal)
            .unwrap()
    };
    let tee_in = tee_port([-1, 0, 0]);
    let tee_right = tee_port([1, 0, 0]);
    let tee_branch = tee_port([0, 0, 1]);
    b.path(
        (20, 1),
        (21, tee_in),
        &[[22, 0, 0], [23, 0, 0]],
        &[([22, 0, 0], 24, Pump), ([23, 0, 0], 25, Valve)],
    );
    b.path(
        (21, tee_right),
        (22, 0),
        &[[25, 0, 0], [26, 0, 0], [27, 0, 0], [28, 0, 0]],
        &[([25, 0, 0], 26, Valve)],
    );
    b.path(
        (21, tee_branch),
        (23, 0),
        &[
            [24, 0, 1],
            [24, 0, 2],
            [24, 0, 3],
            [24, 0, 4],
            [25, 0, 4],
            [26, 0, 4],
            [27, 0, 4],
            [28, 0, 4],
        ],
        &[([24, 0, 1], 27, Valve)],
    );
    for d in b.devices.values_mut() {
        d.origin = std::array::from_fn(|i| d.origin[i] + offset[i]);
        assert!(d.valid(), "invalid fixture device {}", d.id);
    }
    b.devices
}
