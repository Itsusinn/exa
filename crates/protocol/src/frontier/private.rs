//! Recipient-only records for a connected, living survival character.
//!
//! The enclosing frame must establish the connection, mode and life, validate
//! its public scene, then call PrivateSnapshot::validate_for on both ends.
//! Revoke selections on access loss. Drop the entire private stream on death,
//! generation change or disconnect. No cursor or preview grants access.

use super::PublicScene;
use crate::{
    community::{Panel, Receipt, Scores, Tracking},
    vehicle::{VehicleCargo, VehicleResult},
    ItemRegistry, ITEM_STACK_LIMIT,
};
use exa_model::population::ResidentId;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;
mod wire;

/// Keep in sync with Roster::tracking_page(..., None) and MAX_ENTITIES.
pub const TRACKING_PAGE_SIZE: usize = 16;
pub const MAX_TRACKING_TOTAL: u32 = 10_000;
const MAX: u64 = i64::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Recipient,
    Request,
    Clock,
    Scores,
    Page,
    Tracking,
    Panel,
    Cargo,
    Receipt,
    VehicleResult,
    Driving,
    ResidentMismatch,
}

fn recipient(player_id: u32, generation: u32) -> Result<(), Error> {
    if !(1..=i32::MAX as u32).contains(&player_id) || generation == 0 {
        return Err(Error::Recipient);
    }
    Ok(())
}

/// Independent monotonic request stream per connection and life. None resets
/// to the first page. Every u32 is an exclusive bound, even a removed ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub player_id: u32,
    pub generation: u32,
    pub request_id: u64,
    pub after: Option<u32>,
}

impl PageRequest {
    pub fn validate(&self) -> Result<(), Error> {
        recipient(self.player_id, self.generation)?;
        if !(1..=MAX).contains(&self.request_id) {
            return Err(Error::Request);
        }
        Ok(())
    }

    /// Check before advancing the connection's page watermark.
    pub fn validate_for(&self, player_id: u32, generation: u32) -> Result<(), Error> {
        self.validate()?;
        if (self.player_id, self.generation) != (player_id, generation) {
            return Err(Error::Recipient);
        }
        Ok(())
    }
}

/// A live read, including all outstanding claims at or before the cursor in
/// total. Encoded only as part of the snapshot, even when rows is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackingPage {
    /// Zero and no cursor until the first request.
    pub request_id: u64,
    pub after: Option<u32>,
    pub total: u32,
    pub rows: Vec<Tracking>,
    pub next_after: Option<u32>,
}

impl TrackingPage {
    fn validate(&self, generation: u32, tick: u64) -> Result<(), Error> {
        if self.request_id > MAX || (self.request_id == 0 && self.after.is_some()) {
            return Err(Error::Request);
        }
        if self.total > MAX_TRACKING_TOTAL || self.rows.len() > TRACKING_PAGE_SIZE {
            return Err(Error::Page);
        }
        let mut lower = self.after.unwrap_or_default();
        for row in &self.rows {
            if row.id <= lower {
                return Err(Error::Page);
            }
            if row.generation != generation || row.tick != tick || row.validate().is_err() {
                return Err(Error::Tracking);
            }
            lower = row.id;
        }
        if let Some(next) = self.next_after {
            if self.rows.len() != TRACKING_PAGE_SIZE || next != lower {
                return Err(Error::Page);
            }
        }
        Ok(())
    }

    // The cursor need not have existed. Count *possible* keys, never assume
    // how many claims precede it. Both resident prefixes cover 24 home bits.
    // A visible panel is one extra fact about the omitted ranges.
    fn check_total(&self, panel: Option<(u32, bool)>) -> Result<(), Error> {
        let after = self.after.unwrap_or_default();
        let mut before = after
            .min(ResidentId::LAST)
            .saturating_sub(ResidentId::FIRST - 1);
        let mut beyond = self.next_after.map_or(0, |id| ResidentId::LAST - id);
        let mut minimum = u32::from(self.next_after.is_some());
        if let Some((id, mine)) = panel {
            if id <= after {
                if mine {
                    minimum += 1;
                } else {
                    before -= 1;
                }
            } else if self.next_after.is_some_and(|last| id > last) {
                if !mine {
                    beyond -= 1;
                }
            } else if mine != self.rows.iter().any(|row| row.id == id) {
                return Err(Error::Panel);
            }
        }
        let count = self.rows.len() as u32;
        if (self.next_after.is_some() && beyond == 0)
            || !(count + minimum..=count + before + beyond).contains(&self.total)
        {
            return Err(Error::Page);
        }
        Ok(())
    }
}

/// No selection differs from a selected vehicle without an installed box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Selection {
    Resident(Panel),
    Vehicle(Box<VehicleCargo>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrivateSnapshot {
    pub player_id: u32,
    pub generation: u32,
    pub elapsed_ticks: u64,
    pub scores: Scores,
    pub tracking: TrackingPage,
    pub selection: Option<Selection>,
    pub receipt: Option<Receipt>,
    /// VehicleResult has no owner field. Source it ONLY from this connection
    /// and generation. Neither receipt depends on a current selection, target,
    /// revision, or the other stream's request number.
    pub vehicle_result: Option<VehicleResult>,
}

impl PrivateSnapshot {
    /// Correlate a validated snapshot with a pending page request after
    /// checking the connection and frame. An initial page acknowledges none.
    pub fn echoes(&self, request: &PageRequest) -> bool {
        request.request_id != 0
            && self.player_id == request.player_id
            && self.generation == request.generation
            && self.tracking.request_id == request.request_id
            && self.tracking.after == request.after
    }

    /// Check everything available without a scene, login catalog or session.
    pub fn validate(&self) -> Result<(), Error> {
        recipient(self.player_id, self.generation)?;
        if self.elapsed_ticks > MAX {
            return Err(Error::Clock);
        }
        if self.scores.generation != self.generation || self.scores.validate().is_err() {
            return Err(Error::Scores);
        }
        self.tracking
            .validate(self.generation, self.elapsed_ticks)?;
        let panel = match &self.selection {
            Some(Selection::Resident(panel)) => Some((panel.key.id, self.check_panel(panel)?)),
            Some(Selection::Vehicle(cargo)) => {
                check_cargo(cargo)?;
                None
            }
            None => None,
        };
        self.tracking.check_total(panel)?;
        if self.receipt.as_ref().is_some_and(|r| {
            r.player_id != self.player_id
                || r.generation != self.generation
                || r.validate().is_err()
        }) {
            return Err(Error::Receipt);
        }
        if self.vehicle_result.as_ref().is_some_and(|r| !r.valid()) {
            return Err(Error::VehicleResult);
        }
        Ok(())
    }

    fn check_panel(&self, panel: &Panel) -> Result<bool, Error> {
        if panel.scores != self.scores || panel.tick != self.elapsed_ticks {
            return Err(Error::Panel);
        }
        let (ledger, me) = panel
            .preview_at(self.elapsed_ticks)
            .map_err(|_| Error::Panel)?;
        if let Some(row) = self.tracking.rows.iter().find(|r| r.id == panel.key.id) {
            // Reconstruct through the domain projection, including ownership,
            // serial, quantity and deadline. Position is checked in validate_for.
            let expected = Tracking::from_ledger(panel.key.id, row.position, ledger, me.owner)
                .map_err(|_| Error::Panel)?;
            if *row != expected {
                return Err(Error::Panel);
            }
            return Ok(true);
        }
        Ok(ledger
            .request()
            .and_then(|r| r.claim)
            .is_some_and(|c| c.owner == me.owner))
    }

    // Packet consistency only. validate_for must independently bind this
    // player ID to the connection before the selection can be used.
    pub(super) fn check_driver_selection(
        &self,
        scene: &PublicScene,
    ) -> Result<Option<&Selection>, Error> {
        let Some(selection) = &self.selection else {
            return Ok(None);
        };
        if scene
            .vehicles()
            .iter()
            .any(|v| v.driver.is_some_and(|d| d.player_id == self.player_id))
        {
            return Err(Error::Driving);
        }
        Ok(Some(selection))
    }

    /// Use independent recipient and calendar values, never this packet's
    /// own fields. PublicScene::validate_for and access checks are external.
    pub fn validate_for(
        &self,
        player_id: u32,
        generation: u32,
        elapsed_ticks: u64,
        scene: &PublicScene,
        items: &ItemRegistry,
    ) -> Result<(), Error> {
        if (self.player_id, self.generation) != (player_id, generation) {
            return Err(Error::Recipient);
        }
        if self.elapsed_ticks != elapsed_ticks {
            return Err(Error::Clock);
        }
        self.validate()?;
        for row in &self.tracking.rows {
            if scene
                .resident(row.id)
                .is_some_and(|r| r.position != row.position || r.faction != row.faction)
            {
                return Err(Error::ResidentMismatch);
            }
        }
        let Some(selection) = self.check_driver_selection(scene)? else {
            return Ok(());
        };
        match selection {
            Selection::Resident(panel) => {
                if scene
                    .resident(panel.key.id)
                    .is_none_or(|r| r.faction != panel.faction)
                {
                    return Err(Error::ResidentMismatch);
                }
            }
            Selection::Vehicle(cargo) => {
                let vehicle = scene.vehicle(cargo.target.id).ok_or(Error::Cargo)?;
                if vehicle.driver.is_some()
                    || vehicle.speed_mm_s != 0
                    || !cargo.valid_for(vehicle, items)
                {
                    return Err(Error::Cargo);
                }
            }
        }
        Ok(())
    }
}

// Catalog-independent bounds only. The same-frame check also enforces the
// actual installed box, per-item stack limits and tool definitions.
fn check_cargo(cargo: &VehicleCargo) -> Result<(), Error> {
    if !(1..=MAX).contains(&cargo.target.id) || !(1..=MAX).contains(&cargo.target.revision) {
        return Err(Error::Cargo);
    }
    let Some(slots) = &cargo.slots else {
        return Ok(());
    };
    for (index, slot) in slots.iter().enumerate() {
        let Some(entry) = slot else { continue };
        if !ItemRegistry::valid_saved_id(&entry.item_id)
            || !(1..=ITEM_STACK_LIMIT).contains(&entry.quantity)
        {
            return Err(Error::Cargo);
        }
        if let Some(tool) = entry.instance {
            if entry.quantity != 1
                || tool.uuid == [0; 16]
                || tool.durability == 0
                || slots[..index]
                    .iter()
                    .flatten()
                    .any(|e| e.instance.is_some_and(|t| t.uuid == tool.uuid))
            {
                return Err(Error::Cargo);
            }
        }
    }
    Ok(())
}
