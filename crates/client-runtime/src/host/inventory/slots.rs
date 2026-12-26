use super::{
    Action, CommandError, ContainerCommand, Inventory, InventoryCommand, InventoryEntry, Operation,
    Stamp,
};
use crate::input::Direction;
use exa_client_session::session::Model;
use exa_protocol::{CarryLoad, ItemDefinition, CONTAINER_SLOTS, INVENTORY_SLOTS, ITEM_STACK_LIMIT};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Player(u8),
    Chest(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
    Quick,
}

pub struct Stack<'a> {
    pub entry: &'a InventoryEntry,
    pub name: Cow<'a, str>,
    pub definition: Option<&'a ItemDefinition>,
    pub limit: u32,
    pub mass_g: Option<u64>,
    pub volume_ml: Option<u64>,
}

impl<'a> Stack<'a> {
    pub fn from_entry(model: &'a Model, entry: &'a InventoryEntry) -> Self {
        let definition = model
            .item_registry
            .as_ref()
            .and_then(|r| r.get(&entry.item_id));
        let total = |value: u32| u64::from(value) * u64::from(entry.quantity);
        let label = crate::item_name(model, &entry.item_id).trim();
        let name = if label.is_empty() {
            Cow::Borrowed("未知物品")
        } else if label.contains(['\n', '\r', '\t']) {
            Cow::Owned(label.replace(['\n', '\r', '\t'], " "))
        } else {
            Cow::Borrowed(label)
        };
        Self {
            entry,
            name,
            definition,
            limit: definition.map_or(ITEM_STACK_LIMIT, |d| d.stack_limit),
            mass_g: definition.and_then(|d| d.mass_g).map(total),
            volume_ml: definition.and_then(|d| d.volume_ml).map(total),
        }
    }

    pub fn worn(&self) -> bool {
        self.entry.instance.is_some_and(|i| {
            self.definition
                .and_then(|d| d.durability_max)
                .is_some_and(|max| i.durability <= max / 5)
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub(super) stamp: Stamp,
    source: Slot,
    item: InventoryEntry,
    quantity: u32,
}

impl Drag {
    pub fn source(&self) -> Slot {
        self.source
    }

    pub fn quantity(&self) -> u32 {
        self.quantity
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum Move {
    Player(InventoryCommand),
    Chest(ContainerCommand),
}

impl Action {
    /// Only moves between the player and open container affect both inventories.
    pub fn transfer(&self) -> Option<&Drag> {
        let Operation::Move(drag, target) = &self.operation else {
            return None;
        };
        self.stamp.container?;
        match (drag.source, target) {
            (Slot::Player(_), Some(Slot::Player(_))) => None,
            _ => Some(drag),
        }
    }
}

impl<'a> Inventory<'a> {
    /// Automatic placement with the original selection, including split stacks.
    pub fn transfer_held(&self) -> Option<Action> {
        self.container()?;
        let drag = self.held()?;
        self.matches_drag(drag)
            .then(|| self.action(Operation::Move(Box::new(drag.clone()), None)))
    }

    pub fn selected(&self) -> u8 {
        self.session.model.inventory.selected
    }

    pub fn load(&self) -> Option<CarryLoad> {
        let m = &self.session.model;
        Some(m.inventory.load(m.item_registry.as_ref()?))
    }

    pub fn cursor(&self) -> Option<Slot> {
        self.state.cursor
    }

    pub fn focus_slot(&self, slot: Slot) -> Option<Action> {
        self.valid(slot)
            .then(|| self.action(Operation::Focus(slot)))
    }

    pub fn held(&self) -> Option<&'a Drag> {
        self.state.held.as_ref()
    }

    pub fn stack(&self, slot: Slot) -> Option<Stack<'a>> {
        let model = &self.session.model;
        let entry = match slot {
            Slot::Player(i) => model.inventory.slots.get(i as usize)?.as_ref()?,
            Slot::Chest(i) => self.container()?.items.get(i as usize)?,
        };
        Some(Stack::from_entry(model, entry))
    }

    /// Preserve empty slots. Inventory 0..9 is the hotbar and 9..36 is the backpack.
    pub fn player(&self) -> [Option<Stack<'a>>; INVENTORY_SLOTS] {
        std::array::from_fn(|i| self.stack(Slot::Player(i as u8)))
    }

    pub fn storage(&self) -> Option<[Option<Stack<'a>>; CONTAINER_SLOTS]> {
        self.container()?;
        Some(std::array::from_fn(|i| self.stack(Slot::Chest(i as u8))))
    }

    fn valid(&self, slot: Slot) -> bool {
        match slot {
            Slot::Player(i) => usize::from(i) < INVENTORY_SLOTS,
            Slot::Chest(i) => self.container().is_some() && usize::from(i) < CONTAINER_SLOTS,
        }
    }

    // Move vertically in display order. Clamp only the column when entering an eight-column container.
    pub(super) fn navigate(&self, direction: Direction) -> Action {
        let slot = self.cursor().unwrap_or(Slot::Player(self.selected()));
        let rows = if self.container().is_some() { 7 } else { 4 };
        let (row, col) = match slot {
            Slot::Player(i) => ((i / 9 + 3) % 4, i % 9),
            Slot::Chest(i) => (4 + i / 8, i % 8),
        };
        let width = if row < 4 { 9 } else { 8 };
        let (row, col) = match direction {
            Direction::Left => (row, (col + width - 1) % width),
            Direction::Right => (row, (col + 1) % width),
            Direction::Up => ((row + rows - 1) % rows, col),
            Direction::Down => ((row + 1) % rows, col),
        };
        let next = if row < 4 {
            Slot::Player((row + 1) % 4 * 9 + col)
        } else {
            Slot::Chest((row - 4) * 8 + col.min(7))
        };
        self.action(Operation::Focus(next))
    }

    pub fn drag(&self, source: Slot) -> Option<Drag> {
        let stack = self.stack(source)?;
        let quantity = stack.entry.quantity.min(stack.limit);
        (quantity > 0).then(|| Drag {
            stamp: self.stamp(),
            source,
            item: stack.entry.clone(),
            quantity,
        })
    }

    pub(super) fn matches_drag(&self, drag: &Drag) -> bool {
        self.stamp() == drag.stamp
            && self.stack(drag.source).is_some_and(|s| {
                s.entry == &drag.item
                    && (1..=s.limit.min(s.entry.quantity)).contains(&drag.quantity)
            })
    }

    pub fn clear_selection(&self) -> Action {
        self.action(Operation::Select(None))
    }

    pub fn click(&self, slot: Slot, button: Click) -> Option<Action> {
        if !self.valid(slot) {
            return None;
        }
        if button == Click::Quick {
            return Some(match self.drag(slot) {
                Some(drag) => self.action(Operation::Move(Box::new(drag), None)),
                None => self.clear_selection(),
            });
        }
        if let Some(held) = self.held() {
            let mut drag = held.clone();
            if button == Click::Right {
                drag.quantity = 1;
            }
            return self.drop_on(drag, slot);
        }
        let mut drag = self.drag(slot)?;
        if button == Click::Right {
            drag.quantity = drag.quantity.div_ceil(2);
        }
        Some(self.action(Operation::Select(Some(Box::new(drag)))))
    }

    pub fn drop_on(&self, drag: Drag, slot: Slot) -> Option<Action> {
        if !self.matches_drag(&drag) || !self.valid(slot) {
            return None;
        }
        if drag.source == slot || matches!((drag.source, slot), (Slot::Chest(_), Slot::Chest(_))) {
            return Some(self.clear_selection());
        }
        Some(self.action(Operation::Move(Box::new(drag), Some(slot))))
    }

    pub(super) fn movement(&self, drag: &Drag, target: Option<Slot>) -> Result<Move, CommandError> {
        if !self.matches_drag(drag) {
            return Err(CommandError::Stale);
        }
        let quantity = drag.quantity;
        let revision = drag.stamp.revision;
        let (slot, target, deposit) = match (drag.source, target) {
            (Slot::Player(from), Some(Slot::Player(to))) => {
                return Ok(Move::Player(InventoryCommand::Move {
                    revision,
                    from,
                    to,
                    quantity,
                }));
            }
            (Slot::Player(slot), None) if drag.stamp.container.is_none() => {
                return Ok(Move::Player(InventoryCommand::QuickMove { revision, slot }));
            }
            (Slot::Player(i), _) => (i, None, true),
            (Slot::Chest(i), Some(Slot::Player(to))) => (i, Some(to), false),
            (Slot::Chest(i), None) => (i, None, false),
            (Slot::Chest(_), Some(Slot::Chest(_))) => return Err(CommandError::Unavailable),
        };
        let (position, chest) = drag.stamp.container.ok_or(CommandError::Stale)?;
        Ok(Move::Chest(ContainerCommand::Transfer {
            position,
            revision: chest,
            inventory_revision: revision,
            slot,
            target,
            quantity,
            deposit,
        }))
    }
}
