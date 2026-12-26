//! Borrow a single publication until the next host mutation. Rendering never consumes
//! transport events, private requests, or a partially received ground baseline.
use crate::{Controller, Flow, Frame, Scope};
use exa_client_session::presentation::{item_name_from_registry, EquipmentView};
use exa_client_state::frontier::{driving::Sample, PreparedScene};
use exa_protocol::{
    community::Resident, vehicle::VehicleSnapshot, Actor3d, CharacterLife, GroundItem3d,
    ItemRegistry, RemainsView, HOTBAR_SLOTS,
};

/// A tick or a revision may recur after any of these changes. Input focus is independent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Source {
    pub generation: u64,
    pub connection: Option<u64>,
    pub player: u32,
    pub life: Option<CharacterLife>,
}

pub struct View<'a> {
    pub scope: Scope,
    pub in_world: bool,
    pub actors: Option<Actors<'a>>,
    pub ground: Option<Ground<'a>>,
    pub facility: Option<Facility<'a>>,
}

pub struct Actors<'a> {
    pub source: Source,
    pub position: [f32; 3],
    pub render_position: [f32; 3],
    pub hand: Option<Hand<'a>>,
    rows: &'a [Actor3d],
    scene: Option<&'a PreparedScene>,
    prediction: Option<Sample>,
}

pub struct Hand<'a> {
    pub item: Option<&'a str>,
    pub grounded: bool,
    pub flying: bool,
    pub gestures: bool,
}

impl Actors<'_> {
    pub fn walkers(&self) -> impl Iterator<Item = &Actor3d> {
        self.rows.iter().filter(|a| {
            a.id != self.source.player && !self.scene.is_some_and(|s| s.driven_by(a.id).is_some())
        })
    }

    pub fn residents(&self) -> &[Resident] {
        self.scene.map_or(&[], |s| s.rows().residents())
    }

    pub fn vehicles(&self) -> impl Iterator<Item = (&VehicleSnapshot, Option<&Sample>)> {
        self.scene
            .into_iter()
            .flat_map(|s| s.rows().vehicles())
            .map(|row| {
                let local = self
                    .prediction
                    .as_ref()
                    .filter(|p| p.vehicle_id() == row.target.id);
                (row, local)
            })
    }
}

pub struct Ground<'a> {
    pub source: Source,
    /// Unstamped roaming rows need a content comparison even if their count is unchanged.
    pub changed: Option<u64>,
    pub items: &'a [GroundItem3d],
    pub remains: &'a [RemainsView],
    pub pickup_origin: Option<[f32; 3]>,
    registry: Option<&'a ItemRegistry>,
}

impl Ground<'_> {
    pub fn kind<'a>(&self, key: &'a str) -> &'a str {
        if self.registry.is_some_and(|r| r.get(key).is_some()) {
            key
        } else {
            "unknown"
        }
    }

    pub fn label<'a>(&'a self, key: &'a str) -> &'a str {
        item_name_from_registry(self.registry, key)
    }
}

pub struct Facility<'a> {
    pub source: Source,
    pub equipment: EquipmentView<'a>,
    pub records: u64,
    pub geometry: u64,
    pub terrain: u64,
}

impl Controller {
    pub fn render(&self) -> View<'_> {
        self.frame().render()
    }
}

impl<'a> Frame<'a> {
    pub fn render(&self) -> View<'a> {
        let m = self.world;
        let mut view = View {
            scope: self.scope,
            in_world: self.flow == Flow::World,
            actors: None,
            ground: None,
            facility: None,
        };
        if !view.in_world || !m.ready || m.player_id == 0 {
            return view;
        }
        let online = match (self.demo, self.connected, self.frontier_source, m.online()) {
            (true, false, None, None) => None,
            (false, true, Some(id), Some(s))
                if !s.failed()
                    && s.source().connection == id
                    && s.source().player_id == m.player_id =>
            {
                Some(s)
            }
            _ => return view,
        };
        let source = Source {
            generation: self.generation,
            connection: self.frontier_source,
            player: m.player_id,
            life: m.survival.as_ref().map(|s| s.life),
        };
        let hand = (!m.dead()
            && m.hp > 0
            && !self.seat_pending
            && self.render_position.iter().all(|x| x.is_finite()))
        .then(|| {
            let slot = usize::from(m.inventory.selected);
            Hand {
                item: m
                    .inventory
                    .slots
                    .get(slot)
                    .filter(|_| slot < HOTBAR_SLOTS)
                    .and_then(Option::as_ref)
                    .filter(|row| row.quantity > 0)
                    .map(|row| row.item_id.as_str()),
                grounded: m.body.grounded,
                flying: m.flying,
                gestures: online.is_some(),
            }
        });
        view.actors = Some(Actors {
            source,
            position: m.body.position,
            render_position: self.render_position,
            hand,
            rows: &m.actors,
            scene: online.and_then(|s| s.scene()),
            prediction: online.and_then(|s| s.prediction()).map(|p| p.sample()),
        });
        // Only ground and facilities require the first complete online ground publication.
        let changed = match online {
            Some(s) => match s.ground_changed_at() {
                Some(stamp) => Some(stamp),
                None => return view,
            },
            None => None,
        };
        view.ground = Some(Ground {
            source,
            changed,
            items: m.ground_items(),
            remains: m.survival.as_ref().map_or(&[], |s| s.remains.as_slice()),
            pickup_origin: (online.is_some() && !m.dead()).then_some(m.body.position),
            registry: m.item_registry.as_ref(),
        });
        view.facility = Some(Facility {
            source,
            equipment: EquipmentView::new(m),
            records: m.equipment_revision,
            geometry: m.equipment_geometry_revision,
            terrain: m.revision,
        });
        view
    }
}
