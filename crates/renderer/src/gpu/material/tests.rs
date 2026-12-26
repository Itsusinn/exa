use super::*;
use crate::{packet::Packet, Packed};
use exa_client_runtime::terrain::Geometry;
use exa_client_session::{presentation::near::terrain_surfaces, session::Model};
use exa_protocol::{
    AIR, BASALT, BIRCH_LEAVES, BIRCH_WOOD, CHEST, CLAY, COAL_ORE, COPPER_ORE, DIRT, GRASS, GRAVEL,
    ICE, IRON_ORE, LEAVES, MOSS_STONE, PINE_LEAVES, PINE_WOOD, PLANK, ROAD_LANDING, SAND,
    SANDSTONE, SNOW, STONE, WATER, WOOD,
};

mod offscreen;

#[test]
fn check_every_layer_before_upload() {
    fn levels(side: usize) -> Vec<Vec<u8>> {
        (0..=side.ilog2())
            .map(|mip| vec![0; 4 * (side >> mip).pow(2)])
            .collect()
    }
    let mut maps = Maps {
        color: std::array::from_fn(|_| levels(1024)),
        surface: std::array::from_fn(|_| levels(1024)),
        granular: levels(512),
    };
    validate(&maps).unwrap();
    for layer in 0..4 {
        maps.color[layer][10].push(0);
        assert!(validate(&maps).is_err());
        maps.color[layer][10].pop();
        maps.surface[layer][1].pop();
        assert!(validate(&maps).is_err());
        maps.surface[layer][1].push(0);
    }
    validate(&maps).unwrap();
    maps.granular.pop();
    assert!(validate(&maps).is_err());
    maps.granular.push(vec![0; 4]);
    validate(&maps).unwrap();
    maps.color[3].push(Vec::new());
    assert!(validate(&maps).is_err());
}

#[test]
fn comparison_options_do_not_disable_unrelated_layers() {
    let mut options = MaterialOptions::default();
    assert_eq!(options.bits(), 127);
    options.enabled = false;
    assert_eq!(options.bits(), 127);
    options.microdetail = false;
    options.bevel = false;
    options.vegetation = false;
    assert_eq!(options.bits(), 127 ^ 4 ^ 32);
}

// Two adjacent sections with visible front and rear faces. Order bottom to top, then by increasing world X.
const ROWS: [[u8; 8]; 4] = [
    [SAND, CLAY, SNOW, ICE, GRAVEL, ROAD_LANDING, CHEST, DIRT],
    [
        STONE, MOSS_STONE, SANDSTONE, BASALT, IRON_ORE, COAL_ORE, COPPER_ORE, GRASS,
    ],
    [
        LEAVES,
        BIRCH_LEAVES,
        PINE_LEAVES,
        GRASS,
        GRASS,
        GRASS,
        GRASS,
        DIRT,
    ],
    [
        WOOD, PINE_WOOD, BIRCH_WOOD, PLANK, PLANK, STONE, STONE, GRASS,
    ],
];

fn gallery() -> Result<Vec<Packed>> {
    let mut model = Model::default();
    let origins = [[-16, 0, -16], [0, 0, -16]];
    for origin in origins {
        ensure!(model.terrain.apply_chunk(origin, &[AIR; 4096]));
    }
    for (row, blocks) in ROWS.iter().enumerate() {
        for (col, &block) in blocks.iter().enumerate() {
            model
                .terrain
                .set([col as i32 - 4, row as i32 + 2, -2], block);
        }
    }
    // Add corner occlusion outside the wall without blocking front sample areas.
    model.terrain.set([-5, 3, -3], PLANK);
    model.terrain.set([-5, 2, -2], WATER);
    let mut vertices = Vec::new();
    for origin in origins {
        let (solid, water, _) = terrain_surfaces(&model, origin);
        let packet = Packet::upload(
            &Geometry::Near {
                solid,
                water,
                anchors: vec![],
            },
            |v| Ok(v.to_vec()),
        )?;
        vertices.extend_from_slice(&packet.buffer.unwrap()[..packet.split as usize]);
    }
    Ok(vertices)
}

#[test]
fn signed_gallery_covers_production_patterns_and_masks() -> Result<()> {
    let data = gallery()?;
    for pattern in 1..=14 {
        assert!(data.iter().any(|v| v[12] == pattern), "{pattern}");
    }
    for tag in [DIRT | 64, SAND | 32, STONE | 128, 255] {
        assert!(data.iter().any(|v| v[13] as u8 == tag), "{tag}");
    }
    assert!(data.iter().any(|v| v[13] & 0xff00 != 0));
    assert!(data.iter().any(|v| v[13] & 0xf0000 != 0));
    for axis in 3..6 {
        for sign in [-1., 1.] {
            assert!(data.iter().any(|v| f32::from_bits(v[axis]) == sign));
        }
    }
    Ok(())
}
