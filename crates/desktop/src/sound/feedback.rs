//! Compare ready snapshots of the same character. Pickup input and requests alone do not imply changes.
use exa_client_runtime::{audio::Cue, Frame};

#[derive(Default)]
struct Stack {
    id: String,
    quantity: u32,
    instance: Option<([u8; 16], u32)>,
}

impl Stack {
    fn update(&mut self, id: &str, quantity: u32, instance: Option<([u8; 16], u32)>) -> bool {
        if self.id == id && self.quantity == quantity && self.instance == instance {
            return false;
        }
        id.clone_into(&mut self.id);
        self.quantity = quantity;
        self.instance = instance;
        true
    }
}

#[derive(Default)]
pub(super) struct Feedback {
    hp: i32,
    selected: u8,
    revision: Option<u64>,
    // Match the first nine PlayerInventory slots. Other slots need a visible inventory panel.
    slots: [Stack; 9],
}

impl Feedback {
    pub(super) fn observe(&mut self, frame: &Frame<'_>) -> Option<Cue> {
        let model = frame.world;
        let items = &model.inventory;
        let initial = self.revision.is_none();
        let hit = model.hp < self.hp;
        let mut changed = self.selected != items.selected;
        self.hp = model.hp;
        self.selected = items.selected;
        if self.revision != Some(items.revision) {
            self.revision = Some(items.revision);
            for (old, slot) in self.slots.iter_mut().zip(&items.slots) {
                changed |= match slot {
                    Some(entry) => old.update(
                        &entry.item_id,
                        entry.quantity,
                        entry.instance.map(|i| (i.uuid, i.durability)),
                    ),
                    None => old.update("", 0, None),
                };
            }
        }
        if initial {
            None
        } else if hit {
            Some(Cue::Hit)
        } else {
            changed.then_some(Cue::Item)
        }
    }
}

#[test]
fn hotbar_compares_quantity_definition_instance_and_wear() {
    let mut stack = Stack::default();
    assert!(stack.update("exa:grass", 2, None));
    assert!(!stack.update("exa:grass", 2, None));
    assert!(stack.update("exa:grass", 1, None));
    assert!(stack.update("exa:stone", 1, None));
    assert!(stack.update("exa:hammer", 1, Some(([1; 16], 9))));
    assert!(stack.update("exa:hammer", 1, Some(([1; 16], 8))));
    assert!(stack.update("exa:hammer", 1, Some(([2; 16], 8))));
    assert!(stack.update("", 0, None));
    assert!(!stack.update("", 0, None));
}
