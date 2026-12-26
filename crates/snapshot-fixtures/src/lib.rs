//! Protocol data shared by tests of snapshot adoption, sessions and desktop views.
//! Tests drive their own connections, clocks, selection and input.

use exa_protocol::{
    community::{Holder, Notice, Panel, PanelKey, Phase, Resident, Scores, Supplies},
    frontier::{frame::FrontierSnapshot, notices::Notices, private::PrivateSnapshot, PublicScene},
    vehicle::{Driver, VehicleSnapshot, VehicleTarget},
    Actor3d, Body, CharacterLife, ServerMessage, Snapshot3d, SurvivalSnapshot, AIR, CHUNK_EDGE,
    GRAVEL, WORLD_HEIGHT,
};

pub const NPC: u32 = 0x8280_0800;

/// Nine columns in X/Z order. A missing floor yields only air.
pub fn chunks(center: [i32; 2], floor: Option<i32>) -> impl Iterator<Item = ServerMessage> {
    (-1..=1).flat_map(move |x| {
        (-1..=1).flat_map(move |z| {
            const EDGE: usize = CHUNK_EDGE as usize;
            const LAYER: usize = EDGE * EDGE;
            (0..WORLD_HEIGHT).step_by(EDGE).map(move |y| {
                let mut blocks = vec![AIR; LAYER * EDGE];
                if let Some(height) = floor.filter(|h| (y..y + CHUNK_EDGE).contains(h)) {
                    let base = (height - y) as usize * LAYER;
                    blocks[base..base + LAYER].fill(GRAVEL);
                }
                ServerMessage::Chunk3d {
                    origin: [
                        (center[0] + x) * CHUNK_EDGE,
                        y,
                        (center[1] + z) * CHUNK_EDGE,
                    ],
                    blocks,
                }
            })
        })
    })
}

pub fn survival(generation: u32) -> SurvivalSnapshot {
    SurvivalSnapshot {
        life: CharacterLife {
            generation,
            died_at: None,
        },
        death_cause: None,
        craft: None,
        utility: None,
        needs: Default::default(),
        remains: vec![],
    }
}

/// The caller adds visible actors after choosing the player ID and life state.
pub fn snapshot(generation: u32, position: [f32; 3]) -> Snapshot3d {
    Snapshot3d {
        survival: Some(Box::new(survival(generation))),
        seq: 0,
        body: Body {
            position,
            grounded: true,
            ..Default::default()
        },
        flying: false,
        actors: vec![],
        items: vec![],
        hp: 100,
        inventory: Default::default(),
        log: vec![],
        container: None,
        container_error: String::new(),
    }
}

pub fn actor(id: u32, position: [f32; 3]) -> Actor3d {
    Actor3d {
        id,
        position,
        kind: 0,
        yaw: 0.,
        hp: 100,
        max_hp: 100,
    }
}

pub fn standing(id: u32, generation: u32, position: [f32; 3]) -> Snapshot3d {
    Snapshot3d {
        actors: vec![actor(id, position)],
        ..snapshot(generation, position)
    }
}

pub fn scores(generation: u32) -> Scores {
    Scores {
        generation,
        valley_aid: 0,
        road_crew: 0,
    }
}

pub fn private(player_id: u32, generation: u32) -> PrivateSnapshot {
    PrivateSnapshot {
        player_id,
        generation,
        elapsed_ticks: 0,
        scores: scores(generation),
        tracking: Default::default(),
        selection: None,
        receipt: None,
        vehicle_result: None,
    }
}

pub fn frontier(tick: u64, private: Option<PrivateSnapshot>) -> FrontierSnapshot {
    FrontierSnapshot {
        tick,
        clock: Default::default(),
        scene: PublicScene::default(),
        notices: Notices::new(vec![]).unwrap(),
        private: private.map(Box::new),
    }
}

pub fn panel(token: u64, scores: Scores, holder: Holder) -> Panel {
    Panel {
        key: PanelKey {
            id: NPC,
            token,
            revision: 2,
        },
        faction: 1,
        scores,
        stock: Supplies {
            planks: 0,
            berries: 0,
            drinks: 0,
            rations: 0,
            bandages: 8,
            scrap: 0,
        },
        created_at: 0,
        tick: 0,
        serial: 1,
        phase: Phase::Active {
            opened_at: 0,
            quantity: 2,
            holder,
        },
    }
}

/// Install the matching public resident and notice. Selection remains up to the test.
pub fn visit(frontier: &mut FrontierSnapshot, token: u64, holder: Holder) -> Panel {
    let quote = panel(token, frontier.private.as_ref().unwrap().scores, holder);
    let resident = Resident {
        id: NPC,
        faction: 1,
        position: [5.5, 4., 8.],
        yaw: 0.,
        greeting: false,
    };
    let (ledger, _) = quote.preview_at(0).unwrap();
    frontier.scene = PublicScene::new(vec![], vec![resident]).unwrap();
    frontier.notices = Notices::new(vec![Notice::from_ledger(NPC, ledger).unwrap()]).unwrap();
    quote
}

pub fn vehicle(target: VehicleTarget, anchor: [f32; 3], driver: Option<u32>) -> VehicleSnapshot {
    VehicleSnapshot {
        target,
        anchor,
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100); 5],
        fuel_millijoules: 0,
        driver: driver.map(|player_id| Driver {
            player_id,
            yaw: 0.,
            pitch: 0.,
        }),
    }
}
