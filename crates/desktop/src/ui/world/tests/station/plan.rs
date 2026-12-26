//! Match R7 utility_construction.gd independently of the recipes received at login.
pub const WOOD: &str = "exa:wood";
pub const STONE: &str = "exa:stone";
pub const IRON: &str = "exa:iron_ore";
pub const COPPER: &str = "exa:copper_ore";
pub const BOX: &str = "exa:furniture/toolbox";
pub const COAL: &str = "exa:coal_ore";
pub const PLANK: &str = "exa:plank";
pub const HAMMER: &str = "exa:craft/stone_hammer";
pub const SCRAP: &str = "exa:craft/scrap";
pub const TANK: &str = "exa:tank";
pub const PIPE: &str = "exa:pipe";
pub const VALVE: &str = "exa:valve";
pub const PUMP: &str = "exa:pump";
pub const CABLE: &str = "exa:utility/cable";
pub const GENERATOR: &str = "exa:utility/generator";
pub const INTAKE: &str = "exa:utility/intake";
pub const PURIFIER: &str = "exa:utility/purifier";

pub const RAW: [(&str, i32); 6] = [
    (WOOD, 4),
    (STONE, 4),
    (IRON, 12),
    (COPPER, 4),
    (BOX, 1),
    (COAL, 1),
];
pub const BAR: [&str; 9] = [
    INTAKE, HAMMER, GENERATOR, TANK, PIPE, VALVE, CABLE, PUMP, PURIFIER,
];

// Recipe, effective steps, hammer wear and net changes with the primary output first.
pub type Job = (&'static str, u16, u32, &'static [(&'static str, i32)]);
const BOARD: Job = ("plank_from_oak_log", 60, 0, &[(PLANK, 4), (WOOD, -1)]);
const VESSEL: Job = (
    "utility_tank",
    180,
    3,
    &[(TANK, 1), (IRON, -2), (PLANK, -4)],
);
const WIRE: Job = ("utility_cable", 81, 1, &[(CABLE, 12), (COPPER, -1)]);
pub const JOBS: [Job; 15] = [
    BOARD,
    BOARD,
    BOARD,
    (
        "craft_stone_hammer",
        120,
        0,
        &[(HAMMER, 1), (STONE, -2), (PLANK, -1)],
    ),
    (
        "dismantle_toolbox",
        90,
        2,
        &[(PLANK, 2), (BOX, -1), (SCRAP, 2)],
    ),
    VESSEL,
    VESSEL,
    ("utility_pipe", 120, 2, &[(PIPE, 8), (IRON, -2)]),
    (
        "utility_valve",
        81,
        2,
        &[(VALVE, 1), (IRON, -1), (PLANK, -1)],
    ),
    WIRE,
    WIRE,
    (
        "utility_pump",
        162,
        3,
        &[(PUMP, 1), (IRON, -1), (COPPER, -1), (SCRAP, -1)],
    ),
    (
        "utility_generator",
        216,
        4,
        &[
            (GENERATOR, 1),
            (IRON, -2),
            (COPPER, -1),
            (PLANK, -2),
            (SCRAP, -1),
        ],
    ),
    (
        "utility_intake",
        135,
        3,
        &[(INTAKE, 1), (IRON, -1), (PLANK, -2)],
    ),
    (
        "utility_purifier",
        162,
        3,
        &[(PURIFIER, 1), (IRON, -1), (STONE, -2)],
    ),
];

// X, Z, hotbar index, adjacent cables (-1 for no power hint) and preview contact face.
pub const PLAN: [(i32, i32, usize, i8, u8); 15] = [
    (27, 40, 3, -1, 0),
    (29, 40, 7, 0, 0),
    (30, 40, 5, -1, 0),
    (31, 40, 4, -1, 0),
    (32, 40, 3, -1, 0),
    (27, 39, 0, 0, 0),
    (29, 39, 6, 0, 32),
    (32, 39, 8, 0, 0),
    (27, 38, 6, 0, 32),
    (28, 38, 6, 1, 1),
    (29, 38, 6, 2, 33),
    (30, 38, 6, 1, 1),
    (31, 38, 6, 1, 1),
    (32, 38, 6, 1, 33),
    (30, 37, 2, 1, 32),
];
