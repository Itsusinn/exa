use super::*;
use exa_model::{block::STONE, Equipment};

fn pipe(id: u64, origin: Cell, axis: u8) -> Equipment {
    Equipment {
        id,
        revision: 7,
        kind: EquipmentKind::Pipe,
        origin,
        axis,
        contents: vec![],
        internal_energy_j: 0.0,
        enabled: false,
        unit_enabled: false,
        utility: None,
        opening: 1.0,
        pump_reversed: false,
        pipe_ends: None,
        tank_size: None,
        column_design: None,
        thermal: None,
        reading: None,
    }
}

fn anchor(id: u64, port: u8) -> PipeAnchor {
    PipeAnchor {
        id,
        revision: 7,
        port,
    }
}

fn grid() -> Grid {
    let mut grid = Grid::unknown();
    for x in [-16, 0, 16, 32] {
        for y in [0, 16, 32] {
            for z in [-16, 0, 16] {
                assert!(grid.apply_chunk([x, y, z], &vec![AIR; 4096]));
            }
        }
    }
    grid
}

fn endpoints_at(grid: &mut Grid, a: Cell, b: Cell) -> (PipeAnchor, PipeAnchor) {
    grid.equipment.insert(1, pipe(1, a, 0));
    grid.equipment.insert(2, pipe(2, b, 0));
    (anchor(1, 1), anchor(2, 0))
}

#[test]
fn equal_cost_detours_keep_the_first_face_and_allow_other_valid_proposals() {
    let mut g = grid();
    let (a, b) = endpoints_at(&mut g, [-1, 4, 0], [3, 4, 0]);
    g.set([1, 4, 0], STONE);
    let detour = |y| [[0, 4, 0], [0, y, 0], [1, y, 0], [2, y, 0], [2, 4, 0]];
    assert_eq!(plan(&g, a, b).unwrap(), detour(3));
    assert_eq!(
        validate(&g, a, b, &detour(5)).unwrap(),
        [[0, 3], [1, 2], [0, 1], [0, 2], [1, 3]]
    );
    g.set([0, 3, 0], STONE);
    assert_eq!(plan(&g, a, b).unwrap(), detour(5));
    assert_eq!(
        validate(&g, a, b, &detour(3)).unwrap_err(),
        "pipe route is blocked, unknown, or crosses a rack vertically"
    );
}

#[test]
fn fewer_bends_beat_the_first_face_even_when_distances_match() {
    let mut g = grid();
    g.equipment.insert(1, pipe(1, [0, 4, -1], 2));
    g.equipment.insert(2, pipe(2, [3, 4, 2], 0));
    assert_eq!(
        plan_segments(&g, anchor(1, 1), anchor(2, 0)).unwrap(),
        [
            ([0, 4, 0], [4, 5]),
            ([0, 4, 1], [4, 5]),
            ([0, 4, 2], [1, 4]),
            ([1, 4, 2], [0, 1]),
            ([2, 4, 2], [0, 1]),
        ]
    );
}

#[test]
fn both_ports_must_be_open_before_checking_the_first_build_cell() {
    let mut g = grid();
    g.equipment.insert(1, pipe(1, [0, 1, 0], 1));
    let a = anchor(1, 0);
    let b = anchor(2, 0);
    let check = |g: &Grid, end, expected: &str| {
        assert_eq!(plan(g, a, end).unwrap_err(), expected);
        assert_eq!(plan_segments(g, a, end).unwrap_err(), expected);
        assert_eq!(validate(g, a, end, &[[0, 0, 0]]).unwrap_err(), expected);
    };
    assert_eq!(
        validate(&g, a, a, &[]).unwrap_err(),
        "pipe route must contain 1 to 32 new pipe cells"
    );
    check(&g, a, "choose ports on two different devices");
    check(&g, b, "pipe anchor is no longer loaded");
    g.equipment.insert(2, pipe(2, [4, 1, 0], 0));
    check(
        &g,
        PipeAnchor { revision: 8, ..b },
        "pipe anchor revision changed",
    );
    check(&g, anchor(2, 2), "pipe anchor has no such port");
    g.equipment.insert(3, pipe(3, [3, 1, 0], 0));
    check(&g, b, "pipe anchor is already connected");
    g.equipment.remove(&3);
    check(&g, b, "pipe anchor faces outside build bounds");
}

#[test]
fn vertical_route_detours_a_rack_across_section_height() {
    let mut g = grid();
    let (a, b) = endpoints_at(&mut g, [-1, 15, 0], [1, 17, 0]);
    let mut rack = pipe(3, [0, 16, 0], 0);
    rack.kind = EquipmentKind::PipeRack;
    g.equipment.insert(3, rack);
    assert_eq!(
        validate(&g, a, b, &[[0, 15, 0], [0, 16, 0], [0, 17, 0]]).unwrap_err(),
        "pipe route is blocked, unknown, or crosses a rack vertically"
    );
    let cells = plan(&g, a, b).unwrap();
    assert_eq!(cells.len(), 5);
    assert!(!cells.contains(&[0, 16, 0]));
    let faces = validate(&g, a, b, &cells).unwrap();
    assert_eq!(
        plan_segments(&g, a, b).unwrap(),
        cells.into_iter().zip(faces).collect::<Vec<_>>()
    );
}

#[test]
fn sealed_start_runs_out_of_candidates_before_the_expansion_limit() {
    let mut g = grid();
    let (a, b) = endpoints_at(&mut g, [-1, 4, 0], [3, 4, 0]);
    for cell in [[1, 4, 0], [0, 3, 0], [0, 5, 0], [0, 4, -1], [0, 4, 1]] {
        g.set(cell, STONE);
    }
    assert_eq!(
        plan(&g, a, b).unwrap_err(),
        "no pipe route through known free cells"
    );
}

#[test]
fn stale_queue_entries_spend_the_expansion_budget() {
    // A 15 x 6 x 16 box has only 7,788 directed edges before obstructions.
    // Reaching 8192 pops requires counting superseded arrivals as well.
    let mut g = Grid::unknown();
    assert!(g.apply_chunk([0; 3], &vec![STONE; 4096]));
    for x in 0..15 {
        for y in 1..=6 {
            for z in 0..16 {
                g.set([x, y, z], AIR);
            }
        }
    }
    let (a, b) = endpoints_at(&mut g, [6, 3, 7], [10, 3, 7]);
    for cell in [[8, 3, 7], [9, 2, 7], [9, 4, 7], [9, 3, 6], [9, 3, 8]] {
        g.set(cell, STONE);
    }
    assert_eq!(
        plan(&g, a, b).unwrap_err(),
        "pipe route search reached its 8192 expansion limit"
    );
}

#[test]
fn route_crosses_height_and_negative_sections_with_exact_connected_ends() {
    let mut g = grid();
    g.equipment.insert(1, pipe(1, [-4, 4, -2], 0));
    g.equipment.insert(2, pipe(2, [3, 7, 4], 2));
    let a = anchor(1, 1);
    let b = anchor(2, 0);
    let cells = plan(&g, a, b).unwrap();
    assert_eq!(cells.first(), Some(&[-3, 4, -2]));
    assert_eq!(cells.last(), Some(&[3, 7, 3]));
    assert_eq!(cells, plan(&g, a, b).unwrap());
    let ends = validate(&g, a, b, &cells).unwrap();
    assert_eq!(
        plan_segments(&g, a, b).unwrap(),
        cells
            .iter()
            .copied()
            .zip(ends.iter().copied())
            .collect::<Vec<_>>()
    );
    assert!(ends.iter().any(|pair| pair[0] / 2 != pair[1] / 2));
    let mut laid = vec![];
    for (i, (&origin, &faces)) in cells.iter().zip(&ends).enumerate() {
        let mut d = pipe(i as u64 + 3, origin, 0);
        d.pipe_ends = Some(faces);
        assert!(d.valid());
        laid.push(d);
    }
    let start = anchor_port(&g, a).unwrap();
    let end = anchor_port(&g, b).unwrap();
    assert!(equipment::ports(&laid[0])
        .into_iter()
        .any(|p| equipment::connected(start, p)));
    assert!(equipment::ports(laid.last().unwrap())
        .into_iter()
        .any(|p| equipment::connected(end, p)));
    for pair in laid.windows(2) {
        assert_eq!(
            equipment::ports(&pair[0])
                .into_iter()
                .filter(|a| {
                    equipment::ports(&pair[1])
                        .into_iter()
                        .any(|b| equipment::connected(*a, b))
                })
                .count(),
            1
        );
    }
    for d in laid {
        g.equipment.insert(d.id, d);
    }
    assert!(anchor_cell(&g, a).is_err());
}

#[test]
fn route_detours_obstacles_rejects_unknown_and_does_not_mutate_grid() {
    let mut g = grid();
    let (a, b) = endpoints_at(&mut g, [-2, 4, 0], [3, 4, 0]);
    g.set([1, 4, 0], STONE);
    let before = g.clone();
    let cells = plan(&g, a, b).unwrap();
    assert!(!cells.contains(&[1, 4, 0]));
    assert_eq!(g, before);
    assert!(validate(&g, a, b, &[[-1, 4, 0], [0, 4, 0], [1, 4, 0], [2, 4, 0]]).is_err());
    g.blocks.clear();
    assert!(plan(&g, a, b).is_err());
    assert_eq!(
        plan_segments(&g, a, b).unwrap_err(),
        "pipe route endpoint is blocked or unknown"
    );
}

#[test]
fn validation_rejects_stale_broken_repeated_overlong_and_folded_routes() {
    let mut g = grid();
    let (a, b) = endpoints_at(&mut g, [-1, 4, 0], [4, 4, 0]);
    let cells = plan(&g, a, b).unwrap();
    let mut stale = a;
    stale.revision += 1;
    assert!(validate(&g, stale, b, &cells).is_err());
    assert!(validate(&g, a, b, &[]).is_err());
    let mut broken = cells.clone();
    broken[1] = [i32::MIN, 4, 0];
    assert!(validate(&g, a, b, &broken).is_err());
    let mut repeated = cells.clone();
    repeated.insert(1, cells[0]);
    assert!(validate(&g, a, b, &repeated).is_err());
    assert!(validate(&g, a, b, &vec![cells[0]; MAX_PIPE_ROUTE + 1]).is_err());
    g.equipment.insert(2, pipe(2, [0, 4, 1], 0));
    // Both anchors now face away from the one-cell proposal, not through it.
    assert!(validate(&g, a, b, &[[0, 4, 0]]).is_err());
}

#[test]
fn exact_length_budget_and_bounded_unreachable_search() {
    let mut g = grid();
    let (a, b) = endpoints_at(&mut g, [-1, 4, 0], [32, 4, 0]);
    assert_eq!(plan(&g, a, b).unwrap().len(), MAX_PIPE_ROUTE);
    g.equipment.get_mut(&2).unwrap().origin[0] = 33;
    assert!(plan(&g, a, b).is_err());
    assert_eq!(
        plan_segments(&g, a, b).unwrap_err(),
        "pipe route exceeds 32 new cells"
    );
    let (a, b) = endpoints_at(&mut g, [-8, 16, 0], [8, 16, 0]);
    let end = anchor_cell(&g, b).unwrap();
    for f in 0..6 {
        let n = equipment::face_normal(f).unwrap();
        g.set(std::array::from_fn(|i| end[i] + n[i]), STONE);
    }
    let before = g.clone();
    assert!(plan(&g, a, b).is_err());
    assert_eq!(
        plan_segments(&g, a, b).unwrap_err(),
        "pipe route search reached its 8192 expansion limit"
    );
    assert_eq!(g, before);
}

#[test]
fn anchor_requires_visible_free_port_and_checked_world_ray() {
    let mut g = grid();
    g.equipment.insert(1, pipe(1, [5, 4, 5], 0));
    let yaw = std::f32::consts::PI * 1.5;
    assert_eq!(
        resolve_anchor(&g, [8.0, 3.0, 5.5], yaw, 0.0).unwrap(),
        anchor(1, 1)
    );
    assert!(resolve_anchor(&g, [11.0, 3.0, 5.5], yaw, 0.0).is_err());
    g.set([7, 4, 5], STONE);
    assert!(resolve_anchor(&g, [8.0, 3.0, 5.5], yaw, 0.0).is_err());
    g.set([7, 4, 5], AIR);
    g.equipment.insert(2, pipe(2, [6, 4, 5], 0));
    assert!(anchor_cell(&g, anchor(1, 1)).is_err());
}

#[test]
fn single_cell_corner_and_horizontal_rack_share_geometry_without_false_ports() {
    let mut g = grid();
    g.equipment.insert(1, pipe(1, [-1, 4, 0], 0));
    g.equipment.insert(2, pipe(2, [0, 4, 1], 2));
    let mut rack = pipe(3, [0, 4, 0], 0);
    rack.kind = EquipmentKind::PipeRack;
    g.equipment.insert(3, rack.clone());
    let a = anchor(1, 1);
    let b = anchor(2, 0);
    assert_eq!(plan(&g, a, b).unwrap(), vec![[0, 4, 0]]);
    assert_eq!(validate(&g, a, b, &[[0, 4, 0]]).unwrap(), vec![[0, 5]]);
    assert_eq!(plan_segments(&g, a, b).unwrap(), [([0, 4, 0], [0, 5])]);
    let mut bend = pipe(4, [0, 4, 0], 0);
    bend.pipe_ends = Some([0, 5]);
    assert!(equipment::rack_compatible(&rack, &bend));
    assert!(equipment::ports(&rack).is_empty());
    for a in equipment::collision_boxes(&rack) {
        for b in equipment::collision_boxes(&bend) {
            assert!(!a.overlaps(&b));
        }
    }
    g.equipment.get_mut(&2).unwrap().origin = [0, 5, 0];
    g.equipment.get_mut(&2).unwrap().axis = 1;
    assert!(validate(&g, a, b, &[[0, 4, 0]]).is_err());
}

#[test]
fn checked_pairs_follow_model_normals_and_reject_nonlocal_loops() {
    let origin = [0, 4, 0];
    for face in 0..6 {
        let normal = equipment::face_normal(face).unwrap();
        let next = std::array::from_fn(|i| origin[i] + normal[i]);
        let cells = [origin, next];
        let rooms = [Some(Room::Free); 2];
        let side = (face + 2) % 6;
        let mut expected = [[side, face], [face ^ 1, side]];
        expected.iter_mut().for_each(|p| p.sort_unstable());
        assert_eq!(
            path::check(&cells, &rooms, origin, side, next, side).unwrap(),
            expected
        );
        assert!(path::check(&cells, &rooms, origin, face, next, side).is_err());
        assert!(path::check(&cells, &rooms, origin, side, next, face ^ 1).is_err());
        assert!(path::check(&cells, &rooms, next, side, next, side).is_err());
    }
    let cells = [origin, [1, 4, 0], [1, 4, 1], [0, 4, 1], origin];
    assert!(
        path::check(&cells, &[Some(Room::Free); 5], origin, 0, origin, 1)
            .unwrap_err()
            .contains("repeats")
    );
    let extreme = [[i32::MIN, 4, 0], [i32::MAX, 4, 0]];
    assert!(path::check(
        &extreme,
        &[Some(Room::Free); 2],
        extreme[0],
        0,
        extreme[1],
        1
    )
    .unwrap_err()
    .contains("overflows"));
}
