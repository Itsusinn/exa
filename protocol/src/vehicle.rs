//! Individual vehicle records. Check requests, results and snapshots explicitly
//! after decoding. The enclosing stream owns frame limits, visibility, ordering,
//! uniqueness, session / generation checks and replay protection.

use crate::{
    valid_position, valid_voxel, InventoryEntry, ItemRegistry, PlayerInput, INVENTORY_SLOTS,
    ITEM_STACK_LIMIT,
};
use exa_model::vehicle::{AssemblyFields, VehicleAssembly};
pub use exa_model::{
    utility::fuel_millijoules,
    vehicle::{VehiclePart, VehicleSlot, CARGO_SLOTS, FUEL_CAPACITY_MILLIJOULES, MAX_DURABILITY},
};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

const MAX: u64 = i64::MAX as u64;

fn positive(value: u64) -> bool {
    (1..=MAX).contains(&value)
}

fn player(id: u32) -> bool {
    (1..=i32::MAX as u32).contains(&id)
}

fn view(yaw: f32, pitch: f32) -> bool {
    PlayerInput {
        yaw,
        pitch,
        ..Default::default()
    }
    .valid()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleTarget {
    pub id: u64,
    pub revision: u64,
}

impl VehicleTarget {
    fn valid(self) -> bool {
        positive(self.id) && positive(self.revision)
    }
}

/// Session player ID and absolute gaze in radians, independent of the chassis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Driver {
    pub player_id: u32,
    pub yaw: f32,
    pub pitch: f32,
}

/// Public row. No persistent identities, contents or owner-only state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct VehicleSnapshot {
    pub target: VehicleTarget,
    /// Centre of the ground plane in metres.
    pub anchor: [f32; 3],
    pub yaw: f32,
    pub speed_mm_s: i32,
    /// VehicleSlot::ALL: front axle, rear axle, seat, engine, cargo box.
    /// None means absent. Some(0) is still installed.
    pub durability: [Option<u8>; 5],
    pub fuel_millijoules: u64,
    pub driver: Option<Driver>,
}

impl VehicleSnapshot {
    pub fn new(
        target: VehicleTarget,
        anchor: [f32; 3],
        yaw: f32,
        speed_mm_s: i32,
        assembly: VehicleAssembly,
        driver: Option<Driver>,
    ) -> Option<Self> {
        let row = Self {
            target,
            anchor,
            yaw,
            speed_mm_s,
            durability: VehicleSlot::ALL.map(|slot| assembly.durability(slot)),
            fuel_millijoules: assembly.fuel_millijoules(),
            driver,
        };
        row.validated_assembly()?;
        Some(row)
    }

    /// Check the entire row's shape and restore the assembly. Consumers must
    /// still call VehiclePose::new and DriveState::new for bounds and speed,
    /// then check actual support and occupancy in the authoritative world.
    pub fn validated_assembly(&self) -> Option<VehicleAssembly> {
        if !self.target.valid() || !valid_position(self.anchor) || !view(self.yaw, 0.) {
            return None;
        }
        let [front_axle, rear_axle, seat, engine, cargo_box] = self.durability;
        let assembly = VehicleAssembly::from_fields(AssemblyFields {
            front_axle,
            rear_axle,
            seat,
            engine,
            cargo_box,
            fuel_millijoules: self.fuel_millijoules,
        })
        .ok()?;
        if let Some(driver) = self.driver {
            // Impact can leave an occupied vehicle stopped on a broken axle.
            if !player(driver.player_id)
                || !view(driver.yaw, driver.pitch)
                || front_axle.is_none()
                || rear_axle.is_none()
                || seat.unwrap_or(0) == 0
            {
                return None;
            }
            if self.speed_mm_s != 0 {
                assembly.check_pedal().ok()?;
            }
        } else if self.speed_mm_s != 0 {
            return None;
        }
        Some(assembly)
    }
}

/// Private selection only. No row means no selection. A row without slots
/// identifies a selected frame without a box. Preserve all holes in a box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VehicleCargo {
    pub target: VehicleTarget,
    #[serde(with = "cargo_slots")]
    pub slots: Option<[Option<InventoryEntry>; CARGO_SLOTS]>,
}

impl VehicleCargo {
    /// Match the selected public row and login catalog. The authority must
    /// separately enforce access and UUID uniqueness across all owners.
    pub fn valid_for(&self, row: &VehicleSnapshot, items: &ItemRegistry) -> bool {
        if self.target != row.target {
            return false;
        }
        let Some(assembly) = row.validated_assembly() else {
            return false;
        };
        let Some(slots) = &self.slots else {
            return assembly.cargo_slots() == 0;
        };
        if assembly.cargo_slots() != slots.len() || !cargo_slots::valid_keys(&self.slots) {
            return false;
        }
        let mut seen = std::collections::BTreeSet::new();
        slots.iter().flatten().all(|entry| {
            let id = &entry.item_id;
            if !(1..=items.stack_limit(id)).contains(&entry.quantity) {
                return false;
            }
            match (entry.instance, items.get(id).and_then(|d| d.durability_max)) {
                (None, None) => true,
                (Some(tool), Some(max)) => {
                    entry.quantity == 1
                        && tool.uuid != [0; 16]
                        && (1..=max).contains(&tool.durability)
                        && seen.insert(tool.uuid)
                }
                _ => false,
            }
        })
    }
}

// InventoryEntry is shared with other messages. Bound its only variable-length
// field here without changing their encoding or requiring a catalog at decode.
mod cargo_slots {
    use super::*;

    type Slots = Option<[Option<InventoryEntry>; CARGO_SLOTS]>;

    pub(super) fn valid_keys(slots: &Slots) -> bool {
        slots
            .iter()
            .flatten()
            .flatten()
            .all(|e| ItemRegistry::valid_saved_id(&e.item_id))
    }

    pub fn serialize<S: serde::Serializer>(slots: &Slots, s: S) -> Result<S::Ok, S::Error> {
        if !valid_keys(slots) {
            return Err(serde::ser::Error::custom("invalid vehicle item key"));
        }
        slots.serialize(s)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Slots, D::Error> {
        let slots = Slots::deserialize(d)?;
        if !valid_keys(&slots) {
            return Err(serde::de::Error::custom("invalid vehicle item key"));
        }
        Ok(slots)
    }
}

/// One-shot intent in an independent survival request stream. The server
/// authenticates the player and generation, deduplicates request_id, checks
/// permissions, raycasts again and commits against the current revisions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleRequest {
    pub player_id: u32,
    pub generation: u32,
    pub request_id: u64,
    pub yaw: f32,
    pub pitch: f32,
    pub action: VehicleAction,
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

impl VehicleRequest {
    /// Wire ranges only. Stale and exhausted revisions and item-specific
    /// limits are checked when recomputing the operation on live facts.
    pub fn valid(&self) -> bool {
        use VehicleAction::*;
        player(self.player_id)
            && self.generation != 0
            && positive(self.request_id)
            && view(self.yaw, self.pitch)
            && match self.action {
                PlaceFrame {
                    ground,
                    source,
                    inventory_revision,
                } => valid_voxel(ground) && carried(source) && inventory_revision <= MAX,
                Inspect { id } | Leave { id } => positive(id),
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

pub const VEHICLE_MESSAGE_BYTES: usize = 128;

/// Private last processed request, including failures. A missing or recovered
/// target can still be identified by ID without claiming a live revision.
/// Close and a failed placement can have neither. Replays leave this unchanged.
/// The owner must match the current life and request before interpreting
/// success and the action-specific target. Never broadcast this row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VehicleResult {
    pub request_id: u64,
    pub success: bool,
    pub id: Option<u64>,
    pub revision: Option<u64>,
    /// Single line, at most VEHICLE_MESSAGE_BYTES UTF-8 bytes.
    #[serde(with = "message")]
    pub message: String,
}

impl VehicleResult {
    pub fn valid(&self) -> bool {
        positive(self.request_id)
            && self.id.is_none_or(positive)
            && self
                .revision
                .is_none_or(|r| self.id.is_some() && positive(r))
            && message::valid(&self.message)
    }
}

mod message {
    use super::*;

    pub(super) fn valid(text: &str) -> bool {
        text.len() <= VEHICLE_MESSAGE_BYTES
            && !text
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    }

    pub fn serialize<S: serde::Serializer>(text: &str, s: S) -> Result<S::Ok, S::Error> {
        if !valid(text) {
            return Err(serde::ser::Error::custom("invalid vehicle message"));
        }
        s.serialize_str(text)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        let text = String::deserialize(d)?;
        if !valid(&text) {
            return Err(serde::de::Error::custom("invalid vehicle message"));
        }
        Ok(text)
    }
}
