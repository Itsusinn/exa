//! Publish test frames through the shared model API. Use the offline demo's production catalogue.
use super::*;
use crate::{Destination, Host};
use exa_client_core::voxel::online::Effects as Adoption;
use exa_protocol::{
    frontier::{frame::FrontierSnapshot, ground::GroundUpdate, notices::Notices},
    Actor3d, Body, CharacterLife, GameMode, ServerMessage, Snapshot3d, SurvivalSnapshot, AIR,
    GRAVEL, WORLD_HEIGHT,
};

pub(super) const NPC: u32 = 0x8280_0800;
pub(super) const SOURCE: u64 = 12;

pub(super) struct Scene {
    pub world: Model,
    pub scope: Scope,
    pub state: FrontierSnapshot,
    pub rotation: [f32; 2],
}

impl Scene {
    pub fn new() -> Self {
        let mut demo = Host::default();
        demo.enter(Destination::Demo);
        let catalog = demo.frame().world.item_registry.clone().unwrap();
        let mut world = Model::default();
        world.begin_online(SOURCE, 1, [0.; 2]).unwrap();
        world
            .receive_aux(
                SOURCE,
                ServerMessage::ClockSync {
                    mode: GameMode::Survival,
                    clock: Default::default(),
                },
            )
            .unwrap();
        world
            .receive_aux(SOURCE, ServerMessage::ItemCatalog(catalog))
            .unwrap();
        for x in [-16, 0, 16] {
            for z in [-16, 0, 16] {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    let mut blocks = vec![AIR; 4096];
                    if y == 0 {
                        blocks[768..1024].fill(GRAVEL);
                    }
                    world
                        .receive_aux(
                            SOURCE,
                            ServerMessage::Chunk3d {
                                origin: [x, y, z],
                                blocks,
                            },
                        )
                        .unwrap();
                }
            }
        }
        Self {
            world,
            scope: Scope::default(),
            state: FrontierSnapshot {
                tick: 0,
                clock: Default::default(),
                scene: PublicScene::default(),
                notices: Notices::new(vec![]).unwrap(),
                private: Some(Box::new(PrivateSnapshot {
                    player_id: 1,
                    generation: 1,
                    elapsed_ticks: 0,
                    scores: Scores {
                        generation: 1,
                        valley_aid: 0,
                        road_crew: 0,
                    },
                    tracking: Default::default(),
                    selection: None,
                    receipt: None,
                    vehicle_result: None,
                })),
            },
            rotation: [0., -0.25],
        }
    }

    pub fn private(&mut self) -> &mut PrivateSnapshot {
        self.state.private.as_deref_mut().unwrap()
    }

    pub fn publish(&mut self) -> Adoption {
        let generation = self.private().generation;
        let position = [5.5, 4., 9.5];
        let snapshot = Snapshot3d {
            seq: 0,
            survival: Some(Box::new(SurvivalSnapshot {
                life: CharacterLife {
                    generation,
                    died_at: None,
                },
                death_cause: None,
                craft: None,
                utility: None,
                needs: Default::default(),
                remains: vec![],
            })),
            body: Body {
                position,
                grounded: true,
                ..Default::default()
            },
            flying: false,
            actors: vec![Actor3d {
                id: 1,
                position,
                kind: 0,
                yaw: 0.,
                hp: 100,
                max_hp: 100,
            }],
            items: vec![],
            hp: 100,
            inventory: self.world.inventory.clone(),
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        self.state.tick += 1;
        self.world
            .receive_world(SOURCE, snapshot, self.state.clone(), GroundUpdate::Inline)
            .unwrap()
    }

    pub fn frame(&self) -> Frame<'_> {
        Frame {
            flow: Flow::World,
            scope: self.scope,
            generation: 1,
            world: &self.world,
            render_position: self.world.body.position,
            rotation: self.rotation,
            seat_pending: !self.world.online().unwrap().allows_input(),
            frontier_source: Some(SOURCE),
            status: "",
            connected: true,
            demo: false,
            local_running: false,
            shutdown_pending: false,
            local_error: false,
        }
    }

    pub fn garage(&mut self, car: VehicleSnapshot) {
        self.state.scene = PublicScene::new(vec![car], vec![]).unwrap();
        self.private().selection = Some(Selection::Vehicle(Box::new(VehicleCargo {
            target: car.target,
            slots: Some(std::array::from_fn(|_| None)),
        })));
        let _ = self.publish();
    }

    pub fn resident(&mut self, holder: Holder) -> Quote {
        let resident = Resident {
            id: NPC,
            faction: 1,
            position: [5.5, 4., 8.],
            yaw: 0.,
            greeting: false,
        };
        let panel = Quote {
            key: PanelKey {
                id: NPC,
                token: 21,
                revision: 2,
            },
            faction: 1,
            scores: self.private().scores,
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
        };
        let (ledger, _) = panel.preview_at(0).unwrap();
        self.state.scene = PublicScene::new(vec![], vec![resident]).unwrap();
        self.state.notices = Notices::new(vec![Notice::from_ledger(NPC, ledger).unwrap()]).unwrap();
        panel
    }
}

pub(super) fn car() -> VehicleSnapshot {
    VehicleSnapshot {
        target: VehicleTarget {
            id: 10,
            revision: 20,
        },
        anchor: [5.5, 4., 6.5],
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100); 5],
        fuel_millijoules: 87,
        driver: None,
    }
}
