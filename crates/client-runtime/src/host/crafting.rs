//! The crafting page retains the drawn Action. The HUD reads craft_state without building or preflighting recipes.
use super::{CommandError, Host, Scope};
pub use exa_client_session::session::CraftFailure;
use exa_client_session::session::{CraftContext, Session};
use exa_protocol::{
    CraftStatus, CraftView, InventoryEntry, Profession, Progression, Skill, EXPERIENCE_THRESHOLDS,
};
use std::sync::OnceLock;

mod catalog;
#[cfg(test)]
mod tests;
pub use catalog::{Item, Material, Recipe, Target, Tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Profession(Profession),
    Prepare(usize),
    Clear(Scope),
    Start(Scope),
    Cancel(u64),
}

/// Create only from the current projection. Replacing the outer Scope cannot revive a stale button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    version: Scope,
    operation: Operation,
}

#[derive(Debug)]
pub struct Training {
    pub profession: Profession,
    pub profession_name: &'static str,
    pub skill: Skill,
    pub skill_name: &'static str,
    pub level: u8,
    pub xp: u8,
    pub next_xp: Option<u8>,
    pub bonus_xp: u8,
    /// Warn that the choice lasts this life. Submit only after confirmation.
    pub select: Option<Action>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Profession,
    Started,
    Completed,
    Interrupted,
    Rejected,
}

#[derive(Debug)]
pub struct Selection<'a> {
    pub recipe_id: &'a str,
    pub target_slot: Option<u8>,
    pub start: Action,
    pub clear: Action,
}

pub struct View<'a> {
    pub scope: Scope,
    pub unavailable: Option<&'a CraftFailure>,
    /// Local profession, experience, authoritative progress, highest processed ID and latest event.
    pub owner: Option<&'a CraftView>,
    pub skills: &'a [Training],
    pub selection: Option<Selection<'a>>,
    /// Submitted profession, start or cancel request awaiting an authoritative receipt.
    pub pending_id: Option<u64>,
    pub cancel: Option<Action>,
    /// Matches owner.result. Completing an older action may report an ID below the highest processed ID.
    pub event: Option<Event>,
}

fn event(view: &CraftView, profession: Option<u64>) -> Option<Event> {
    let result = view.result.as_ref()?;
    Some(match result.status {
        CraftStatus::Rejected => Event::Rejected,
        CraftStatus::Interrupted => Event::Interrupted,
        CraftStatus::Success if view.active.is_some() => Event::Started,
        CraftStatus::Success if Some(result.request_id) == profession => Event::Profession,
        CraftStatus::Success => Event::Completed,
    })
}

fn skills(p: &Progression, select: Option<Scope>) -> [Training; 3] {
    [
        (Profession::Carpenter, "木匠", Skill::Carpentry, "木工"),
        (Profession::Medic, "医护员", Skill::FirstAid, "急救"),
        (Profession::Mechanic, "机械师", Skill::Mechanics, "机械"),
    ]
    .map(|(profession, profession_name, skill, skill_name)| {
        let level = p.level(skill);
        let xp = p.experience(skill);
        let mut preview = p.clone();
        preview.select_profession(profession);
        Training {
            profession,
            profession_name,
            skill,
            skill_name,
            level,
            xp,
            next_xp: EXPERIENCE_THRESHOLDS.get(usize::from(level) + 1).copied(),
            bonus_xp: preview.experience(skill) - xp,
            select: select.map(|version| Action {
                version,
                operation: Operation::Profession(profession),
            }),
        }
    })
}

// Ignore countdown and input ACK changes. Check all slots including materials, targets and tool instances.
#[derive(PartialEq, Eq)]
struct Inputs {
    login: u64,
    player: u32,
    life: Option<exa_protocol::CharacterLife>,
    revision: u64,
    progression: Option<Progression>,
    watermark: u64,
    pending: Option<u64>,
    active: Option<u64>,
    grounded: bool,
    recovering: bool,
}

impl Inputs {
    fn read(s: &Session) -> Self {
        let m = &s.model;
        let owner = m.survival.as_deref();
        let view = s.craft_view();
        Self {
            login: s.generation,
            player: m.player_id,
            life: owner.map(|o| o.life),
            revision: m.inventory.revision,
            progression: view.map(|v| v.progression.clone()),
            watermark: view.map_or(0, |v| v.request_id),
            pending: s.craft_pending(),
            active: view.and_then(|v| v.active.as_ref()).map(|a| a.action_id),
            grounded: m.body.grounded,
            recovering: owner.is_some_and(|o| o.needs.rest.is_some() || o.needs.dressing.is_some()),
        }
    }
}

struct Controls {
    version: Scope,
    context: Result<CraftContext, CraftFailure>,
    inputs: Inputs,
    slots: Vec<Option<InventoryEntry>>,
    skills: Option<[Training; 3]>,
    catalog: OnceLock<Result<catalog::Catalog, String>>,
}

impl Controls {
    fn context(s: &Session) -> Result<CraftContext, CraftFailure> {
        if s.demo() {
            Err(CraftFailure::Unavailable("离线演示不可制作。"))
        } else {
            s.craft_context()
        }
    }

    fn new(s: &Session) -> Self {
        let version = Scope::default();
        let inputs = Inputs::read(s);
        let context = Self::context(s);
        let skills = inputs.progression.as_ref().map(|p| {
            let can_choose = context.is_ok()
                && inputs.active.is_none()
                && inputs.pending.is_none()
                && p.profession().is_none();
            skills(p, can_choose.then_some(version))
        });
        Self {
            version,
            context,
            inputs,
            slots: s.model.inventory.slots.clone(),
            skills,
            catalog: OnceLock::new(),
        }
    }

    fn matches(&self, s: &Session) -> bool {
        self.inputs == Inputs::read(s)
            && self.slots == s.model.inventory.slots
            && self.context.as_ref().err() == Self::context(s).as_ref().err()
    }

    fn action(&self, operation: Operation) -> Action {
        Action {
            version: self.version,
            operation,
        }
    }

    fn plan(&self, index: usize) -> Option<&catalog::Plan> {
        self.catalog.get()?.as_ref().ok()?.plans.get(index)
    }
}

#[derive(Default)]
pub(super) struct State {
    controls: OnceLock<Controls>,
    selection: Option<(Scope, usize)>,
    queued_start: Option<u64>,
    profession: Option<u64>,
}

impl State {
    /// Blur revokes local tickets while retaining submitted actions and profession requests.
    pub(super) fn clear(&mut self) {
        self.controls.take();
        self.selection = None;
    }

    pub(super) fn refresh(&mut self, session: &Session) {
        if self.queued_start != session.craft_pending() {
            self.queued_start = None;
        }
        if self.controls.get().is_some_and(|c| !c.matches(session)) {
            self.clear();
        }
    }

    fn cancellable(&self, inputs: &Inputs) -> Option<u64> {
        match inputs.pending {
            Some(id) => self.queued_start.filter(|&start| start == id),
            None => inputs.active,
        }
    }
}

impl Host {
    fn craft_controls(&self) -> &Controls {
        self.crafting
            .controls
            .get_or_init(|| Controls::new(&self.session))
    }

    pub fn craft_state(&self) -> View<'_> {
        let state = &self.crafting;
        let c = self.craft_controls();
        let owner = self.session.craft_view();
        let selection = state.selection.and_then(|(ticket, index)| {
            let plan = c.plan(index)?;
            Some(Selection {
                recipe_id: &plan.recipe_id,
                target_slot: plan.target_slot,
                start: c.action(Operation::Start(ticket)),
                clear: c.action(Operation::Clear(ticket)),
            })
        });
        View {
            scope: self.scope,
            unavailable: c.context.as_ref().err(),
            owner,
            skills: c.skills.as_slice().as_flattened(),
            selection,
            pending_id: c.inputs.pending,
            cancel: state
                .cancellable(&c.inputs)
                .filter(|_| c.context.is_ok())
                .map(|id| c.action(Operation::Cancel(id))),
            event: owner.and_then(|v| event(v, state.profession)),
        }
    }

    pub fn craft_catalog(&self) -> Result<&[Recipe], &str> {
        let c = self.craft_controls();
        c.catalog
            .get_or_init(|| catalog::build(&self.session, c))
            .as_ref()
            .map(|catalog| catalog.rows.as_slice())
            .map_err(String::as_str)
    }

    pub(super) fn submit_craft(&mut self, action: Action) -> Result<(), CommandError> {
        use CommandError::{Craft, Stale};
        self.crafting.refresh(&self.session);
        let state = &mut self.crafting;
        let c = state
            .controls
            .get()
            .filter(|c| c.version == action.version)
            .ok_or(Stale)?;
        let context = c.context.as_ref().map_err(|_| Stale)?;
        match action.operation {
            Operation::Prepare(index) => {
                state.selection = None;
                c.plan(index).ok_or(Stale)?;
                state.selection = Some((Scope::default(), index));
                return Ok(());
            }
            Operation::Start(ticket) | Operation::Clear(ticket) => {
                let (_, index) = state.selection.filter(|&(t, _)| t == ticket).ok_or(Stale)?;
                state.selection = None;
                if matches!(action.operation, Operation::Clear(_)) {
                    return Ok(());
                }
                let plan = c.plan(index).ok_or(Stale)?;
                state.queued_start = Some(self.session.start_craft(&plan.original).map_err(Craft)?);
            }
            Operation::Profession(job) => {
                state.profession = Some(
                    self.session
                        .select_profession(context, job)
                        .map_err(Craft)?,
                );
            }
            Operation::Cancel(id) => {
                self.session.cancel_craft(context, id).map_err(Craft)?;
            }
        }
        state.clear();
        Ok(())
    }
}
