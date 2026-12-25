use super::*;
use exa_protocol::{
    community::{
        Action, Holder, Notice, Panel, PanelKey, Phase, Receipt, Resident, Scores, Supplies,
        Tracking,
    },
    frontier::{
        ground::INLINE_LIMIT,
        private::{Selection, TrackingPage, TRACKING_PAGE_SIZE},
        PublicScene,
    },
    vehicle::{Driver, VehicleAction, VehicleCargo, VehicleResult, VehicleSnapshot, VehicleTarget},
    Actor3d, BodyPart, CharacterLife, ClientMessage, DeathCause, GameMode,
    GameMode::{Sandbox, Survival},
    ItemRegistry, PlayerInput, SurvivalSnapshot, AIR, FIELD_SUPPLIES, GRAVEL, MAX_PENDING_INPUTS,
    WORLD_HEIGHT,
};
use exa_simulation::vehicle::{drive::BOOST_MM_S, VehiclePose};
use std::sync::mpsc::sync_channel;

mod frames;
mod motion;
mod streams;

const SOURCE: u64 = 12;
const ME: u32 = 1;
const LIFE: u32 = 7;
const CAR: u64 = 11;
const VIEW: [f32; 2] = [0.7, -0.25];
const NPC: u32 = 0x8280_0800;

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
        .receive_aux(source, ServerMessage::ItemCatalog(catalog()))
        .unwrap();
}

fn load(client: &mut Client3d, source: u64) {
    for x in [-16, 0, 16] {
        for z in [-16, 0, 16] {
            for y in (0..WORLD_HEIGHT).step_by(16) {
                client.receive_aux(source, chunk([x, y, z])).unwrap();
            }
        }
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
        target: VehicleTarget { id: CAR, revision },
        anchor: [8., 4., 9.],
        yaw: 0.,
        speed_mm_s: 0,
        durability: [Some(100); 5],
        fuel_millijoules: 2_000_000,
        driver: driver.map(|player_id| Driver {
            player_id,
            yaw: 0.,
            pitch: 0.,
        }),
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

fn actor(id: u32, position: [f32; 3]) -> Actor3d {
    Actor3d {
        id,
        position,
        kind: 0,
        yaw: 0.,
        hp: 100,
        max_hp: 100,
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
        let position = [5.5, 4., 9.];
        let world = Snapshot3d {
            seq,
            survival: Some(Box::new(SurvivalSnapshot {
                life: CharacterLife {
                    generation: LIFE,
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
            actors: vec![actor(ME, position)],
            items: vec![],
            hp: 100,
            inventory: Default::default(),
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        let private = PrivateSnapshot {
            player_id: ME,
            generation: LIFE,
            elapsed_ticks: 0,
            scores: Scores {
                generation: LIFE,
                valley_aid: 0,
                road_crew: 0,
            },
            tracking: TrackingPage::default(),
            selection: None,
            receipt: None,
            vehicle_result: None,
        };
        Self {
            world,
            frontier: FrontierSnapshot {
                tick,
                clock: WorldClock::default(),
                scene: PublicScene::default(),
                notices: Notices::new(vec![]).unwrap(),
                private: Some(Box::new(private)),
            },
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

// Build a real catalog through protocol exports only. VehiclePart is in model,
// which client-core deliberately does not depend on directly.
fn catalog() -> ItemRegistry {
    use exa_protocol::{
        inventory_block, EquipmentKind, ItemDefinition, ItemKind, UseEffect, AIR, BANDAGE, BERRIES,
        BLOCK_IDS, CROWBAR, DRINK, FIELD_SUPPLIES, ITEM_STACK_LIMIT, RATION, WATER,
    };
    let item = |id: &str, kind| ItemDefinition {
        id: id.into(),
        name: id.into(),
        kind,
        legacy_name: None,
        stack_limit: ITEM_STACK_LIMIT,
        mass_g: None,
        volume_ml: None,
        durability_max: None,
        effect: None,
    };
    let mut items = vec![
        item(FIELD_SUPPLIES, ItemKind::Supply),
        item(BANDAGE, ItemKind::Supply),
        ItemDefinition {
            stack_limit: 1,
            durability_max: Some(60),
            ..item(CROWBAR, ItemKind::Tool)
        },
    ];
    for (index, key) in BLOCK_IDS.into_iter().enumerate() {
        let block = index as u8;
        if !matches!(block, AIR | WATER) && inventory_block(block) == block {
            items.push(item(
                &key.replace("game:", "exa:"),
                ItemKind::Block(key.into()),
            ));
        }
    }
    for kind in EquipmentKind::ALL {
        items.push(item(kind.item_id(), ItemKind::Equipment(kind)));
    }
    for part in ["frame", "axle", "seat", "engine", "cargo_box"] {
        items.push(item(&format!("exa:vehicle/{part}"), ItemKind::Supply));
    }
    for id in [RATION, BERRIES, DRINK] {
        items.push(ItemDefinition {
            effect: Some(if id == DRINK {
                UseEffect::Water(1)
            } else {
                UseEffect::Food(1)
            }),
            ..item(id, ItemKind::Supply)
        });
    }
    ItemRegistry::try_from(items).unwrap()
}
