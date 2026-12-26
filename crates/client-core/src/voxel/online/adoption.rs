//! Keep all fallible work before input acknowledgement. Candidates borrow
//! their exact destinations and can be discarded without publishing a frame.
use super::{
    dialogue, driving, ground, inputs, transfer, Client3d, Effects, Error, FrontierSnapshot,
    GameMode, GroundUpdate, Online, PreparedScene, PrivateSnapshot, Published, Snapshot3d, Streams,
};
use exa_protocol::{ItemRegistry, HOTBAR_SLOTS, INVENTORY_SLOTS};

impl Client3d {
    pub(super) fn adopt_frame(
        &mut self,
        mut world: Snapshot3d,
        frontier: FrontierSnapshot,
        update: GroundUpdate,
    ) -> Result<Effects, Error> {
        let state = self.online().ok_or(Error::NoWelcome)?;
        let items = self.item_registry.as_ref().ok_or(Error::Login)?;
        let mode = self.validate_snapshot(state, &mut world, &frontier)?;
        let tick = frontier.tick;
        let calendar = (mode, frontier.clock);
        let life_changed =
            self.survival.as_ref().map(|s| s.life) != world.survival.as_ref().map(|s| s.life);
        let state = self.online.as_deref_mut().ok_or(Error::NoWelcome)?;
        let frame =
            state.prepare_frame(mode, items, &mut world, frontier, &update, life_changed)?;
        let vehicle = frame.streams.vehicle_effect();
        let reset = life_changed || vehicle.switched();

        // A stale acknowledgement changes nothing. On success, install the
        // new scene and life before replaying the surviving input suffix.
        if !inputs::acknowledge(&mut self.pending, &mut self.last_ack, world.seq, reset) {
            return Err(Error::Order);
        }
        let dialogue = frame.adopt();
        let ground_changed = state.ground.changed_at() == Some(tick);
        state.login_clock = Some(calendar);
        self.calendar = Some(calendar);
        if life_changed && self.ready {
            self.spawn_rotation = [0.0, -0.1];
        }
        self.publish_snapshot(world);
        Ok(Effects {
            vehicle,
            dialogue,
            life_changed,
            reset_interpolation: reset,
            ground_changed,
        })
    }

    fn validate_snapshot(
        &self,
        state: &Online,
        world: &mut Snapshot3d,
        frontier: &FrontierSnapshot,
    ) -> Result<GameMode, Error> {
        let (mode, floor) = state.login_clock.ok_or(Error::Login)?;
        if self.player_id != state.source.player_id
            || !state.catalog_received
            || self.calendar.is_none_or(|(current, _)| current != mode)
        {
            return Err(Error::Login);
        }
        let tick = frontier.tick;
        if tick == 0
            || state
                .tick()
                .is_some_and(|old| old.checked_add(1) != Some(tick))
            || world.seq < self.last_ack
        {
            return Err(Error::Order);
        }
        if frontier.clock.elapsed_ticks() > tick || frontier.clock < floor {
            return Err(Error::Clock);
        }
        // Match player_data's position and motion envelope before replay.
        // Negative Y during a fall is valid. Unbounded Y cannot safely be
        // converted to integer collider endpoints by the shared controller.
        if !world
            .body
            .position
            .into_iter()
            .all(|v| v.abs() <= 1_000_000.)
            || !world.body.velocity.into_iter().all(|v| v.abs() <= 100.)
        {
            return Err(Error::Body);
        }
        if world.inventory.slots.len() != INVENTORY_SLOTS
            || usize::from(world.inventory.selected) >= HOTBAR_SLOTS
        {
            return Err(Error::Inventory);
        }
        if !self.validate_survival(world) {
            return Err(Error::Survival);
        }
        Ok(mode)
    }
}

struct PreparedFrame<'a> {
    published: &'a mut Option<Published>,
    next: Published,
    streams: StreamChange<'a>,
    ground: ground::Candidate<'a>,
}

impl Online {
    fn prepare_frame(
        &mut self,
        mode: GameMode,
        items: &ItemRegistry,
        world: &mut Snapshot3d,
        frontier: FrontierSnapshot,
        update: &GroundUpdate,
        life_changed: bool,
    ) -> Result<PreparedFrame<'_>, Error> {
        let id = self.source.player_id;
        frontier
            .validate_for(mode, id, world, items)
            .map_err(Error::Frontier)?;
        let scene =
            PreparedScene::new(mode, id, world.body.position, &world.actors, frontier.scene)
                .map_err(Error::Scene)?;
        let prediction = if scene.driven_by(id).is_some() {
            if world.flying {
                return Err(Error::Body);
            }
            Some(driving::Prediction::new(&scene, id, world.body).map_err(Error::Seat)?)
        } else {
            None
        };
        let streams = StreamChange::prepare(
            &mut self.streams,
            frontier.private,
            id,
            world,
            &scene,
            life_changed,
        )?;
        let ground = self
            .ground
            .prepare(
                self.source,
                frontier.tick,
                update,
                std::mem::take(&mut world.items),
                items,
            )
            .map_err(Error::Ground)?;
        Ok(PreparedFrame {
            published: &mut self.published,
            next: Published {
                scene,
                notices: frontier.notices,
                prediction,
                pause: None,
            },
            streams,
            ground,
        })
    }
}

impl PreparedFrame<'_> {
    fn adopt(self) -> dialogue::Effects {
        let events = self.streams.adopt();
        self.ground.adopt();
        *self.published = Some(self.next);
        events
    }
}

/// The private view and both request streams always belong to the same life.
enum StreamChange<'a> {
    Clear(&'a mut Option<Streams>),
    Start {
        slot: &'a mut Option<Streams>,
        next: Streams,
    },
    Continue {
        current: &'a mut Box<PrivateSnapshot>,
        next: Box<PrivateSnapshot>,
        vehicle: transfer::Candidate<'a>,
        dialogue: dialogue::Candidate<'a>,
    },
}

impl<'a> StreamChange<'a> {
    fn prepare(
        slot: &'a mut Option<Streams>,
        private: Option<Box<PrivateSnapshot>>,
        id: u32,
        world: &Snapshot3d,
        scene: &PreparedScene,
        life_changed: bool,
    ) -> Result<Self, Error> {
        let Some(private) = private else {
            return Ok(Self::Clear(slot));
        };
        let generation = world
            .survival
            .as_ref()
            .ok_or(Error::Survival)?
            .life
            .generation;
        if life_changed {
            return Ok(Self::Start {
                slot,
                next: Streams {
                    transfer: transfer::Transfer::new(id, generation, &private, scene)
                        .map_err(Error::Vehicle)?,
                    dialogue: dialogue::Dialogue::new(world, scene, &private)
                        .map_err(Error::Dialogue)?,
                    private,
                },
            });
        }
        let streams = slot.as_mut().ok_or(Error::Survival)?;
        Ok(Self::Continue {
            current: &mut streams.private,
            vehicle: streams
                .transfer
                .prepare(&private, scene)
                .map_err(Error::Vehicle)?,
            dialogue: streams
                .dialogue
                .prepare(world, scene, &private)
                .map_err(Error::Dialogue)?,
            next: private,
        })
    }

    fn vehicle_effect(&self) -> transfer::Effect {
        match self {
            Self::Continue { vehicle, .. } => vehicle.effect(),
            Self::Start { .. } | Self::Clear(_) => transfer::Effect::Unchanged,
        }
    }

    fn adopt(self) -> dialogue::Effects {
        match self {
            Self::Clear(slot) => *slot = None,
            Self::Start { slot, next } => *slot = Some(next),
            Self::Continue {
                current,
                next,
                vehicle,
                dialogue,
            } => {
                vehicle.adopt();
                *current = next;
                return dialogue.adopt();
            }
        }
        dialogue::Effects::default()
    }
}
