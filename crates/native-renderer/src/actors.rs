//! Walkers and vehicles share a publication. Never reuse a stride or seat across sessions.
use exa_native_client::render::{Source, View};
use glam::Vec3;
use std::collections::HashMap;

pub(crate) mod debris;
pub(crate) mod fleet;
pub(crate) mod hand;
pub use fleet::FleetDraws;
mod motion;
use motion::Motion;

#[cfg(any(test, feature = "gpu"))]
mod model;
#[cfg(any(test, feature = "gpu"))]
mod wardrobe;
#[cfg(any(test, feature = "gpu"))]
use crate::miniatures::geometry::Mesh;
#[cfg(any(test, feature = "gpu"))]
pub(crate) use model::Rig;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Identity {
    Actor(u32),
    Resident(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Player,
    Zombie,
    Aid,
    Crew,
}

impl Kind {
    fn resident(self) -> bool {
        matches!(self, Self::Aid | Self::Crew)
    }
}

#[derive(Clone, Copy)]
struct Sample {
    kind: Kind,
    feet: Vec3,
    yaw: f32,
    hp: i32,
    greeting: bool,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub players: usize,
    pub zombies: usize,
    pub residents: usize,
    pub distant: usize,
}

impl Counts {
    pub fn total(self) -> usize {
        self.players + self.zombies + self.residents
    }

    fn add(&mut self, kind: Kind, distant: bool) {
        match kind {
            Kind::Player => self.players += 1,
            Kind::Zombie => self.zombies += 1,
            _ => self.residents += 1,
        }
        self.distant += usize::from(distant);
    }
}

pub struct Actors {
    source: Option<Source>,
    people: HashMap<Identity, Motion>,
    fleet: HashMap<u64, fleet::Cart>,
    hand: hand::Hand,
    debris: debris::Debris,
    mark: bool,
    v6: bool,
    articulated: bool,
}

impl Actors {
    pub fn new(v6: bool, v11: bool) -> Self {
        Self {
            source: None,
            people: HashMap::new(),
            fleet: HashMap::new(),
            hand: hand::Hand::default(),
            debris: debris::Debris::default(),
            mark: false,
            v6,
            articulated: v6 && v11,
        }
    }

    pub fn clear(&mut self) {
        self.source = None;
        self.debris.reset();
        self.hand = hand::Hand::default();
        self.people.clear();
        self.fleet.clear();
    }

    pub fn published(&self) -> bool {
        self.source.is_some()
    }

    pub fn counts(&self) -> Counts {
        let mut result = Counts::default();
        for motion in self.people.values() {
            result.add(motion.sample.kind, motion.far);
        }
        result
    }

    /// Call after polling even if minimized. The camera selects detail but cannot move the feet.
    pub fn update(&mut self, frame: &View<'_>, eye: [f32; 3], dt: f32) {
        self.update_view(frame, eye, dt, false, None);
    }

    pub fn update_view(
        &mut self,
        frame: &View<'_>,
        eye: [f32; 3],
        dt: f32,
        captured: bool,
        gesture: Option<exa_native_client::controller::Gesture>,
    ) {
        let eye = Vec3::from(eye);
        let Some(actors) = frame
            .actors
            .as_ref()
            .filter(|_| eye.is_finite() && dt.is_finite() && dt >= 0.)
        else {
            self.clear();
            return;
        };
        self.begin(actors.source);
        if let Some(hand) = actors.hand.as_ref().filter(|_| self.v6 && captured) {
            self.hand
                .step(hand, actors.render_position, dt, self.articulated, gesture);
            self.debris.step(actors.render_position.into(), dt);
        } else {
            self.debris.reset();
            self.hand = hand::Hand::default();
        }
        self.vehicles(actors);
        for a in actors.walkers() {
            let kind = match a.kind {
                0 => Kind::Player,
                1 => Kind::Zombie,
                _ => continue,
            };
            self.track(
                Identity::Actor(a.id),
                Sample {
                    kind,
                    feet: a.position.into(),
                    yaw: a.yaw,
                    hp: a.hp,
                    greeting: false,
                },
                eye,
                dt,
            );
        }
        for r in actors.residents() {
            let kind = match r.faction {
                1 => Kind::Aid,
                2 => Kind::Crew,
                _ => continue,
            };
            self.track(
                Identity::Resident(r.id),
                Sample {
                    kind,
                    feet: r.position.into(),
                    yaw: r.yaw,
                    hp: 1,
                    greeting: r.greeting,
                },
                eye,
                dt,
            );
        }
        self.finish();
    }

    fn begin(&mut self, source: Source) {
        if self.source != Some(source) {
            self.people.clear();
            self.fleet.clear();
            self.hand = hand::Hand::default();
            self.debris.reset();
            self.source = Some(source);
        }
        self.mark = !self.mark;
    }

    fn track(&mut self, key: Identity, sample: Sample, eye: Vec3, dt: f32) {
        let (Identity::Resident(id) | Identity::Actor(id)) = key;
        if id == 0 || !sample.feet.is_finite() || !sample.yaw.is_finite() {
            return;
        }
        let row = self
            .people
            .entry(key)
            .or_insert_with(|| Motion::new(id, sample, self.mark));
        row.mark = self.mark;
        row.advance(id, sample, eye, dt, self.v6, self.articulated);
    }

    fn finish(&mut self) {
        self.fleet.retain(|_, c| c.mark == self.mark);
        self.people.retain(|_, a| a.mark == self.mark);
    }
}
