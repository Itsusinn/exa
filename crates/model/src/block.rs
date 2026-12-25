#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

pub const AIR: u8 = 0;
pub const GRASS: u8 = 1;
pub const DIRT: u8 = 2;
pub const STONE: u8 = 3;
pub const WOOD: u8 = 4;
pub const LEAVES: u8 = 5;
pub const WATER: u8 = 6;
pub const PLANK: u8 = 7;
pub const CHEST: u8 = 8;
pub const SAND: u8 = 9;
pub const SANDSTONE: u8 = 10;
pub const GRAVEL: u8 = 11;
pub const CLAY: u8 = 12;
pub const SNOW: u8 = 13;
pub const ICE: u8 = 14;
pub const MOSS_STONE: u8 = 15;
pub const BASALT: u8 = 16;
pub const BIRCH_WOOD: u8 = 17;
pub const BIRCH_LEAVES: u8 = 18;
pub const PINE_WOOD: u8 = 19;
pub const PINE_LEAVES: u8 = 20;
pub const COAL_ORE: u8 = 21;
pub const IRON_ORE: u8 = 22;
pub const COPPER_ORE: u8 = 23;
pub const ROAD_STEP: u8 = 52;
pub const ROAD_LANDING: u8 = 56;
/// Append-only IDs: wire values and archive palette names stay stable.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const BLOCK_IDS: [&str; 57] = [
    "game:air",
    "game:grass",
    "game:dirt",
    "game:stone",
    "game:wood",
    "game:leaves",
    "game:water",
    "game:plank",
    "game:chest",
    "game:sand",
    "game:sandstone",
    "game:gravel",
    "game:clay",
    "game:snow",
    "game:ice",
    "game:moss_stone",
    "game:basalt",
    "game:birch_wood",
    "game:birch_leaves",
    "game:pine_wood",
    "game:pine_leaves",
    "game:coal_ore",
    "game:iron_ore",
    "game:copper_ore",
    "game:furniture/bed",
    "game:furniture/bed_nx",
    "game:furniture/bed_nz",
    "game:furniture/bed_px",
    "game:furniture/table",
    "game:furniture/table_nx",
    "game:furniture/table_nz",
    "game:furniture/table_px",
    "game:furniture/chair",
    "game:furniture/chair_nx",
    "game:furniture/chair_nz",
    "game:furniture/chair_px",
    "game:furniture/cabinet",
    "game:furniture/cabinet_nx",
    "game:furniture/cabinet_nz",
    "game:furniture/cabinet_px",
    "game:furniture/shelf",
    "game:furniture/shelf_nx",
    "game:furniture/shelf_nz",
    "game:furniture/shelf_px",
    "game:furniture/medical_cabinet",
    "game:furniture/medical_cabinet_nx",
    "game:furniture/medical_cabinet_nz",
    "game:furniture/medical_cabinet_px",
    "game:furniture/toolbox",
    "game:furniture/toolbox_nx",
    "game:furniture/toolbox_nz",
    "game:furniture/toolbox_px",
    "game:road/step",
    "game:road/step_nx",
    "game:road/step_nz",
    "game:road/step_px",
    "game:road/landing",
];
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (block < 57)))]
pub fn valid_block(block: u8) -> bool {
    (block as usize) < BLOCK_IDS.len()
}
