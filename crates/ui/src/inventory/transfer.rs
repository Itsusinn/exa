//! Transfers have no request ID. Report a change only when both revisions and
//! the two item totals match, including the instance of a non-stackable tool.
use super::{Controller, Drag, Frame, Slot};
use exa_protocol::InventoryEntry;
use std::time::{Duration, Instant};

pub(super) struct Pending {
    submitted: Instant,
    item: InventoryEntry,
    expected: [i64; 2],
    revisions: [u64; 2],
    label: String,
    observed: bool,
}

fn totals(frame: &Frame<'_>, item: &InventoryEntry) -> Option<[i64; 2]> {
    let world = frame.world;
    let count = |entry: &InventoryEntry| {
        if entry.item_id == item.item_id && entry.instance == item.instance {
            i64::from(entry.quantity)
        } else {
            0
        }
    };
    Some([
        world.inventory.slots.iter().flatten().map(count).sum(),
        world.container.as_ref()?.items.iter().map(count).sum(),
    ])
}

impl Pending {
    pub(super) fn new(game: &Controller, drag: &Drag) -> Option<Self> {
        let frame = game.frame();
        let stack = game.inventory()?.stack(drag.source())?;
        let [bag, chest] = totals(&frame, stack.entry)?;
        let n = i64::from(drag.quantity());
        let (verb, delta) = match drag.source() {
            Slot::Player(_) => ("存入", n),
            Slot::Chest(_) => ("取出", -n),
        };
        Some(Self {
            submitted: Instant::now(),
            item: stack.entry.clone(),
            expected: [bag - delta, chest + delta],
            revisions: [
                frame.world.inventory.revision,
                frame.world.container.as_ref()?.revision,
            ],
            label: format!("{verb} {} ×{n}", stack.name),
            observed: false,
        })
    }

    pub(super) fn feedback(&mut self, frame: &Frame<'_>) -> Option<String> {
        let age = self.submitted.elapsed();
        if age > Duration::from_secs(4) {
            return None;
        }
        let current = [
            frame.world.inventory.revision,
            frame.world.container.as_ref()?.revision,
        ];
        // A later edit by another player cannot undo an already observed transfer.
        self.observed = self.observed
            || (current == self.revisions.map(|n| n.saturating_add(1))
                && totals(frame, &self.item) == Some(self.expected));
        if self.observed {
            return Some(format!("已{}", self.label));
        }
        if current == self.revisions && age < Duration::from_secs(2) {
            return Some(format!("等待确认 · {}", self.label));
        }
        Some("存取未确认，请核对两侧物品".into())
    }
}
