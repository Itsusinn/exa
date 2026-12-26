//! Terrain and sight lines for the elevated test circuits.
use exa_protocol::{Equipment, EquipmentKind, AIR, CHUNK_EDGE, STONE, WORLD_HEIGHT};
use exa_server::voxel::VoxelWorld;

// Clear only the footprint of the elevated pad, preserving the natural spawn.
pub(super) fn construction_pad(
    xs: std::ops::Range<i32>,
    zs: std::ops::Range<i32>,
    ceiling: i32,
) -> VoxelWorld {
    let mut world = VoxelWorld::new(12345).unwrap();
    let origins = |r: &std::ops::Range<i32>| {
        (r.start.div_euclid(CHUNK_EDGE) * CHUNK_EDGE..r.end).step_by(CHUNK_EDGE as usize)
    };
    for x in origins(&xs) {
        for z in origins(&zs) {
            for y in (0..WORLD_HEIGHT).step_by(CHUNK_EDGE as usize) {
                let origin = [x, y, z];
                if !world.terrain.blocks.contains_key(&origin) {
                    assert!(world.terrain.apply_chunk(origin, &[AIR; 4096]));
                }
            }
        }
    }
    for x in xs {
        for z in zs.clone() {
            world.terrain.set([x, 80, z], STONE);
            for y in 81..ceiling {
                world.terrain.set([x, y, z], AIR);
            }
        }
    }
    world
}

pub(super) fn aim(feet: [f32; 3], point: [f32; 3]) -> (f32, f32) {
    let d = [
        point[0] - feet[0],
        point[1] - feet[1] - exa_simulation::EYE_HEIGHT,
        point[2] - feet[2],
    ];
    (d[0].atan2(-d[2]), d[1].atan2(d[0].hypot(d[2])))
}

pub(super) fn device_target(device: &Equipment) -> [f32; 3] {
    let [x, y, z] = device.origin.map(|v| v as f32);
    match device.kind {
        EquipmentKind::Tank
        | EquipmentKind::Vessel
        | EquipmentKind::Column
        | EquipmentKind::RefluxColumn => [x + 1.0, y + 1.4, z + 1.0],
        EquipmentKind::HeatExchanger => [x + 1.0, y + 0.5, z + 1.5],
        _ => [x + 0.5, y + 0.5, z + 0.5],
    }
}
