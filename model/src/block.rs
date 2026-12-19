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
/// Append-only IDs: wire values and archive palette names stay stable.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const BLOCK_IDS: [&str; 24] = [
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
];
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (block < 24)))]
pub fn valid_block(block: u8) -> bool {
    (block as usize) < BLOCK_IDS.len()
}
