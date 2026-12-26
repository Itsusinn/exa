//! Publish test frames through the shared model API. Use the offline demo's production catalogue.
use super::*;
use crate::{Destination, Host};
use exa_client_state::voxel::online::Effects as Adoption;
use exa_protocol::{
    frontier::{frame::FrontierSnapshot, ground::GroundUpdate},
    GameMode, ServerMessage,
};
use exa_snapshot_fixtures as snapshots;

pub(super) use snapshots::NPC;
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
        for chunk in snapshots::chunks([0, 0], Some(3)) {
            world.receive_aux(SOURCE, chunk).unwrap();
        }
        Self {
            world,
            scope: Scope::default(),
            state: snapshots::frontier(0, Some(snapshots::private(1, 1))),
            rotation: [0., -0.25],
        }
    }

    pub fn private(&mut self) -> &mut PrivateSnapshot {
        self.state.private.as_deref_mut().unwrap()
    }

    pub fn publish(&mut self) -> Adoption {
        let generation = self.private().generation;
        let mut snapshot = snapshots::standing(1, generation, [5.5, 4., 9.5]);
        snapshot.inventory = self.world.inventory.clone();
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
        snapshots::visit(&mut self.state, 21, holder)
    }
}

pub(super) fn car() -> VehicleSnapshot {
    VehicleSnapshot {
        fuel_millijoules: 87,
        ..snapshots::vehicle(
            VehicleTarget {
                id: 10,
                revision: 20,
            },
            [5.5, 4., 6.5],
            None,
        )
    }
}
