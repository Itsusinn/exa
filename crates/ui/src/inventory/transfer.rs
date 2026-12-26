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
    phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Waiting,
    Unconfirmed,
    Confirmed,
    Expired,
}

impl Phase {
    fn observe(
        self,
        age: Duration,
        before: [u64; 2],
        current: [u64; 2],
        quantities_match: impl FnOnce() -> bool,
    ) -> Self {
        if self == Self::Expired || age > Duration::from_secs(4) {
            return Self::Expired;
        }
        // A later edit by another player cannot undo an already observed transfer.
        if self == Self::Confirmed
            || (current == before.map(|n| n.saturating_add(1)) && quantities_match())
        {
            Self::Confirmed
        } else if current == before && age < Duration::from_secs(2) {
            Self::Waiting
        } else {
            Self::Unconfirmed
        }
    }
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
            phase: Phase::Waiting,
        })
    }

    pub(super) fn feedback(&mut self, frame: &Frame<'_>) -> Option<String> {
        let current = [
            frame.world.inventory.revision,
            frame.world.container.as_ref()?.revision,
        ];
        self.phase = self
            .phase
            .observe(self.submitted.elapsed(), self.revisions, current, || {
                totals(frame, &self.item) == Some(self.expected)
            });
        match self.phase {
            Phase::Waiting => Some(format!("等待确认 · {}", self.label)),
            Phase::Unconfirmed => Some("存取未确认，请核对两侧物品".into()),
            Phase::Confirmed => Some(format!("已{}", self.label)),
            Phase::Expired => None,
        }
    }
}

#[test]
fn transfer_can_confirm_late_but_cannot_replay_or_regress() {
    use Phase::*;
    let mut phase = Waiting;
    for (ms, revisions, matching, expected) in [
        (1999, [3, 4], false, Waiting),
        (2000, [3, 4], false, Unconfirmed),
        (2010, [4, 4], true, Unconfirmed),
        (2020, [4, 5], false, Unconfirmed),
        (2030, [4, 5], true, Confirmed),
        (4000, [4, 6], false, Confirmed),
        (4001, [4, 6], false, Expired),
    ] {
        phase = phase.observe(Duration::from_millis(ms), [3, 4], revisions, || matching);
        assert_eq!(phase, expected);
    }
}
