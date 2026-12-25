//! Checked, typed frames. No transport, clock-order filtering or Client3d.
use super::*;
use exa_protocol::{
    community::{Notice, PanelKey, Resident, Scores, Supplies, Tracking, Trade},
    frontier::{
        frame::FrontierSnapshot,
        notices::Notices,
        private::{TrackingPage, TRACKING_PAGE_SIZE},
        PublicScene,
    },
    vehicle::{Driver, VehicleCargo, VehicleResult, VehicleSnapshot, VehicleTarget},
    Actor3d, Body, CharacterLife, CraftView,
    GameMode::Survival,
    ItemRegistry, PlayerInventory, Progression, SurvivalSnapshot, WorldClock, CHUNK_EDGE,
};
use exa_simulation::vehicle::VehiclePose;

mod actions;
mod streams;

const PLAYER: u32 = 17;
const LIFE: u32 = 9;
const NPC: u32 = 0x8280_0800;
const REMOTE: u32 = NPC + 100;
const BAG: u64 = (1 << 53) + 3;
const KEY: PanelKey = PanelKey {
    id: NPC,
    token: (1 << 53) + 1,
    revision: 2,
};
const VIEW: Action = Action::View { id: NPC };
const TRADE: Action = Action::Trade {
    panel: KEY,
    offer: Trade::Trusted,
    expected_inventory_revision: BAG,
};
const ACCEPT: Action = Action::Accept {
    panel: KEY,
    serial: 1,
};
const DELIVER: Action = Action::Deliver {
    panel: KEY,
    serial: 1,
    expected_inventory_revision: BAG,
};
const CLOSE: Action = Action::Close { panel: KEY };

fn click(action: Action) -> Interaction {
    Interaction {
        player_id: PLAYER,
        generation: LIFE,
        action,
        yaw: -0.7,
        pitch: 0.25,
    }
}

fn receipt(request_id: u64, success: bool) -> Receipt {
    Receipt {
        player_id: PLAYER,
        generation: LIFE,
        request_id,
        id: NPC,
        success,
        // Deliberately identical, even for success and failure.
        message: "result".into(),
    }
}

fn panel(holder: Holder) -> Panel {
    Panel {
        key: KEY,
        faction: 1,
        scores: Scores {
            generation: LIFE,
            valley_aid: 0,
            road_crew: 0,
        },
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

fn resident(id: u32) -> Resident {
    let pos = |n: u32| ((n & 0xfff) as i32 - 2048) as f32 * CHUNK_EDGE as f32 + 2.;
    Resident {
        id,
        faction: 1,
        position: [pos(id >> 12), 26., pos(id)],
        yaw: 0.,
        greeting: false,
    }
}

fn claim(id: u32) -> Tracking {
    let (ledger, actor) = panel(Holder::Mine { accepted_at: 0 })
        .preview_at(0)
        .unwrap();
    Tracking::from_ledger(id, resident(id).position, ledger, actor.owner).unwrap()
}

fn full(first: u32) -> TrackingPage {
    let rows: Vec<_> = (first..first + TRACKING_PAGE_SIZE as u32)
        .map(claim)
        .collect();
    TrackingPage {
        total: rows.len() as u32 + 1,
        next_after: Some(rows.last().unwrap().id),
        rows,
        ..Default::default()
    }
}

struct Frame {
    world: Snapshot3d,
    view: PrivateSnapshot,
    public: Option<Panel>,
    car: Option<VehicleSnapshot>,
}

impl Frame {
    fn new() -> Self {
        let p = panel(Holder::Posted);
        let position = [3., 26., 3.];
        let world = Snapshot3d {
            survival: Some(Box::new(SurvivalSnapshot {
                life: CharacterLife {
                    generation: LIFE,
                    died_at: None,
                },
                craft: Some(CraftView {
                    progression: Progression::new(LIFE).unwrap(),
                    request_id: 0,
                    active: None,
                    result: None,
                }),
                utility: None,
                death_cause: None,
                needs: Default::default(),
                remains: vec![],
            })),
            seq: 72,
            hp: 100,
            flying: false,
            body: Body {
                position,
                grounded: true,
                ..Default::default()
            },
            actors: vec![Actor3d {
                id: PLAYER,
                kind: 0,
                position,
                yaw: 0.,
                hp: 100,
                max_hp: 100,
            }],
            inventory: PlayerInventory {
                revision: BAG,
                ..Default::default()
            },
            items: vec![],
            log: vec![],
            container: None,
            container_error: String::new(),
        };
        let view = PrivateSnapshot {
            player_id: PLAYER,
            generation: LIFE,
            elapsed_ticks: 0,
            scores: p.scores,
            selection: None,
            tracking: TrackingPage::default(),
            receipt: None,
            vehicle_result: None,
        };
        Self {
            world,
            view,
            public: Some(p),
            car: None,
        }
    }

    fn select(&mut self, p: Panel) {
        self.public = Some(p);
        self.view.selection = Some(Selection::Resident(p));
        self.view.scores = p.scores;
        if matches!(
            p.phase,
            Phase::Active {
                holder: Holder::Mine { .. },
                ..
            }
        ) {
            self.view.tracking.rows = vec![claim(NPC)];
            self.view.tracking.total = 1;
        }
    }

    fn vehicle(&mut self, driving: bool) {
        let car = VehicleSnapshot {
            target: VehicleTarget { id: 1, revision: 2 },
            anchor: [10., 26., 5.],
            yaw: 0.,
            speed_mm_s: 0,
            durability: [Some(100); 5],
            fuel_millijoules: 0,
            driver: driving.then_some(Driver {
                player_id: PLAYER,
                yaw: 0.,
                pitch: 0.,
            }),
        };
        if driving {
            let feet = VehiclePose::new(car.anchor, car.yaw).unwrap().driver_feet();
            self.world.body.position = feet;
            self.world.actors[0].position = feet;
            self.view.selection = None;
        } else {
            self.view.selection = Some(Selection::Vehicle(Box::new(VehicleCargo {
                target: car.target,
                slots: Some(std::array::from_fn(|_| None)),
            })));
        }
        self.car = Some(car);
    }

    fn checked(&self) -> PreparedScene {
        let mut people = Vec::new();
        let mut notices = Vec::new();
        let mut clock = WorldClock::default();
        for _ in 0..self.view.elapsed_ticks {
            clock.advance_tick();
        }
        if let Some(p) = self.public {
            let (ledger, _) = p.preview_at(self.view.elapsed_ticks).unwrap();
            people.push(resident(p.key.id));
            notices.push(Notice::from_ledger(p.key.id, ledger).unwrap());
        }
        let frame = FrontierSnapshot {
            tick: 190 + clock.elapsed_ticks(),
            clock,
            scene: PublicScene::new(self.car.into_iter().collect(), people).unwrap(),
            notices: Notices::new(notices).unwrap(),
            private: Some(Box::new(self.view.clone())),
        };
        let id = self.world.actors[0].id;
        frame
            .validate_for(Survival, id, &self.world, &catalog())
            .unwrap();
        PreparedScene::new(
            Survival,
            id,
            self.world.body.position,
            &self.world.actors,
            frame.scene,
        )
        .unwrap()
    }

    fn start(&self) -> Dialogue {
        Dialogue::new(&self.world, &self.checked(), &self.view).unwrap()
    }

    fn stage<'a>(&self, state: &'a mut Dialogue) -> Result<Candidate<'a>, FrameError> {
        state.prepare(&self.world, &self.checked(), &self.view)
    }

    fn apply(&self, state: &mut Dialogue) -> Effects {
        self.stage(state).unwrap().adopt()
    }
}

fn never<T>(_: T) -> Result<(), String> {
    panic!("unexpected queue call")
}

fn submit(state: &mut Dialogue, action: Action) -> Request {
    let mut sent = None;
    let result = state
        .submit(click(action), |r| {
            r.validate().unwrap();
            assert_eq!((r.action, r.yaw, r.pitch), (action, -0.7, 0.25));
            sent = Some(r);
            Ok(())
        })
        .unwrap();
    assert_eq!(sent, Some(result));
    assert_eq!(state.pending_resident(), sent);
    result
}

fn turn(state: &mut Dialogue, button: PageTurn) -> PageRequest {
    let mut sent = None;
    let result = state
        .submit_page(button, |r| {
            r.validate_for(PLAYER, LIFE).unwrap();
            sent = Some(r);
            Ok(())
        })
        .unwrap();
    assert_eq!(sent, Some(result));
    assert_eq!(state.pending_page(), sent);
    result
}

// Minimal valid login catalog following protocol's frame fixture. The
// client-core crate has no direct model dependency for VehiclePart.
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
