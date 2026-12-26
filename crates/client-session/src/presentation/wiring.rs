//! Drawing ownership of short, unpowered decorative spans in a near snapshot.
//! No traversal, network identity, or eligibility to run a device is implied.
use exa_protocol::EquipmentKind;
use exa_simulation::equipment::face_normal;

/// Bits in -X,+X,-Y,+Y,-Z,+Z order. Only cables own spans in the world.
/// A ghost temporarily draws all of its would-be connections itself, leaving
/// the committed geometry unchanged even when the player cancels placement.
pub fn faces(
    origin: [i32; 3],
    kind: EquipmentKind,
    preview: bool,
    mut at: impl FnMut([i32; 3]) -> Option<EquipmentKind>,
) -> u8 {
    use EquipmentKind::{Cable, Generator, Pump, WaterIntake, WaterPurifier};
    let endpoint = |k| matches!(k, Generator | Pump | WaterIntake | WaterPurifier);
    if kind != Cable && !(preview && endpoint(kind)) {
        return 0;
    }
    let mut mask = 0;
    for face in 0..6 {
        let Some(normal) = face_normal(face) else {
            continue;
        };
        let mut cell = origin;
        let axis = usize::from(face / 2);
        let Some(position) = cell[axis].checked_add(normal[axis]) else {
            continue;
        };
        cell[axis] = position;
        let Some(other) = at(cell) else { continue };
        // The positive face owns a cable-to-cable span, regardless of ID order.
        if (other == Cable && (preview || face % 2 == 1)) || (kind == Cable && endpoint(other)) {
            mask |= 1 << face;
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use EquipmentKind::*;

    #[test]
    fn committed_edges_have_one_owner_and_preview_works_from_either_end() {
        let center = [-16, 1, -1];
        for face in 0..6 {
            let delta = face_normal(face).unwrap();
            let neighbor = std::array::from_fn(|i| center[i] + delta[i]);
            for kind in [Generator, Cable, Pump, WaterIntake, WaterPurifier] {
                let cells = HashMap::from([(center, Cable), (neighbor, kind)]);
                let at = |cell| cells.get(&cell).copied();
                let a = faces(center, Cable, false, at);
                let b = faces(neighbor, kind, false, at);
                assert_eq!(a.count_ones() + b.count_ones(), 1);
                assert_eq!(faces(center, Cable, true, at), 1 << face);
                assert_eq!(faces(neighbor, kind, true, at), 1 << (face ^ 1));
                if kind != Cable {
                    assert_eq!(a, 1 << face);
                    assert_eq!(b, 0);
                }
            }
        }
    }

    #[test]
    fn multiple_contacts_do_not_join_endpoints_or_skip_empty_cells() {
        let mut cells = HashMap::from([
            ([-1, 1, 0], Cable),
            ([1, 1, 0], Cable),
            ([0, 1, 0], Pump),
            ([0, 2, 0], Generator),
            ([0, 1, -1], Valve),
            ([0, 1, 1], Pipe),
            ([0, 1, 2], WaterPurifier),
        ]);
        let contacts = |cells: &HashMap<_, _>, origin, kind, preview| {
            faces(origin, kind, preview, |cell| cells.get(&cell).copied())
        };
        assert_eq!(contacts(&cells, [0, 1, 0], Pump, false), 0);
        assert_eq!(contacts(&cells, [0, 1, 0], Pump, true), 3);
        assert_eq!(contacts(&cells, [0, 1, 0], Cable, true), 11);
        assert_eq!(contacts(&cells, [-1, 1, 0], Cable, false), 2);
        cells.remove(&[0, 1, 0]);
        assert_eq!(contacts(&cells, [-1, 1, 0], Cable, false), 0);
        assert_eq!(contacts(&cells, [1, 1, 0], Cable, false), 0);
        cells.insert([0, 1, 0], Tank);
        assert_eq!(contacts(&cells, [-1, 1, 0], Cable, false), 0);
    }
}
