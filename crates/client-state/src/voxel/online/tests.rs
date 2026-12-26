use super::*;
use exa_protocol::{
    community::{Action, Holder, Panel, Receipt, Tracking},
    frontier::{
        ground::INLINE_LIMIT,
        private::{Selection, TrackingPage, TRACKING_PAGE_SIZE},
        PublicScene,
    },
    vehicle::{VehicleAction, VehicleCargo, VehicleResult, VehicleSnapshot, VehicleTarget},
    BodyPart, ClientMessage, DeathCause, GameMode,
    GameMode::{Sandbox, Survival},
    PlayerInput, AIR, FIELD_SUPPLIES, GRAVEL, MAX_PENDING_INPUTS, WORLD_HEIGHT,
};
use exa_simulation::vehicle::{drive::BOOST_MM_S, VehiclePose};
use exa_snapshot_fixtures::{self as fixture, actor, NPC};
use std::sync::mpsc::sync_channel;

mod frames;
mod motion;
mod streams;

const SOURCE: u64 = 12;
const ME: u32 = 1;
const LIFE: u32 = 7;
const CAR: u64 = 11;
const VIEW: [f32; 2] = [0.7, -0.25];

fn never<T>(_: T) -> Result<(), String> {
    panic!("unexpected send")
}

fn forward() -> PlayerInput {
    PlayerInput {
        forward: 1.,
        ..Default::default()
    }
}

fn chunk(origin: [i32; 3]) -> ServerMessage {
    let mut blocks = vec![AIR; 4096];
    if origin[1] == 0 {
        blocks[3 * 256..4 * 256].fill(GRAVEL);
    }
    ServerMessage::Chunk3d { origin, blocks }
}

fn login(client: &mut Client3d, source: u64, mode: GameMode) {
    client.begin_online(source, ME, VIEW).unwrap();
    client
        .receive_aux(
            source,
            ServerMessage::ClockSync {
                mode,
                clock: WorldClock::default(),
            },
        )
        .unwrap();
    client
        .receive_aux(
            source,
            ServerMessage::ItemCatalog(exa_item_catalog::registry().unwrap().clone()),
        )
        .unwrap();
}

fn load(client: &mut Client3d, source: u64) {
    for message in fixture::chunks([0, 0], Some(3)) {
        client.receive_aux(source, message).unwrap();
    }
}

fn client(mode: GameMode) -> Client3d {
    let mut client = Client3d::default();
    login(&mut client, SOURCE, mode);
    load(&mut client, SOURCE);
    client
}

fn car(revision: u64, driver: Option<u32>) -> VehicleSnapshot {
    VehicleSnapshot {
        fuel_millijoules: 2_000_000,
        ..fixture::vehicle(VehicleTarget { id: CAR, revision }, [8., 4., 9.], driver)
    }
}

fn vehicle(action: VehicleAction) -> VehicleClick {
    VehicleClick {
        player_id: ME,
        generation: LIFE,
        action,
        rotation: VIEW,
    }
}

fn board() -> VehicleClick {
    vehicle(VehicleAction::Board {
        target: car(7, None).target,
    })
}

fn leave() -> VehicleClick {
    vehicle(VehicleAction::Leave { id: CAR })
}

fn receipt(request_id: u64, revision: Option<u64>) -> VehicleResult {
    VehicleResult {
        request_id,
        success: revision.is_some(),
        id: Some(CAR),
        revision,
        message: "vehicle".into(),
    }
}

fn ground_rows(total: usize) -> Vec<GroundItem3d> {
    (0..total)
        .map(|i| GroundItem3d {
            id: i as u32 + 1,
            position: [2., 4., 6.],
            item_id: FIELD_SUPPLIES.into(),
            instance: None,
        })
        .collect()
}

#[derive(Clone)]
struct Packet {
    world: Snapshot3d,
    frontier: FrontierSnapshot,
    update: GroundUpdate,
}

impl Packet {
    fn new(tick: u64, seq: u32) -> Self {
        Self {
            world: Snapshot3d {
                seq,
                ..fixture::standing(ME, LIFE, [5.5, 4., 9.])
            },
            frontier: fixture::frontier(tick, Some(fixture::private(ME, LIFE))),
            update: GroundUpdate::Inline,
        }
    }

    fn sandbox(mut self) -> Self {
        self.frontier.private = None;
        self.world.survival = None;
        self
    }

    fn view(&mut self) -> &mut PrivateSnapshot {
        self.frontier.private.as_deref_mut().unwrap()
    }

    fn cars(mut self, cars: Vec<VehicleSnapshot>) -> Self {
        for row in &cars {
            if let Some(driver) = row.driver {
                let pose = VehiclePose::new(row.anchor, row.yaw).unwrap();
                let position = pose.driver_feet();
                if driver.player_id == ME {
                    self.world.body = Body {
                        position,
                        grounded: false,
                        velocity: pose.forward().map(|n| n * row.speed_mm_s as f32 / 1000.),
                    };
                    self.world.actors[0] = actor(ME, position);
                } else {
                    self.world.actors.push(actor(driver.player_id, position));
                }
            }
        }
        self.frontier.scene = PublicScene::new(cars, vec![]).unwrap();
        self
    }

    fn selected(mut self) -> Self {
        let row = car(7, None);
        self.view().selection = Some(Selection::Vehicle(Box::new(VehicleCargo {
            target: row.target,
            slots: Some(std::array::from_fn(|_| None)),
        })));
        self.cars(vec![row])
    }

    fn deliver(self, client: &mut Client3d) -> Result<Effects, Error> {
        client.receive_world(SOURCE, self.world, self.frontier, self.update)
    }
    fn adopt(self, client: &mut Client3d) -> Effects {
        self.deliver(client).unwrap()
    }
}
