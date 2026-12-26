use super::{
    Action, BodyPart, Inventory, NeedsAction, NeedsView, Operation, Position, Slot, Stack,
};
use crate::input::Direction;
use exa_protocol::{UseEffect, BANDAGE, WATER};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Portion {
    pub effect: UseEffect,
    pub level: u16,
    pub gain: u16,
    pub overflow: u16,
}

impl Stack<'_> {
    pub fn portion(&self, needs: &NeedsView) -> Option<Portion> {
        if self.entry.quantity == 0 || self.entry.instance.is_some() {
            return None;
        }
        let effect = self.definition?.effect?;
        let (level, amount) = match effect {
            UseEffect::Food(amount) => (needs.food, amount),
            UseEffect::Water(amount) => (needs.water, amount),
        };
        let gain = amount.min(10_000u16.saturating_sub(level));
        Some(Portion {
            effect,
            level,
            gain,
            overflow: amount - gain,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Equipment { id: u64, revision: u64 },
    Container(Position),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gather {
    Drink,
    Berries,
}

impl Gather {
    pub fn label(self) -> &'static str {
        match self {
            Self::Drink => "饮水",
            Self::Berries => "采野果",
        }
    }
}

pub struct Body<'a> {
    /// Include six injury sites, food, water, temperature, fatigue, rest, bandage progress and local receipts.
    pub needs: &'a NeedsView,
    pub selected: BodyPart,
    pub bandages: u32,
    pub first_bandage: Option<u8>,
}

impl<'a> Inventory<'a> {
    pub fn provision_pending(&self) -> bool {
        self.session.provision_pending()
    }

    pub fn portion(&self, slot: u8) -> Option<Portion> {
        self.stack(Slot::Player(slot))?
            .portion(&self.session.model.survival.as_ref()?.needs)
    }

    pub fn body(&self) -> Option<Body<'a>> {
        let m = &self.session.model;
        let needs = &m.survival.as_ref()?.needs;
        let mut bandages = 0;
        let mut first_bandage = None;
        for (i, stack) in m.inventory.slots.iter().enumerate() {
            if let Some(item) = stack
                .as_ref()
                .filter(|s| s.item_id == BANDAGE && s.quantity > 0)
            {
                first_bandage.get_or_insert(i as u8);
                bandages += item.quantity;
            }
        }
        Some(Body {
            needs,
            selected: BodyPart::ALL[self.state.part],
            bandages,
            first_bandage,
        })
    }

    pub fn select_part(&self, part: BodyPart) -> Action {
        self.action(Operation::Part(part))
    }

    pub(super) fn navigate_part(&self, direction: Direction) -> Action {
        let i = self.state.part;
        self.select_part(
            BodyPart::ALL[match direction {
                Direction::Left | Direction::Right => i ^ 1,
                Direction::Up => (i + 4) % 6,
                Direction::Down => (i + 2) % 6,
            }],
        )
    }

    fn needs(&self, action: NeedsAction) -> Option<Action> {
        self.session.model.survival.as_ref()?;
        if matches!(
            action,
            NeedsAction::Claim | NeedsAction::Use { .. } | NeedsAction::Gather { .. }
        ) && self.provision_pending()
        {
            return None;
        }
        Some(self.action(Operation::Needs(action)))
    }

    pub fn use_stack(&self, slot: u8) -> Option<Action> {
        let item_id = self.usable_stack(slot)?.entry.item_id.clone();
        self.needs(NeedsAction::Use { slot, item_id })
    }

    fn usable_stack(&self, slot: u8) -> Option<Stack<'a>> {
        let needs = &self.session.model.survival.as_ref()?.needs;
        self.stack(Slot::Player(slot))
            .filter(|s| !s.portion(needs).is_some_and(|p| p.gain == 0))
    }

    pub fn treat(&self) -> Option<Action> {
        let body = self.body()?;
        if let Some(d) = body.needs.dressing {
            return self.needs(NeedsAction::CancelBandage {
                action_id: d.action_id,
            });
        }
        self.bandage(body.selected, body.first_bandage?)
    }

    /// Explicit bandage selection for panels. The shortcut uses the first available slot.
    pub fn bandage(&self, part: BodyPart, slot: u8) -> Option<Action> {
        let needs = &self.session.model.survival.as_ref()?.needs;
        let item = self.stack(Slot::Player(slot))?.entry;
        if needs.dressing.is_some()
            || needs.rest.is_some()
            || needs.wounds[part as usize].bleeding == 0
            || item.item_id != BANDAGE
            || item.quantity == 0
        {
            return None;
        }
        self.needs(NeedsAction::Bandage {
            part,
            slot,
            item_id: BANDAGE.into(),
        })
    }

    pub fn rest(&self) -> Option<Action> {
        self.needs(match self.body()?.needs.rest {
            Some(rest) => NeedsAction::CancelRest {
                action_id: rest.action_id,
            },
            None => NeedsAction::StartRest,
        })
    }

    pub fn claim(&self) -> Option<Action> {
        self.needs(NeedsAction::Claim)
    }

    pub fn target(&self) -> Option<Target> {
        let (yaw, pitch) = (self.view.yaw, self.view.pitch);
        if let Some(device) = self.session.equipment_target(yaw, pitch) {
            return Some(Target::Equipment {
                id: device.id,
                revision: device.revision,
            });
        }
        self.session
            .container_target(yaw, pitch)
            .map(Target::Container)
    }

    pub fn open(&self) -> Option<Action> {
        let Target::Container(position) = self.target()? else {
            return None;
        };
        Some(self.action(Operation::Open(self.view, position)))
    }

    pub fn gather_hint(&self) -> Option<Gather> {
        let Operation::Needs(NeedsAction::Gather { expected, .. }) = self.gather()?.operation
        else {
            return None;
        };
        Some(if expected == WATER {
            Gather::Drink
        } else {
            Gather::Berries
        })
    }

    pub fn gather(&self) -> Option<Action> {
        self.needs(self.session.gather_target(self.view.yaw, self.view.pitch)?)
    }

    // Cancel only the displayed action ID. Recheck the original gathering ray without substituting a new target.
    pub(super) fn current(&self, request: &NeedsAction) -> bool {
        let Some(body) = self.body() else {
            return false;
        };
        match request {
            NeedsAction::Use { slot, item_id } => self
                .usable_stack(*slot)
                .is_some_and(|s| &s.entry.item_id == item_id),
            NeedsAction::Gather { yaw, pitch, .. } => {
                self.session.gather_target(*yaw, *pitch).as_ref() == Some(request)
            }
            NeedsAction::Claim => true,
            NeedsAction::StartRest => body.needs.rest.is_none(),
            NeedsAction::CancelRest { action_id } => {
                body.needs.rest.is_some_and(|r| r.action_id == *action_id)
            }
            NeedsAction::CancelBandage { action_id } => body
                .needs
                .dressing
                .is_some_and(|d| d.action_id == *action_id),
            NeedsAction::Bandage { part, slot, .. } => self.bandage(*part, *slot).is_some(),
        }
    }
}
