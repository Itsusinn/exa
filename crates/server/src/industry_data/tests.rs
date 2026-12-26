use super::*;
use exa_model::{block::STONE, ColumnDesign, DistillationSpec, EquipmentKind, TankSize};
use exa_simulation::{
    equipment::{occupied_cells, routed_pipe, Placement, WorldHit},
    palette::CELLS,
};

mod records;

const ORIGIN: [i32; 3] = [-17, 15, -1];
const OVERLAP: &str = "equipment overlaps terrain, unknown space or another device";

fn terrain() -> Grid {
    let mut grid = Grid::unknown();
    for x in [-32, -16] {
        for y in [0, 16] {
            for z in [-16, 0] {
                assert!(grid.apply_chunk([x, y, z], &[AIR; CELLS]));
            }
        }
    }
    grid
}

fn device(kind: EquipmentKind) -> Equipment {
    Placement {
        kind,
        axis: 0,
        tank_size: (kind == EquipmentKind::Tank).then_some(TankSize {
            diameter: 6,
            height: 12,
        }),
        column_design: kind.is_column().then(|| ColumnDesign {
            diameter: 6,
            spec: DistillationSpec {
                trays: 12,
                ..Default::default()
            },
            ..Default::default()
        }),
    }
    .at(
        WorldHit {
            position: [ORIGIN[0], ORIGIN[1] - 1, ORIGIN[2]],
            normal: [0, 1, 0],
            equipment: None,
            distance: 1.0,
        },
        1,
        1,
    )
}

fn capture(grid: &Grid) -> Result<IndustryArchive> {
    IndustryArchive::capture(
        grid,
        0,
        0,
        uuid::Uuid::nil().to_string(),
        1,
        4,
        ExchangeLedger::default(),
    )
}

fn archive(devices: &[&Equipment]) -> IndustryArchive {
    let mut saved = capture(&Grid::unknown()).unwrap();
    saved.equipment = devices
        .iter()
        .map(|d| EquipmentData::capture(d).unwrap())
        .collect();
    saved
}

#[test]
fn dense_pipes_fit_in_one_section_and_a_last_record_overlap_is_rejected() {
    let grid = terrain();
    let mut saved = capture(&Grid::unknown()).unwrap();
    saved.next_id = MAX_EQUIPMENT as u64 + 1;
    let mut counts = BTreeMap::new();
    for i in 0..MAX_EQUIPMENT as i32 {
        let origin = [i % 16 - 16, 17 + i / 256, i / 16 % 16 - 16];
        let pipe = routed_pipe(origin, [0, 1], i as u64 + 1, 1);
        for key in Footprint::of(&pipe).buckets::<OCCUPANCY_EDGE>() {
            *counts.entry(key).or_insert(0) += 1;
        }
        saved.equipment.push(EquipmentData::capture(&pipe).unwrap());
    }
    assert!(counts.values().all(|&n| n <= 64));
    assert_eq!(saved.restore(&grid).unwrap().len(), MAX_EQUIPMENT);
    saved.equipment.last_mut().unwrap().origin = saved.equipment[0].origin;
    assert_eq!(saved.restore(&grid).unwrap_err().to_string(), OVERLAP);
}

#[test]
fn bucket_candidates_match_voxel_occupancy_at_all_eight_corners_and_just_outside() {
    let grid = terrain();
    for kind in [EquipmentKind::Tank, EquipmentKind::RefluxColumn] {
        let large = device(kind);
        let cells = occupied_cells(&large);
        let top = ORIGIN[1] + large.size()[1] - 1;
        for x in [-18, -17, -12, -11] {
            for y in [14, 15, top, top + 1] {
                for z in [-2, -1, 4, 5] {
                    let point = [x, y, z];
                    let pipe = routed_pipe(point, [0, 1], 2, 1);
                    for pair in [[&large, &pipe], [&pipe, &large]] {
                        let restored = archive(&pair).restore(&grid);
                        if cells.contains(&point) {
                            assert_eq!(restored.unwrap_err().to_string(), OVERLAP);
                        } else {
                            let records = restored.unwrap();
                            assert_eq!(records[&1], large);
                            assert_eq!(records[&2], pipe);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn industry_archive_capture_rejects_a_single_shared_corner_between_offset_tanks() {
    let mut grid = terrain();
    let tank = device(EquipmentKind::Tank);
    let mut other = tank.clone();
    other.id = 2;
    other.origin = [-12, 4, -6];
    grid.equipment.insert(1, tank);
    grid.equipment.insert(2, other);
    // The tanks share only [-12, 15, -1]. Neither origin lies inside the other tank.
    assert_eq!(capture(&grid).unwrap_err().to_string(), OVERLAP);
    grid.equipment.get_mut(&2).unwrap().origin[0] += 1;
    let saved = capture(&grid).unwrap();
    let mut empty = terrain();
    empty.equipment.replace(saved.restore(&empty).unwrap());
    assert_eq!(
        rkyv::to_bytes::<Error>(&saved).unwrap().as_slice(),
        rkyv::to_bytes::<Error>(&capture(&empty).unwrap())
            .unwrap()
            .as_slice()
    );
}

#[test]
fn only_one_horizontal_pipe_can_share_a_rack_in_either_order() {
    let grid = terrain();
    let rack = device(EquipmentKind::PipeRack);
    for faces in [[0, 1], [0, 4], [4, 5], [0, 2], [2, 3], [3, 5]] {
        let pipe = routed_pipe(ORIGIN, faces, 2, 1);
        for pair in [[&rack, &pipe], [&pipe, &rack]] {
            let mut saved = archive(&pair);
            if faces.contains(&2) || faces.contains(&3) {
                assert_eq!(saved.restore(&grid).unwrap_err().to_string(), OVERLAP);
                continue;
            }
            assert_eq!(saved.restore(&grid).unwrap().len(), 2);
            for mut third in saved.equipment.clone() {
                third.id = 3;
                saved.equipment.push(third);
                assert_eq!(saved.restore(&grid).unwrap_err().to_string(), OVERLAP);
                saved.equipment.pop();
            }
        }
    }
}

#[test]
fn restore_checks_interior_terrain_and_missing_sections_but_ignores_live_devices() {
    let mut grid = terrain();
    let tank = device(EquipmentKind::Tank);
    let saved = archive(&[&tank]);
    grid.equipment.insert(2, routed_pipe(ORIGIN, [0, 1], 2, 1));
    assert_eq!(saved.restore(&grid).unwrap(), BTreeMap::from([(1, tank)]));
    let interior = [-14, 20, 2];
    grid.set(interior, STONE);
    assert_eq!(saved.restore(&grid).unwrap_err().to_string(), OVERLAP);
    grid.set(interior, AIR);
    grid.blocks.remove(&[-16, 16, 0]);
    assert_eq!(saved.restore(&grid).unwrap_err().to_string(), OVERLAP);
}

#[test]
fn restore_reports_version_revision_overlap_duplicate_and_ledger_in_order() {
    let grid = terrain();
    let pipe = routed_pipe(ORIGIN, [0, 1], 1, 1);
    let mut saved = archive(&[&pipe, &pipe]);
    saved.data_version = 7;
    saved.thermo_revision.clear();
    saved.equipment[1].revision = 2;
    saved.ledger.utility.fuel_loaded_mj = 1;
    let error = |s: &IndustryArchive| s.restore(&grid).unwrap_err().to_string();
    assert_eq!(error(&saved), "unsupported industry archive version");
    saved.data_version = 8;
    assert!(error(&saved).starts_with("unsupported thermodynamic model revision"));
    saved.thermo_revision = crate::thermo::MODEL_REVISION.into();
    assert_eq!(error(&saved), "future equipment identity/revision");
    saved.equipment[1].revision = 1;
    assert_eq!(error(&saved), OVERLAP);
    saved.equipment[1].origin[0] -= 1;
    assert_eq!(error(&saved), "duplicate equipment identity");
    saved.equipment[1].id = 2;
    assert_eq!(error(&saved), "invalid industry exchange ledger");
    saved.ledger.utility.fuel_loaded_mj = 0;
    assert_eq!(saved.restore(&grid).unwrap().len(), 2);
}
