//! Actions against live vehicle and inventory revisions, independent of the session.
use super::{VehicleSlot, CARGO_SLOTS, FUEL_CAPACITY_MILLIJOULES};
use crate::{item::ITEM_STACK_LIMIT, player::PlayerInput, valid_voxel, INVENTORY_SLOTS};
use serde::{Deserialize, Serialize};

const MAX: u64 = i64::MAX as u64;

/// Aiming and action data used for both preview and authoritative resolution.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleInteraction {
    pub yaw: f32,
    pub pitch: f32,
    pub action: VehicleAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleTarget {
    pub id: u64,
    pub revision: u64,
}

impl VehicleTarget {
    pub const MAX_ID: u64 = MAX;
    pub const MAX_REVISION: u64 = MAX;
    /// A driver must always be able to spend one more revision to leave.
    pub const MAX_OCCUPIED_REVISION: u64 = Self::MAX_REVISION - 1;

    pub fn valid_id(id: u64) -> bool {
        (1..=Self::MAX_ID).contains(&id)
    }

    pub fn valid_revision(revision: u64) -> bool {
        (1..=Self::MAX_REVISION).contains(&revision)
    }

    pub fn valid(self) -> bool {
        Self::valid_id(self.id) && Self::valid_revision(self.revision)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum VehicleAction {
    /// Selected ground voxel only. Derive hit, placement and heading on server.
    PlaceFrame {
        ground: [i32; 3],
        source: u8,
        inventory_revision: u64,
    },
    Inspect {
        id: u64,
    },
    Close,
    /// Expected revisions of both participants, even for discard confirmation.
    Operate {
        target: VehicleTarget,
        inventory_revision: u64,
        operation: VehicleOperation,
    },
    Board {
        target: VehicleTarget,
    },
    /// Match the currently driven ID. Use its live revision after any drive ticks.
    Leave {
        id: u64,
    },
}

impl VehicleAction {
    /// Identity carried by the request. Creating a frame assigns its ID on success.
    pub fn requested_id(self) -> Option<u64> {
        match self {
            Self::Inspect { id } | Self::Leave { id } => Some(id),
            Self::Board { target } | Self::Operate { target, .. } => Some(target.id),
            Self::PlaceFrame { .. } | Self::Close => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum VehicleOperation {
    RecoverFrame,
    Install {
        #[serde(with = "mount")]
        mount: VehicleSlot,
        source: u8,
    },
    Remove {
        #[serde(with = "mount")]
        mount: VehicleSlot,
    },
    Repair {
        #[serde(with = "mount")]
        mount: VehicleSlot,
        source: u8,
    },
    LoadFuel {
        source: u8,
    },
    /// Reuse the exact displayed positive balance and original target after
    /// confirmation. Never interpret this as a requested partial drain.
    DiscardFuel {
        expected_millijoules: u64,
    },
    Deposit {
        cargo_slot: u8,
        from: u8,
        quantity: u32,
    },
    Withdraw {
        cargo_slot: u8,
        target: Option<u8>,
        quantity: u32,
    },
}

// Encode indices into the same fixed order as the public array, never Rust
// discriminants. Unknown mounts cannot reach an action handler.
mod mount {
    use super::*;

    pub fn serialize<S: serde::Serializer>(slot: &VehicleSlot, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;
        let index = VehicleSlot::ALL
            .iter()
            .position(|v| v == slot)
            .ok_or_else(|| S::Error::custom("unknown vehicle mount"))?;
        s.serialize_u8(index as u8)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<VehicleSlot, D::Error> {
        let index = u8::deserialize(d)?;
        VehicleSlot::ALL
            .get(usize::from(index))
            .copied()
            .ok_or_else(|| serde::de::Error::custom("unknown vehicle mount"))
    }
}

fn carried(slot: u8) -> bool {
    usize::from(slot) < INVENTORY_SLOTS
}

impl VehicleInteraction {
    /// Range checks only. Resolve visibility, revisions and item-specific limits on live facts.
    pub fn valid(&self) -> bool {
        use VehicleAction::*;
        PlayerInput::valid_view(self.yaw, self.pitch)
            && match self.action {
                PlaceFrame {
                    ground,
                    source,
                    inventory_revision,
                } => valid_voxel(ground) && carried(source) && inventory_revision <= MAX,
                Inspect { id } | Leave { id } => VehicleTarget::valid_id(id),
                Close => true,
                Operate {
                    target,
                    inventory_revision,
                    operation,
                } => target.valid() && inventory_revision <= MAX && operation.valid(),
                Board { target } => target.valid(),
            }
    }
}

impl VehicleOperation {
    fn valid(self) -> bool {
        use VehicleOperation::*;
        let transfer =
            |slot: u8, n| usize::from(slot) < CARGO_SLOTS && (1..=ITEM_STACK_LIMIT).contains(&n);
        match self {
            RecoverFrame | Remove { .. } => true,
            Install { source, .. } | Repair { source, .. } | LoadFuel { source } => carried(source),
            DiscardFuel {
                expected_millijoules,
            } => (1..=FUEL_CAPACITY_MILLIJOULES).contains(&expected_millijoules),
            Deposit {
                cargo_slot,
                from,
                quantity,
            } => carried(from) && transfer(cargo_slot, quantity),
            Withdraw {
                cargo_slot,
                target,
                quantity,
            } => target.is_none_or(carried) && transfer(cargo_slot, quantity),
        }
    }
}
