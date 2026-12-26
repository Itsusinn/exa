//! Checked, typed frames. No transport, clock-order filtering or Client3d.
use super::*;
use exa_protocol::{
    community::{Notice, PanelKey, Resident, Tracking, Trade},
    frontier::{
        frame::FrontierSnapshot,
        notices::Notices,
        private::{TrackingPage, TRACKING_PAGE_SIZE},
        PublicScene,
    },
    vehicle::{VehicleCargo, VehicleResult, VehicleSnapshot, VehicleTarget},
    CraftView,
    GameMode::Survival,
    Progression, WorldClock, CHUNK_EDGE,
};
use exa_simulation::vehicle::VehiclePose;
use exa_snapshot_fixtures::{self as fixture, NPC};

mod actions;
mod streams;

const PLAYER: u32 = 17;
const LIFE: u32 = 9;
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
    fixture::panel(KEY.token, fixture::scores(LIFE), holder)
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
        let mut world = fixture::standing(PLAYER, LIFE, [3., 26., 3.]);
        world.seq = 72;
        world.inventory.revision = BAG;
        world.survival.as_mut().unwrap().craft = Some(CraftView {
            progression: Progression::new(LIFE).unwrap(),
            request_id: 0,
            active: None,
            result: None,
        });
        Self {
            world,
            view: fixture::private(PLAYER, LIFE),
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
        let car = fixture::vehicle(
            VehicleTarget { id: 1, revision: 2 },
            [10., 26., 5.],
            driving.then_some(PLAYER),
        );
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
            .validate_for(
                Survival,
                id,
                &self.world,
                exa_item_catalog::registry().unwrap(),
            )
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
