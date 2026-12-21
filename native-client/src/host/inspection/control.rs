use super::{
    Action, Equipment, Inspection, Kind, Operation, Session, Stamp, ThermalSettings, WAIT,
};
use exa_protocol::EquipmentCommand;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub revision: u64,
    pub settings: ThermalSettings,
}

/// Show absolute targets so a repeated old button cannot toggle a newer state.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Pump(bool),
    Reverse(bool),
    Valve(f64),
    Thermal(ThermalSettings),
    Unit(bool),
}

impl Change {
    fn matches(&self, d: &Equipment) -> bool {
        match self {
            Self::Pump(v) => d.enabled == *v,
            Self::Reverse(v) => d.pump_reversed == *v,
            Self::Valve(v) => d.opening == *v,
            Self::Thermal(v) => d.thermal.as_ref() == Some(v),
            Self::Unit(v) => d.unit_enabled == *v,
        }
    }

    pub(super) fn send(&self, s: &mut Session, stamp: Stamp) -> bool {
        let (id, revision) = (stamp.target.id, stamp.target.revision);
        let (yaw, pitch) = (stamp.view.yaw, stamp.view.pitch);
        let Some(d) = s.model.terrain.equipment.get(&id) else {
            return false;
        };
        // Fill unchanged protocol fields from the same revision only.
        let configure = |enabled, opening, pump_reversed| EquipmentCommand::Configure {
            id,
            revision,
            yaw,
            pitch,
            enabled,
            opening,
            pump_reversed,
        };
        let command = match self {
            Self::Pump(v) => configure(*v, d.opening, d.pump_reversed),
            Self::Reverse(v) => configure(d.enabled, d.opening, *v),
            Self::Valve(v) => configure(d.enabled, *v, d.pump_reversed),
            Self::Unit(v) => return s.set_unit_enabled(id, revision, *v, yaw, pitch),
            Self::Thermal(settings) => EquipmentCommand::ConfigureThermal {
                id,
                revision,
                yaw,
                pitch,
                settings: settings.clone(),
            },
        };
        s.configure_equipment(command)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Feedback {
    Idle,
    Sent(Change),
    /// Matching target fields in a later authoritative update do not identify the operator.
    Confirmed(Change),
    Conflict(Change),
    Unconfirmed(Change),
}

struct Pending {
    revision: u64,
    previous: Option<ThermalSettings>,
    since: Instant,
}

pub(super) struct Control {
    pub(super) draft: Option<Draft>,
    pub(super) feedback: Feedback,
    pending: Option<Pending>,
}

impl Control {
    pub(super) fn new(d: &Equipment) -> Self {
        Self {
            draft: d.thermal.clone().map(|settings| Draft {
                revision: d.revision,
                settings,
            }),
            feedback: Feedback::Idle,
            pending: None,
        }
    }

    pub(super) fn load(&mut self, revision: u64, settings: ThermalSettings) {
        self.draft = Some(Draft { revision, settings });
        self.feedback = Feedback::Idle;
    }

    pub(super) fn sent(
        &mut self,
        revision: u64,
        change: Change,
        previous: Option<ThermalSettings>,
        since: Instant,
    ) {
        self.feedback = Feedback::Sent(change);
        self.pending = Some(Pending {
            revision,
            previous,
            since,
        });
    }

    pub(super) fn observe(&mut self, d: &Equipment, now: Instant) {
        let (Some(p), Feedback::Sent(change)) = (&self.pending, &self.feedback) else {
            return;
        };
        self.feedback = if d.revision <= p.revision {
            if now.duration_since(p.since) <= WAIT {
                return;
            }
            Feedback::Unconfirmed(change.clone())
        } else if !change.matches(d) {
            Feedback::Conflict(change.clone())
        } else {
            // Switching a unit must preserve unapplied thermal drafts without refreshing stale versions.
            if let Some(draft) = &mut self.draft {
                if draft.revision == p.revision
                    && (matches!(change, Change::Thermal(_))
                        || (matches!(change, Change::Unit(_)) && p.previous == d.thermal))
                {
                    draft.revision = d.revision;
                }
            }
            Feedback::Confirmed(change.clone())
        };
        self.pending = None;
    }
}

impl Inspection<'_> {
    pub fn busy(&self) -> bool {
        matches!(self.feedback, Feedback::Sent(_))
    }

    fn change(&self, change: Change) -> Option<Action> {
        (!self.busy()).then(|| self.action(Operation::Change(change)))
    }

    pub fn toggle_pump(&self) -> Option<Action> {
        (self.device.kind == Kind::Pump).then_some(())?;
        self.change(Change::Pump(!self.device.enabled))
    }

    pub fn reverse_pump(&self) -> Option<Action> {
        (self.device.kind == Kind::Pump).then_some(())?;
        self.change(Change::Reverse(!self.device.pump_reversed))
    }

    pub fn valve(&self, opening: f64) -> Option<Action> {
        (self.device.kind == Kind::Valve
            && (0.0..=1.0).contains(&opening)
            && self.device.opening != opening)
            .then_some(())?;
        self.change(Change::Valve(opening))
    }

    pub fn toggle_unit(&self) -> Option<Action> {
        self.device.kind.is_process_unit().then_some(())?;
        self.change(Change::Unit(!self.device.unit_enabled))
    }

    pub fn reload_thermal(&self) -> Option<Action> {
        (!self.busy() && self.device.kind.has_thermal_control() && self.device.thermal.is_some())
            .then(|| self.action(Operation::Reload))
    }

    fn current_draft(&self) -> Option<&Draft> {
        self.draft.filter(|draft| {
            self.device.kind.has_thermal_control() && draft.revision == self.device.revision
        })
    }

    /// Update only the local draft. Validate manual fraction and target temperature even in disabled mode.
    pub fn edit_thermal(&self, settings: ThermalSettings) -> Option<Action> {
        self.current_draft()?;
        (!self.busy() && settings.valid()).then(|| self.action(Operation::Edit(settings)))
    }

    pub fn apply_thermal(&self) -> Option<Action> {
        let settings = &self.current_draft()?.settings;
        settings.valid().then_some(())?;
        self.change(Change::Thermal(settings.clone()))
    }

    pub(super) fn accepts(&self, action: &Action) -> bool {
        if self.stamp != action.stamp {
            return false;
        }
        let allowed = match &action.operation {
            Operation::Change(change) => match change {
                Change::Pump(_) => self.toggle_pump(),
                Change::Reverse(_) => self.reverse_pump(),
                Change::Valve(v) => self.valve(*v),
                Change::Thermal(_) => self.apply_thermal(),
                Change::Unit(_) => self.toggle_unit(),
            },
            Operation::Reload => self.reload_thermal(),
            Operation::Edit(settings) => self.edit_thermal(settings.clone()),
            Operation::Check => self.check_assembly(),
        };
        allowed.as_ref() == Some(action)
    }
}
