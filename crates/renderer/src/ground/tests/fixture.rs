use super::*;
use exa_client_runtime::{Flow, Frame, Scope};
use exa_client_session::session::Model;
use exa_protocol::{
    frontier::{
        ground::{GroundPage, GroundUpdate, PAGE_SIZE},
        PublicScene,
    },
    Actor3d, CharacterLife, DeathCause, GameMode, ServerMessage, WorldClock,
};
use exa_snapshot_fixtures as snapshots;

pub const BODY: [f32; 3] = [5.5, 4., 9.];
pub const FIRST: u64 = (1 << 33) + 1;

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
            .receive_aux(
                connection,
                ServerMessage::ItemCatalog(exa_item_catalog::registry().unwrap().clone()),
            )
            .unwrap();
        for chunk in snapshots::chunks([0, 0], None) {
            model.receive_aux(connection, chunk).unwrap();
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
        let mut world = snapshots::snapshot(generation, BODY);
        let survival = world.survival.as_mut().unwrap();
        survival.life = self.life;
        survival.remains = self.bags.clone();
        if alive {
            world.actors.push(snapshots::actor(player_id, BODY));
        } else {
            survival.death_cause = Some(DeathCause::Combat);
            world.hp = 0;
        }
        world.body.grounded = !self
            .scene
            .vehicles()
            .iter()
            .any(|r| r.driver.is_some_and(|d| d.player_id == player_id));
        world.items = items;
        world.actors.extend_from_slice(&self.peers);
        let mut frontier = snapshots::frontier(
            tick,
            alive.then(|| snapshots::private(player_id, generation)),
        );
        frontier.scene = self.scene.clone();
        let _ = self
            .model
            .receive_world(self.connection, world, frontier, update)
            .unwrap();
        assert!(self.model.ready);
    }
}
