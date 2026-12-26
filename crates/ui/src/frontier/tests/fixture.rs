//! Offline fixtures publish snapshots only. Production projections supply buttons, descriptions and revisions.
use super::*;
use exa_client_session::session::Model;
use exa_protocol::{
    community::{Holder, Scores, Tracking},
    frontier::{
        frame::FrontierSnapshot,
        ground::GroundUpdate,
        private::{PrivateSnapshot, Selection, TrackingPage},
        PublicScene,
    },
    vehicle::{VehicleCargo, VehiclePart, VehicleSnapshot, VehicleTarget},
    GameMode, InventoryEntry, ServerMessage, TICKS_PER_SECOND,
};
use exa_snapshot_fixtures::{self as snapshots, NPC};

const SOURCE: u64 = 8;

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
            ..snapshots::private(1, 1)
        };
        let snapshot = snapshots::frontier(0, Some(private));
        for chunk in snapshots::chunks([0, 0], Some(3)) {
            world.receive_aux(SOURCE, chunk).unwrap();
        }
        Self { world, snapshot }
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
            fuel_millijoules: 87,
            ..snapshots::vehicle(target, [5.5, 4., 6.5], None)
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
        let quote = snapshots::visit(&mut self.snapshot, token, Holder::Posted);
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
        let mut state = snapshots::standing(1, 1, [5.5, 4., 9.5]);
        state.inventory = self.world.inventory.clone();
        self.snapshot.tick += 1;
        let _ = self
            .world
            .receive_world(SOURCE, state, self.snapshot.clone(), GroundUpdate::Inline)
            .unwrap();
    }
}
