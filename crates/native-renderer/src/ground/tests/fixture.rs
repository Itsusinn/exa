use super::*;
use exa_client::session::Model;
use exa_native_client::{Destination, Flow, Frame, Host, Scope};
use exa_protocol::CharacterLife;
use exa_protocol::{
    community::Scores,
    frontier::{
        frame::FrontierSnapshot,
        ground::{GroundPage, GroundUpdate, PAGE_SIZE},
        notices::Notices,
        private::{PrivateSnapshot, TrackingPage},
        PublicScene,
    },
    Actor3d, Body, DeathCause, GameMode, ItemRegistry, ServerMessage, Snapshot3d, SurvivalSnapshot,
    WorldClock, AIR, WORLD_HEIGHT,
};
use std::sync::OnceLock;

pub const BODY: [f32; 3] = [5.5, 4., 9.];
pub const FIRST: u64 = (1 << 33) + 1;

fn catalog() -> ItemRegistry {
    static ITEMS: OnceLock<ItemRegistry> = OnceLock::new();
    ITEMS
        .get_or_init(|| {
            let mut host = Host::default();
            host.enter(Destination::Demo);
            host.frame().world.item_registry.clone().unwrap()
        })
        .clone()
}

pub fn rows(n: usize, mixed: bool) -> Vec<GroundItem3d> {
    (0..n)
        .map(|i| {
            let (item_id, position) = if mixed {
                let key = match i % 5 {
                    0 => BANDAGE.into(),
                    1 => "exa:stone".into(),
                    2 => "exa:plank".into(),
                    _ => format!("legacy:旧名{i}"),
                };
                (
                    key,
                    [
                        (i % 350) as f32 - 175.,
                        4. + (i % 4) as f32,
                        (i / 350) as f32,
                    ],
                )
            } else {
                (FIELD_SUPPLIES.into(), BODY)
            };
            GroundItem3d {
                id: (i as u32).wrapping_mul(2654435761).wrapping_add(1),
                item_id,
                position,
                instance: None,
            }
        })
        .collect()
}

pub struct World {
    pub model: Model,
    pub connection: u64,
    pub life: CharacterLife,
    pub bags: Vec<RemainsView>,
    pub scene: PublicScene,
    pub peers: Vec<Actor3d>,
}

impl World {
    pub fn new(connection: u64, player: u32) -> Self {
        let mut model = Model::default();
        model.begin_online(connection, player, [0.; 2]).unwrap();
        model
            .receive_aux(
                connection,
                ServerMessage::ClockSync {
                    mode: GameMode::Survival,
                    clock: WorldClock::default(),
                },
            )
            .unwrap();
        model
            .receive_aux(connection, ServerMessage::ItemCatalog(catalog()))
            .unwrap();
        for x in [-16, 0, 16] {
            for z in [-16, 0, 16] {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    model
                        .receive_aux(
                            connection,
                            ServerMessage::Chunk3d {
                                origin: [x, y, z],
                                blocks: vec![AIR; 4096],
                            },
                        )
                        .unwrap();
                }
            }
        }
        Self {
            model,
            connection,
            life: CharacterLife::default(),
            bags: Vec::new(),
            scene: PublicScene::default(),
            peers: Vec::new(),
        }
    }

    pub fn frame(&self) -> Frame<'_> {
        Frame {
            flow: Flow::World,
            scope: Scope::default(),
            generation: 12,
            world: &self.model,
            render_position: [0.; 3],
            rotation: [0.; 2],
            seat_pending: false,
            frontier_source: Some(self.connection),
            status: "",
            connected: true,
            demo: false,
            local_running: false,
            shutdown_pending: false,
            local_error: false,
        }
    }

    pub fn stage(&mut self, rows: &[GroundItem3d], cache: &mut Ground) {
        for offset in (0..rows.len()).step_by(PAGE_SIZE) {
            let page = GroundPage::from_slice(self.model.player_id, FIRST, rows, offset).unwrap();
            self.model
                .receive_ground_page(self.connection, page)
                .unwrap();
            assert!(self.model.ground_items().is_empty());
            assert_eq!(cache.update(&self.frame().render()), Work::default());
            assert!(!cache.published() && cache.is_empty());
        }
    }

    pub fn paged(&mut self, total: usize) {
        self.publish(GroundUpdate::Paged { total }, vec![]);
    }

    pub fn inline(&mut self, items: &[GroundItem3d]) {
        self.publish(GroundUpdate::Inline, items.to_vec());
    }

    pub fn delta(&mut self, removed: Vec<u32>) {
        let state = self.model.online().unwrap().ground_state().unwrap();
        self.publish(
            GroundUpdate::Delta {
                base_tick: state.tick,
                before: state.total,
                removed,
            },
            vec![],
        );
    }

    fn publish(&mut self, update: GroundUpdate, items: Vec<GroundItem3d>) {
        let tick = self.model.online().unwrap().tick().map_or(FIRST, |t| t + 1);
        let player_id = self.model.player_id;
        let generation = self.life.generation;
        let alive = self.life.died_at.is_none();
        let mut world = Snapshot3d {
            seq: 0,
            survival: Some(Box::new(SurvivalSnapshot {
                life: self.life,
                death_cause: (!alive).then_some(DeathCause::Combat),
                craft: None,
                utility: None,
                needs: Default::default(),
                remains: self.bags.clone(),
            })),
            body: Body {
                position: BODY,
                grounded: !self
                    .scene
                    .vehicles()
                    .iter()
                    .any(|r| r.driver.is_some_and(|d| d.player_id == player_id)),
                ..Default::default()
            },
            flying: false,
            actors: if alive {
                vec![Actor3d {
                    id: player_id,
                    position: BODY,
                    kind: 0,
                    yaw: 0.,
                    hp: 100,
                    max_hp: 100,
                }]
            } else {
                vec![]
            },
            items,
            hp: if alive { 100 } else { 0 },
            inventory: Default::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        world.actors.extend_from_slice(&self.peers);
        let frontier = FrontierSnapshot {
            tick,
            clock: WorldClock::default(),
            scene: self.scene.clone(),
            notices: Notices::new(vec![]).unwrap(),
            private: alive.then(|| {
                Box::new(PrivateSnapshot {
                    player_id,
                    generation,
                    elapsed_ticks: 0,
                    scores: Scores {
                        generation,
                        valley_aid: 0,
                        road_crew: 0,
                    },
                    tracking: TrackingPage::default(),
                    selection: None,
                    receipt: None,
                    vehicle_result: None,
                })
            }),
        };
        let _ = self
            .model
            .receive_world(self.connection, world, frontier, update)
            .unwrap();
        assert!(self.model.ready);
    }
}
