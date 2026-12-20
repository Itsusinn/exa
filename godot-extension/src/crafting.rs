//! Main-thread projections of private survival data. Catalog controls and a
//! confirmation bind to the exact context and plans that produced their labels.
mod catalog;

use super::GameBridge;
use exa_client::session::{CraftContext, CraftFailure, CraftPlan, Session};
use exa_protocol::{
    CraftStatus, CraftView, GameMode, InventoryEntry, Profession, Progression, Skill,
    EXPERIENCE_THRESHOLDS, MAX_EXPERIENCE, MAX_LEVEL, TICKS_PER_SECOND,
};
use godot::{builtin::VariantType, prelude::*};
use std::sync::atomic::{AtomicI64, Ordering};

const STALE: &str = "操作已失效，请刷新后重选。";
const EXHAUSTED: &str = "操作编号已用尽，请重新启动游戏。";
const PROFESSIONS: [(Profession, &str, Skill); 3] = [
    (Profession::Carpenter, "木匠", Skill::Carpentry),
    (Profession::Medic, "医护员", Skill::FirstAid),
    (Profession::Mechanic, "机械师", Skill::Mechanics),
];

fn skill_name(skill: Skill) -> &'static str {
    match skill {
        Skill::Carpentry => "木工",
        Skill::FirstAid => "急救",
        Skill::Mechanics => "机械",
    }
}

// Never recycle a button ID, even across GameBridge instances. No global
// collection owns the plans or any references to Godot objects.
fn ticket() -> Option<i64> {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .ok()
}

// A typed i64 FFI argument could already have been coerced from a float.
fn integer(value: &Variant) -> Option<i64> {
    (value.get_type() == VariantType::INT)
        .then(|| value.try_to::<i64>().ok())
        .flatten()
}

fn matches_ticket(value: &Variant, expected: i64) -> bool {
    expected > 0 && integer(value) == Some(expected)
}

fn rejected(reason: &str) -> VarDictionary {
    vdict! { "ok" => false, "queued" => false, "reason" => reason }
}

fn submitted(result: Result<u64, CraftFailure>) -> VarDictionary {
    match result {
        // Session reserves only positive IDs representable by a Godot int.
        Ok(id) => vdict! {
            "ok" => true, "queued" => true, "request_id" => id as i64,
            "reason" => "", "message" => "已入队，等待服务端确认。"
        },
        Err(error) => rejected(&error.to_string()),
    }
}

#[derive(PartialEq, Eq)]
struct Life {
    login: u64,
    player: u32,
    generation: u32,
}

// Only changes that affect controls invalidate the catalog. In particular
// neither movement acknowledgements nor remaining ticks issue new tickets.
#[derive(PartialEq, Eq)]
struct Inputs {
    life: Life,
    mode: Option<GameMode>,
    demo: bool,
    ready: bool,
    dead: bool,
    grounded: bool,
    recovering: bool,
    revision: u64,
    pending: Option<u64>,
    watermark: u64,
    action: Option<u64>,
    progression: Option<Progression>,
    error: Option<CraftFailure>,
}

impl Inputs {
    fn read(session: &Session, error: Option<CraftFailure>) -> Self {
        let m = &session.model;
        let owner = m.survival.as_deref();
        let view = session.craft_view();
        Self {
            life: Life {
                login: session.generation,
                player: m.player_id,
                generation: owner.map_or(0, |s| s.life.generation),
            },
            mode: m.calendar.map(|(mode, _)| mode),
            demo: session.demo(),
            ready: m.ready,
            dead: m.dead() || (m.ready && m.hp <= 0),
            grounded: m.body.grounded,
            recovering: owner.is_some_and(|s| s.needs.rest.is_some() || s.needs.dressing.is_some()),
            revision: m.inventory.revision,
            pending: session.craft_pending(),
            watermark: view.map_or(0, |v| v.request_id),
            action: view.and_then(|v| v.active.as_ref()).map(|a| a.action_id),
            progression: view.map(|v| v.progression.clone()),
            error,
        }
    }
}

struct Controls {
    inputs: Inputs,
    context: Option<CraftContext>,
    slots: Vec<Option<InventoryEntry>>,
    version: i64,
    cancel: Option<(i64, u64)>,
    skills: VarArray,
    catalog: Option<catalog::Catalog>,
    selection: Option<(i64, usize)>,
    state: Option<(Option<CraftView>, VarDictionary)>,
}

#[derive(Default)]
pub(super) struct Crafting {
    controls: Option<Controls>,
    queued_start: Option<u64>,
    profession_request: Option<u64>,
}

impl Crafting {
    fn state(&mut self, session: &Session) -> VarDictionary {
        self.refresh(session);
        let profession_request = self.profession_request;
        self.controls
            .as_mut()
            .map_or_else(VarDictionary::new, |controls| {
                controls.state(session.craft_view(), profession_request)
            })
    }

    fn refresh(&mut self, session: &Session) -> &mut Controls {
        let (context, error) = match session.craft_context() {
            Ok(context) => (Some(context), None),
            Err(error) => (None, Some(error)),
        };
        let inputs = Inputs::read(session, error);
        let slots = &session.model.inventory.slots;
        if let Some(old) = &self.controls {
            if old.inputs.life != inputs.life {
                self.queued_start = None;
                self.profession_request = None;
            }
            if old.inputs != inputs || (context.is_some() && old.slots != *slots) {
                self.controls = None;
            }
        }
        if self.queued_start != inputs.pending {
            self.queued_start = None;
        }
        self.controls.get_or_insert_with(|| {
            // A queued start may be cancelled immediately, but another pending
            // request (including cancellation itself) must not be duplicated.
            let cancellable = if inputs.pending.is_some() {
                self.queued_start
            } else {
                inputs.action
            };
            let cancel = cancellable
                .filter(|_| context.is_some())
                .and_then(|id| Some((ticket()?, id)));
            let skills = skills(inputs.progression.as_ref());
            Controls {
                inputs,
                slots: if context.is_some() {
                    slots.clone()
                } else {
                    Vec::new()
                },
                context,
                version: ticket().unwrap_or_default(),
                cancel,
                skills,
                catalog: None,
                selection: None,
                state: None,
            }
        })
    }
}

fn skills(progression: Option<&Progression>) -> VarArray {
    let thresholds = EXPERIENCE_THRESHOLDS
        .iter()
        .map(|n| n.to_variant())
        .collect::<VarArray>()
        .into_read_only();
    progression
        .into_iter()
        .flat_map(|p| {
            PROFESSIONS.map(|(job, name, skill)| {
                let level = p.level(skill);
                let next = EXPERIENCE_THRESHOLDS.get(usize::from(level) + 1);
                // Preview the actual capped bonus on a copy, never on the owner.
                let mut preview = p.clone();
                preview.select_profession(job);
                vdict! {
                "skill" => skill_name(skill), "level" => level, "xp" => p.experience(skill),
                "max_level" => MAX_LEVEL, "max_xp" => MAX_EXPERIENCE, "thresholds" => &thresholds,
                "next_xp" => next.map_or(-1, |xp| i64::from(*xp)),
                "profession" => name, "selected" => p.profession() == Some(job),
                "bonus_xp" => preview.experience(skill) - p.experience(skill)
            }.into_read_only().to_variant()
            })
        })
        .collect::<VarArray>()
        .into_read_only()
}

impl Controls {
    fn reason(&self) -> String {
        if self.inputs.demo {
            "离线演示不可制作。".into()
        } else if let Some(error) = &self.inputs.error {
            error.to_string()
        } else if self.version == 0 {
            EXHAUSTED.into()
        } else {
            String::new()
        }
    }

    fn can_choose(&self) -> bool {
        self.version > 0
            && self.context.is_some()
            && self.inputs.action.is_none()
            && self.inputs.pending.is_none()
            && self
                .inputs
                .progression
                .as_ref()
                .is_some_and(|p| p.profession().is_none())
    }

    fn state(
        &mut self,
        view: Option<&CraftView>,
        profession_request: Option<u64>,
    ) -> VarDictionary {
        // Compare the entire view, including the event belonging to an older
        // request and progress at an unchanged request watermark.
        if let Some((old, state)) = &self.state {
            if old.as_ref() == view {
                return state.clone();
            }
        }
        let inputs = &self.inputs;
        let mode = match inputs.mode {
            Some(GameMode::Sandbox) => "sandbox",
            Some(GameMode::Survival) => "survival",
            None => "",
        };
        let selected = inputs
            .progression
            .as_ref()
            .and_then(Progression::profession);
        let profession = PROFESSIONS
            .iter()
            .find(|(job, _, _)| Some(*job) == selected)
            .map_or("", |(_, label, _)| *label);
        let active = view.and_then(|v| v.active.as_ref());
        let event = view.and_then(|v| v.result.as_ref());
        let (status, kind) = match event.map(|r| r.status) {
            None => ("", ""),
            Some(CraftStatus::Interrupted) => ("interrupted", "interrupted"),
            Some(CraftStatus::Rejected) => ("rejected", "rejected"),
            Some(CraftStatus::Success) if active.is_some() => ("success", "started"),
            Some(CraftStatus::Success) if event.map(|r| r.request_id) == profession_request => {
                ("success", "profession")
            }
            Some(CraftStatus::Success) => ("success", "completed"),
        };
        let reason = self.reason();
        let state = vdict! {
            "game_mode" => mode, "demo" => inputs.demo, "ready" => inputs.ready,
            "available" => reason.is_empty(), "reason" => reason.as_str(),
            "dead" => inputs.dead, "life_generation" => inputs.life.generation,
            "catalog_version" => self.version, "skills" => &self.skills, "profession" => profession,
            "can_choose" => self.can_choose(), "pending_id" => inputs.pending.unwrap_or_default() as i64,
            "request_id" => inputs.watermark as i64, "request_limit" => i64::MAX,
            "ticks_per_second" => TICKS_PER_SECOND as i64,
            "action_id" => inputs.action.unwrap_or_default() as i64,
            "recipe_id" => active.map_or("", |a| a.recipe_id.as_str()),
            "target_slot" => active.and_then(|a| a.target_slot).map_or(-1, i64::from),
            "remaining_ticks" => active.map_or(0, |a| a.remaining_ticks),
            "total_ticks" => active.map_or(0, |a| a.total_ticks),
            "cancel_ticket" => self.cancel.map_or(0, |(token, _)| token),
            "result_id" => event.map_or(0, |r| r.request_id as i64),
            "result_status" => status, "result_kind" => kind,
            "result_message" => event.map_or("", |r| r.message.as_str())
        }.into_read_only();
        self.state = Some((view.cloned(), state.clone()));
        state
    }
}

#[godot_api(secondary)]
impl GameBridge {
    #[func]
    fn craft_state(&mut self) -> VarDictionary {
        self.crafting.state(&self.session)
    }

    #[func]
    fn craft_catalog(&mut self) -> VarDictionary {
        let controls = self.crafting.refresh(&self.session);
        if let Some(catalog) = &controls.catalog {
            return catalog.rows.clone();
        }
        match catalog::build(&self.session, controls) {
            Ok(catalog) => {
                let rows = catalog.rows.clone();
                controls.catalog = Some(catalog);
                rows
            }
            Err(reason) => rejected(&reason),
        }
    }

    #[func]
    fn craft_select_profession(&mut self, version: Variant, index: Variant) -> VarDictionary {
        let controls = self.crafting.refresh(&self.session);
        let Some((job, _, _)) = integer(&index)
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| PROFESSIONS.get(i))
        else {
            return rejected("职业编号无效。");
        };
        let Some(context) = controls
            .context
            .as_ref()
            .filter(|_| matches_ticket(&version, controls.version))
        else {
            return rejected(STALE);
        };
        let result = self.session.select_profession(context, *job);
        if let Ok(id) = result {
            self.crafting.profession_request = Some(id);
        }
        submitted(result)
    }

    /// A target button carries a plan ID, never a free-form slot to rebind.
    /// Every selection, including an invalid one, revokes the previous confirm.
    #[func]
    fn craft_prepare(&mut self, choice: Variant) -> VarDictionary {
        let controls = self.crafting.refresh(&self.session);
        controls.selection = None;
        let Some(catalog) = &controls.catalog else {
            return rejected(STALE);
        };
        let Some(index) = catalog
            .plans
            .iter()
            .position(|(id, _)| matches_ticket(&choice, *id))
        else {
            return rejected(STALE);
        };
        let Some(token) = ticket() else {
            return rejected(EXHAUSTED);
        };
        controls.selection = Some((token, index));
        vdict! { "ok" => true, "queued" => false, "start_ticket" => token, "reason" => "" }
    }

    #[func]
    fn craft_clear_selection(&mut self) {
        if let Some(controls) = &mut self.crafting.controls {
            controls.selection = None;
        }
    }

    #[func]
    fn craft_start(&mut self, confirmation: Variant) -> VarDictionary {
        let controls = self.crafting.refresh(&self.session);
        let Some((token, index)) = controls.selection else {
            return rejected(STALE);
        };
        if !matches_ticket(&confirmation, token) {
            return rejected(STALE);
        }
        controls.selection = None;
        let Some((_, plan)) = controls.catalog.as_ref().and_then(|c| c.plans.get(index)) else {
            return rejected(STALE);
        };
        let result = self.session.start_craft(plan);
        if let Ok(id) = result {
            self.crafting.queued_start = Some(id);
        }
        submitted(result)
    }

    #[func]
    fn craft_cancel(&mut self, cancellation: Variant) -> VarDictionary {
        let controls = self.crafting.refresh(&self.session);
        let Some((token, id)) = controls.cancel else {
            return rejected(STALE);
        };
        let Some(context) = controls
            .context
            .as_ref()
            .filter(|_| matches_ticket(&cancellation, token))
        else {
            return rejected(STALE);
        };
        submitted(self.session.cancel_craft(context, id))
    }
}
