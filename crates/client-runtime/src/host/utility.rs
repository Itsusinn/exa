//! Survival actions on E. Inspection selects the device and Session decides availability.
//! Preflight and submit ordinary buttons in one click. Retain loss plans until confirmation.
use super::{inspection::Target, CommandError, Host, Scope};
use crate::input::View;
use exa_client_session::session::{Session, UtilityIntent, UtilityPlan, UtilityTarget};
pub use exa_protocol::UtilityInventory;
use exa_protocol::{
    CharacterLife, Equipment, EquipmentGeometry, EquipmentKind as Kind, PlayerInventory,
};

mod controls;
mod meters;
#[cfg(test)]
mod tests;

pub use controls::{Action, Confirmation, Controls, Fuel};
pub use exa_client_session::session::{UtilityHints, UtilityStatus};
pub use meters::Meters;

use controls::{Decision, Review};
use meters::Cache;

const STALE: &str = "设备、背包或操作已变化，请重新选择。";

pub struct Panel<'a> {
    pub target: Target,
    pub meters: Meters<'a>,
    /// Prefer server status. Nearby topology cannot prove power delivery.
    pub hints: Option<&'a UtilityHints>,
    pub controls: Option<Controls<'a>>,
    pub confirmation: Option<Confirmation<'a>>,
    /// Disable operations on all devices while pending. Show completion or uncertainty only on the original device.
    pub status: Option<&'a UtilityStatus>,
    pub error: Option<&'a str>,
}

fn visible_status(status: &UtilityStatus, device: u64) -> Option<&UtilityStatus> {
    match status {
        UtilityStatus::Pending { .. } => Some(status),
        UtilityStatus::Finished(result) if result.id == device => Some(status),
        UtilityStatus::Superseded { id, .. } if *id == device => Some(status),
        _ => None,
    }
}

// Copy up to 36 slots once per button set and compare each instance and quantity afterward.
struct Snapshot {
    scope: Scope,
    login: u64,
    player: u32,
    life: Option<CharacterLife>,
    id: u64,
    revision: u64,
    geometry: EquipmentGeometry,
    enabled: bool,
    bag: PlayerInventory,
}

impl Snapshot {
    fn read(s: &Session, scope: Scope, d: &Equipment) -> Self {
        Self {
            scope,
            login: s.generation,
            player: s.model.player_id,
            life: s.model.survival.as_ref().map(|o| o.life),
            id: d.id,
            revision: d.revision,
            geometry: d.geometry(),
            enabled: d.enabled,
            bag: s.model.inventory.clone(),
        }
    }

    fn matches(&self, s: &Session, scope: Scope, d: &Equipment) -> bool {
        self.scope == scope
            && self.login == s.generation
            && self.player == s.model.player_id
            && self.life == s.model.survival.as_ref().map(|o| o.life)
            && self.id == d.id
            && self.revision == d.revision
            && self.geometry == d.geometry()
            && self.enabled == d.enabled
            && self.bag == s.model.inventory
    }
}

struct Active {
    snapshot: Snapshot,
    target: UtilityTarget,
    review: Review<UtilityPlan>,
    fuel: Option<(UtilityInventory, Vec<Fuel>)>,
}

impl Active {
    fn update_fuel(&mut self, s: &Session, view: View, d: &Equipment) -> Result<(), String> {
        let Some(stock @ UtilityInventory::Fuel(_)) = d.utility else {
            return Ok(());
        };
        if self.fuel.as_ref().is_none_or(|(old, _)| *old != stock) {
            let choices = s
                .utility_fuel_choices(&self.target, view.yaw, view.pitch)?
                .into_iter()
                .filter_map(Fuel::read)
                .collect();
            self.fuel = Some((stock, choices));
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct State {
    active: Option<Active>,
    error: Option<String>,
    hints: Cache,
    preview: Cache,
}

impl State {
    pub(super) fn close(&mut self) {
        // Session retains queued requests. Closing cancels only unsubmitted actions.
        self.active = None;
        self.error = None;
    }

    /// Call after every world update and before clicking. Looking back cannot revive old buttons.
    pub(super) fn refresh(
        &mut self,
        s: &Session,
        scope: Scope,
        inspected: Option<&Equipment>,
        view: View,
    ) {
        let Some(active) = &mut self.active else {
            return;
        };
        if !inspected.is_some_and(|d| active.snapshot.matches(s, scope, d))
            || matches!(s.utility_status(), UtilityStatus::Pending { .. })
            || !s.utility_target(view.yaw, view.pitch).is_some_and(|t| {
                t.id() == active.target.id() && t.revision() == active.target.revision()
            })
        {
            self.error = active.review.plan().map(|_| STALE.into());
            self.active = None;
            return;
        }
        if let Err(reason) = active
            .review
            .check(|plan| s.check_utility_plan(plan, view.yaw, view.pitch))
        {
            self.error = Some(reason);
        }
    }

    fn panel<'a>(
        &'a mut self,
        s: &'a Session,
        target: Target,
        d: &'a Equipment,
        view: View,
    ) -> Option<Panel<'a>> {
        let scope = target.scope;
        self.refresh(s, scope, Some(d), view);
        if !d.kind.is_utility() && !matches!(d.kind, Kind::Tank | Kind::Pump) {
            return None;
        }
        if self.active.is_none() && !matches!(s.utility_status(), UtilityStatus::Pending { .. }) {
            if let Some(target) = s
                .utility_target(view.yaw, view.pitch)
                .filter(|t| t.id() == d.id && t.revision() == d.revision)
            {
                self.active = Some(Active {
                    snapshot: Snapshot::read(s, scope, d),
                    target,
                    review: Review::default(),
                    fuel: None,
                });
            }
        }
        if let Some(active) = &mut self.active {
            if let Err(reason) = active.update_fuel(s, view, d) {
                self.error = Some(reason);
                self.active = None;
            }
        }
        let active = self.active.as_ref();
        let confirmation = active.and_then(|a| a.review.confirmation());
        let controls = active.filter(|_| confirmation.is_none()).map(|a| {
            let fuel = a.fuel.as_ref().map_or(&[][..], |(_, list)| list.as_slice());
            Controls::new(a.review.version(), d, fuel)
        });
        Some(Panel {
            target,
            meters: Meters::read(s, d),
            hints: self.hints.get(s, d, false),
            controls,
            confirmation,
            status: visible_status(s.utility_status(), d.id),
            error: self.error.as_deref(),
        })
    }

    fn apply(&mut self, s: &mut Session, view: View, action: Action) -> Result<(), String> {
        let active = self.active.as_mut().ok_or(STALE)?;
        let target = &active.target;
        let decision = active.review.click(action, |intent| {
            let plan = s.preflight_utility(target, intent, view.yaw, view.pitch)?;
            if plan.requires_confirmation() != action.reviews_loss() {
                return Err(STALE.into());
            }
            let exact = plan.action();
            Ok((plan, exact))
        });
        match decision {
            Ok(Decision::Local) => Ok(()),
            Ok(Decision::Submit(plan)) => {
                self.active = None;
                s.submit_utility(plan, view.yaw, view.pitch).map(|_| ())
            }
            Err(reason) => {
                self.active = None;
                Err(reason)
            }
        }
    }
}

impl Host {
    pub fn utility_panel(&mut self, view: View) -> Option<Panel<'_>> {
        let Some(target) = self.inspection_target(view) else {
            self.utility.close();
            return None;
        };
        let d = self.session.model.terrain.equipment.get(&target.id)?;
        self.utility.panel(&self.session, target, d, view)
    }

    pub fn utility_preview_hints(&mut self, view: View) -> Option<&UtilityHints> {
        let d = self.industry(view)?.preview?.device;
        self.utility.preview.get(&self.session, &d, true)
    }

    pub(super) fn refresh_utility(&mut self, view: View) {
        if self.utility.active.is_none() {
            return;
        }
        let inspected = self
            .inspection_target(view)
            .and_then(|target| self.session.model.terrain.equipment.get(&target.id));
        self.utility
            .refresh(&self.session, self.scope, inspected, view);
    }

    /// Success covers local confirmation or enqueue only. Read utility_status for the outcome.
    pub(crate) fn apply_utility(&mut self, view: View, action: Action) -> Result<(), CommandError> {
        self.session
            .flush_container_close()
            .map_err(CommandError::NotSent)?;
        self.refresh_utility(view);
        // Preserve specific Session revalidation errors including expiry at 60 seconds. Stale clicks cannot overwrite them.
        if !self
            .utility
            .active
            .as_ref()
            .is_some_and(|active| active.review.accepts(action))
        {
            return Err(CommandError::Stale);
        }
        let result = self.utility.apply(&mut self.session, view, action);
        self.utility.error = None;
        result.map_err(|reason| {
            let stale = reason == STALE;
            self.utility.error = Some(reason);
            if stale {
                CommandError::Stale
            } else {
                CommandError::Unavailable
            }
        })
    }

    pub(crate) fn close_utility(&mut self) {
        self.utility.close();
    }

    /// Readable after closing. Session matches local request and device IDs. Superseded means unknown outcome.
    pub fn utility_status(&self) -> &UtilityStatus {
        self.session.utility_status()
    }
}
