use super::{Equipment, Kind, Scope, UtilityIntent, UtilityInventory, UtilityPlan, STALE};
use exa_protocol::{InventoryEntry, UtilityAction};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loss {
    Fuel(u64),
    Water { moles: u64, energy: u64 },
}

impl Loss {
    fn water(moles: f64, energy: f64) -> Self {
        Self::Water {
            moles: moles.to_bits(),
            energy: energy.to_bits(),
        }
    }

    fn from_action(action: UtilityAction) -> Option<Self> {
        match action {
            UtilityAction::DiscardFuel {
                expected_millijoules,
            } => Some(Self::Fuel(expected_millijoules)),
            UtilityAction::DrainWater {
                expected_moles,
                expected_internal_energy_j,
            } => Some(Self::water(expected_moles, expected_internal_energy_j)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click {
    Prepare(UtilityIntent, Option<Loss>),
    Confirm,
    Cancel,
}

/// Issue only from displayed controls. Retain Action without rereading slots or quantities at click time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    version: Scope,
    click: Click,
}

impl Action {
    pub(super) fn reviews_loss(self) -> bool {
        matches!(self.click, Click::Prepare(_, Some(_)))
    }
}

pub struct Fuel {
    pub slot: u8,
    pub entry: InventoryEntry,
    pub summary: String,
}

impl Fuel {
    pub(super) fn read(plan: UtilityPlan) -> Option<Self> {
        let UtilityAction::LoadFuel { slot, .. } = plan.action() else {
            return None;
        };
        Some(Self {
            slot,
            entry: plan.fuel_source()?.clone(),
            summary: plan.summary().into(),
        })
    }
}

pub struct Controls<'a> {
    version: Scope,
    device: &'a Equipment,
    fuel: &'a [Fuel],
}

impl<'a> Controls<'a> {
    pub(super) fn new(version: Scope, device: &'a Equipment, fuel: &'a [Fuel]) -> Self {
        Self {
            version,
            device,
            fuel,
        }
    }

    fn prepare(&self, intent: UtilityIntent, loss: Option<Loss>) -> Action {
        Action {
            version: self.version,
            click: Click::Prepare(intent, loss),
        }
    }

    pub fn toggle(&self) -> Option<Action> {
        matches!(
            self.device.kind,
            Kind::Generator | Kind::WaterIntake | Kind::WaterPurifier
        )
        .then(|| self.prepare(UtilityIntent::SetEnabled(!self.device.enabled), None))
    }

    /// Zero-based inventory slot, one item per load. Session derives candidates from capacity and catalogue.
    pub fn fuels(&self) -> &'a [Fuel] {
        self.fuel
    }

    pub fn load(&self, slot: u8) -> Option<Action> {
        (self.device.kind == Kind::Generator && self.fuel.iter().any(|f| f.slot == slot))
            .then(|| self.prepare(UtilityIntent::LoadFuel(slot), None))
    }

    /// Return preflight reasons for shortages and insufficient space without shrinking the batch.
    pub fn collect(&self, servings: u32) -> Option<Action> {
        (self.device.kind == Kind::WaterPurifier && (1..=64).contains(&servings))
            .then(|| self.prepare(UtilityIntent::CollectWater(servings), None))
    }

    pub fn review_loss(&self) -> Option<Action> {
        let d = self.device;
        match (d.kind, d.utility, d.contents.as_slice()) {
            (Kind::Generator, Some(UtilityInventory::Fuel(mj)), _) if !d.enabled && mj > 0 => {
                Some(self.prepare(UtilityIntent::DiscardFuel, Some(Loss::Fuel(mj))))
            }
            (Kind::Tank, _, [water]) => Some(self.prepare(
                UtilityIntent::DrainWater,
                Some(Loss::water(water.moles, d.internal_energy_j)),
            )),
            _ => None,
        }
    }
}

pub struct Confirmation<'a> {
    pub summary: &'a str,
    /// Exact millijoules or raw water moles and internal energy. Approximate values are for display.
    pub loss: UtilityAction,
    pub confirm: Action,
    pub cancel: Action,
}

pub(super) struct Review<P> {
    version: Scope,
    plan: Option<P>,
}

impl<P> Default for Review<P> {
    fn default() -> Self {
        Self {
            version: Scope::default(),
            plan: None,
        }
    }
}

pub(super) enum Decision<P> {
    Local,
    Submit(P),
}

impl Review<UtilityPlan> {
    pub(super) fn confirmation(&self) -> Option<Confirmation<'_>> {
        let plan = self.plan.as_ref()?;
        Some(Confirmation {
            summary: plan.summary(),
            loss: plan.action(),
            confirm: self.button(Click::Confirm),
            cancel: self.button(Click::Cancel),
        })
    }
}

impl<P> Review<P> {
    pub(super) fn version(&self) -> Scope {
        self.version
    }

    pub(super) fn accepts(&self, action: Action) -> bool {
        self.version == action.version
    }

    pub(super) fn plan(&self) -> Option<&P> {
        self.plan.as_ref()
    }

    fn button(&self, click: Click) -> Action {
        Action {
            version: self.version,
            click,
        }
    }

    pub(super) fn check(
        &mut self,
        validate: impl FnOnce(P) -> Result<P, String>,
    ) -> Result<(), String> {
        if let Some(plan) = self.plan.take() {
            match validate(plan) {
                Ok(original) => self.plan = Some(original),
                Err(reason) => {
                    self.version = Scope::default();
                    return Err(reason);
                }
            }
        }
        Ok(())
    }

    pub(super) fn click(
        &mut self,
        action: Action,
        prepare: impl FnOnce(UtilityIntent) -> Result<(P, UtilityAction), String>,
    ) -> Result<Decision<P>, String> {
        if !self.accepts(action) {
            return Err(STALE.into());
        }
        self.version = Scope::default();
        match (action.click, self.plan.take()) {
            (Click::Cancel, Some(_)) => Ok(Decision::Local),
            (Click::Confirm, Some(original)) => Ok(Decision::Submit(original)),
            (Click::Prepare(intent, displayed), None) => {
                let (plan, exact) = prepare(intent)?;
                if Loss::from_action(exact) != displayed {
                    return Err(STALE.into());
                }
                if displayed.is_some() {
                    self.plan = Some(plan);
                    Ok(Decision::Local)
                } else {
                    Ok(Decision::Submit(plan))
                }
            }
            _ => Err(STALE.into()),
        }
    }
}
