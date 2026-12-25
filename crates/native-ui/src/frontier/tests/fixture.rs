//! Offline fixtures publish snapshots only. Production projections supply buttons, descriptions and revisions.
use super::*;
use exa_client::session::Model;
use exa_protocol::{
    community::{
        Holder, Notice, Panel as Quote, PanelKey, Phase, Resident, Scores, Supplies, Tracking,
    },
    frontier::{
        frame::FrontierSnapshot,
        ground::GroundUpdate,
        notices::Notices,
        private::{PrivateSnapshot, Selection, TrackingPage},
        PublicScene,
    },
    vehicle::{VehicleCargo, VehiclePart, VehicleSnapshot, VehicleTarget},
    Actor3d, Body, CharacterLife, GameMode, InventoryEntry, ServerMessage, Snapshot3d,
    SurvivalSnapshot, AIR, GRAVEL, TICKS_PER_SECOND, WORLD_HEIGHT,
};

const SOURCE: u64 = 8;
const NPC: u32 = 0x8280_0800;

pub(super) struct Scene {
    world: Model,
    snapshot: FrontierSnapshot,
}

impl Scene {
    pub fn new(game: &Controller) -> Self {
        let catalog = game.frame().world.item_registry.clone().unwrap();
        let mut world = Model::default();
        world.begin_online(SOURCE, 1, [0.; 2]).unwrap();
        for message in [
            ServerMessage::ClockSync {
                mode: GameMode::Survival,
                clock: Default::default(),
            },
            ServerMessage::ItemCatalog(catalog),
        ] {
            world.receive_aux(SOURCE, message).unwrap();
        }
        // Distant quests lack near notices. Nearby residents must occur in both public scene and notices.
        let rows: Vec<_> = (100..116)
            .map(|i| Tracking {
                generation: 1,
                id: NPC + i,
                faction: 1,
                position: [2., 26., 16. * i as f32 + 2.],
                tick: 0,
                serial: 1,
                quantity: 2,
                deadline: 480 * TICKS_PER_SECOND,
            })
            .collect();
        let private = PrivateSnapshot {
            player_id: 1,
            generation: 1,
            elapsed_ticks: 0,
            scores: Scores {
                generation: 1,
                valley_aid: 1,
                road_crew: -1,
            },
            tracking: TrackingPage {
                total: 17,
                next_after: Some(rows.last().unwrap().id),
                rows,
                ..Default::default()
            },
            selection: None,
            receipt: None,
            vehicle_result: None,
        };
        let snapshot = FrontierSnapshot {
            tick: 0,
            clock: Default::default(),
            scene: PublicScene::default(),
            notices: Notices::new(vec![]).unwrap(),
            private: Some(Box::new(private)),
        };
        let mut scene = Self { world, snapshot };
        scene.terrain();
        scene
    }

    pub fn apply<'a>(&'a self, frame: &mut Frame<'a>) {
        frame.world = &self.world;
        frame.demo = false;
        frame.connected = true;
        frame.frontier_source = Some(SOURCE);
        frame.render_position = self.world.body.position;
        frame.rotation = [0., -(1.58_f32 / 3.).atan()];
    }

    pub fn garage(&mut self, id: u64, revision: u64) {
        let target = VehicleTarget { id, revision };
        let car = VehicleSnapshot {
            target,
            anchor: [5.5, 4., 6.5],
            yaw: 0.,
            speed_mm_s: 0,
            durability: [Some(100); 5],
            fuel_millijoules: 87,
            driver: None,
        };
        self.snapshot.scene = PublicScene::new(vec![car], vec![]).unwrap();
        let cargo = VehicleCargo {
            target,
            slots: Some(std::array::from_fn(|_| None)),
        };
        self.private().selection = Some(Selection::Vehicle(Box::new(cargo)));
        self.publish();
    }

    pub fn talk(&mut self, token: u64) {
        let npc = Resident {
            id: NPC,
            faction: 1,
            position: [5.5, 4., 8.],
            yaw: 0.,
            greeting: false,
        };
        let quote = Quote {
            key: PanelKey {
                id: NPC,
                token,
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
                holder: Holder::Posted,
            },
        };
        let ledger = quote.preview_at(0).unwrap().0;
        self.snapshot.notices =
            Notices::new(vec![Notice::from_ledger(NPC, ledger).unwrap()]).unwrap();
        self.snapshot.scene = PublicScene::new(vec![], vec![npc]).unwrap();
        self.private().selection = Some(Selection::Resident(quote));
        self.publish();
    }

    /// Inject paging echoes only into the offline Model. The closure never connects to Session or the network.
    pub fn tail(&mut self, action: Action) {
        let Action::Next(turn) = action else { panic!() };
        let req = self.world.request_page(SOURCE, turn, |_| Ok(())).unwrap();
        let page = &mut self.private().tracking;
        assert_eq!(req.after, page.next_after);
        page.request_id = req.request_id;
        page.after = req.after;
        page.next_after = None;
        let mut row = *page.rows.last().unwrap();
        row.id += 1;
        row.position[2] += 16.;
        page.rows = vec![row];
        self.publish();
    }

    fn terrain(&mut self) {
        for x in [-16, 0, 16] {
            for z in [-16, 0, 16] {
                for y in (0..WORLD_HEIGHT).step_by(16) {
                    let mut blocks = vec![AIR; 4096];
                    if y == 0 {
                        blocks[768..1024].fill(GRAVEL);
                    }
                    let chunk = ServerMessage::Chunk3d {
                        origin: [x, y, z],
                        blocks,
                    };
                    self.world.receive_aux(SOURCE, chunk).unwrap();
                }
            }
        }
    }

    pub fn placements(&mut self) {
        self.world.inventory.slots.fill(Some(InventoryEntry {
            item_id: VehiclePart::Frame.item_id().into(),
            quantity: 1,
            instance: None,
        }));
        self.publish();
    }

    fn private(&mut self) -> &mut PrivateSnapshot {
        self.snapshot.private.as_deref_mut().unwrap()
    }

    pub fn advance(&mut self) {
        self.snapshot.clock.advance_tick();
        self.private().elapsed_ticks += 1;
        for row in &mut self.private().tracking.rows {
            row.tick += 1;
        }
        self.publish();
    }

    fn publish(&mut self) {
        let position = [5.5, 4., 9.5];
        let state = Snapshot3d {
            seq: 0,
            survival: Some(Box::new(SurvivalSnapshot {
                life: CharacterLife {
                    generation: 1,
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
        self.snapshot.tick += 1;
        let _ = self
            .world
            .receive_world(SOURCE, state, self.snapshot.clone(), GroundUpdate::Inline)
            .unwrap();
    }
}
