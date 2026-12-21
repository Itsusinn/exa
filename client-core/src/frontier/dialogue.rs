//! Two independent, single-outstanding streams for one connection and living
//! survival character. The caller filters connection, tick and seq and calls
//! FrontierSnapshot::validate_for before supplying the three same-frame inputs.
//! Drop this state and queued UI intents on disconnect, death or life change.
//! Selections and page contents remain owned by the authoritative frame.

use super::PreparedScene;
use exa_protocol::{
    community::{self, Action, Holder, Panel, Phase, Receipt, Request},
    frontier::private::{PageRequest, PrivateSnapshot, Selection},
    Snapshot3d,
};

#[cfg(test)]
mod tests;

const MAX_REQUEST: u64 = i64::MAX as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    Recipient,
    Receipt,
    Page,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SubmitError {
    Pending,
    Exhausted,
    Unavailable,
    Stale,
    Invalid(community::Error),
    Queue(String),
}

/// Capture these fields at the click, including the displayed quote in Action.
/// Never rebuild an old click using the latest selection or inventory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interaction {
    pub player_id: u32,
    pub generation: u32,
    pub action: Action,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageKey {
    request_id: u64,
    after: Option<u32>,
}

/// A button bound to the displayed source page and its exact destination.
/// An initial source (0, None) is valid but is never itself a PageRequest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageTurn {
    player_id: u32,
    generation: u32,
    source: PageKey,
    after: Option<u32>,
}

/// Process only on adoption, independently of the new selection. A resident
/// completion can be a rejection. Read live rows from the adopted frame.
#[derive(Debug, Default, PartialEq)]
pub struct Effects {
    pub resident: Option<(Request, Receipt)>,
    pub page: Option<PageRequest>,
}

#[derive(Debug)]
pub struct Dialogue {
    player_id: u32,
    generation: u32,
    inventory_revision: u64,
    driving: bool,
    residents: Vec<u32>,
    panel: Option<Panel>,
    receipt: Option<Receipt>,
    page: PageKey,
    next_after: Option<u32>,
    pending_resident: Option<Request>,
    pending_page: Option<PageRequest>,
}

/// The exclusive borrow prevents sending or adopting another frame between
/// the check and commit. Dropping the candidate has no observable effect.
#[must_use]
pub struct Candidate<'a> {
    current: &'a mut Dialogue,
    next: Dialogue,
    effects: Effects,
}

impl Candidate<'_> {
    pub fn adopt(self) -> Effects {
        *self.current = self.next;
        self.effects
    }
}

impl Dialogue {
    /// Initialize once from the first validated frame of this life. Existing
    /// replies seed the counters silently. Do not reinitialize on a bad echo.
    pub fn new(
        world: &Snapshot3d,
        scene: &PreparedScene,
        view: &PrivateSnapshot,
    ) -> Result<Self, FrameError> {
        let owner = world.survival.as_deref().ok_or(FrameError::Recipient)?;
        if world.hp <= 0
            || owner.life.died_at.is_some()
            || owner.life.generation != view.generation
            || scene.receiver != view.player_id
        {
            return Err(FrameError::Recipient);
        }
        Ok(Self {
            player_id: view.player_id,
            generation: view.generation,
            inventory_revision: world.inventory.revision,
            driving: scene.driven_by(view.player_id).is_some(),
            residents: scene.rows().residents().iter().map(|r| r.id).collect(),
            panel: match &view.selection {
                Some(Selection::Resident(panel)) => Some(*panel),
                _ => None,
            },
            receipt: view.receipt.clone(),
            page: PageKey {
                request_id: view.tracking.request_id,
                after: view.tracking.after,
            },
            next_after: view.tracking.next_after,
            pending_resident: None,
            pending_page: None,
        })
    }

    /// Check both streams before publishing any part of the new world.
    pub fn prepare(
        &mut self,
        world: &Snapshot3d,
        scene: &PreparedScene,
        view: &PrivateSnapshot,
    ) -> Result<Candidate<'_>, FrameError> {
        let mut next = Self::new(world, scene, view)?;
        if (next.player_id, next.generation) != (self.player_id, self.generation) {
            return Err(FrameError::Recipient);
        }

        let mut effects = Effects::default();
        // A previous receipt must be identical, including its outcome. Only
        // matches() correlates a new one, never the message or current panel.
        if next.receipt == self.receipt {
            next.pending_resident = self.pending_resident;
        } else {
            let receipt = next.receipt.as_ref().ok_or(FrameError::Receipt)?;
            let request = self
                .pending_resident
                .filter(|r| receipt.matches(r))
                .ok_or(FrameError::Receipt)?;
            effects.resident = Some((request, receipt.clone()));
        }

        // Total, rows and next_after can all change under an unchanged key.
        if next.page == self.page {
            next.pending_page = self.pending_page;
        } else {
            let request = self
                .pending_page
                .filter(|r| view.echoes(r))
                .ok_or(FrameError::Page)?;
            effects.page = Some(request);
        }
        Ok(Candidate {
            current: self,
            next,
            effects,
        })
    }

    pub fn pending_resident(&self) -> Option<Request> {
        self.pending_resident
    }

    pub fn pending_page(&self) -> Option<PageRequest> {
        self.pending_page
    }

    pub fn submit(
        &mut self,
        click: Interaction,
        send: impl FnOnce(Request) -> Result<(), String>,
    ) -> Result<Request, SubmitError> {
        if self.pending_resident.is_some() {
            return Err(SubmitError::Pending);
        }
        if (click.player_id, click.generation) != (self.player_id, self.generation) {
            return Err(SubmitError::Stale);
        }
        let request = Request {
            player_id: click.player_id,
            generation: click.generation,
            request_id: next_id(self.receipt.as_ref().map_or(0, |r| r.request_id))?,
            action: click.action,
            yaw: click.yaw,
            pitch: click.pitch,
        };
        request.validate().map_err(SubmitError::Invalid)?;
        self.check_action(click.action)?;
        send(request).map_err(SubmitError::Queue)?;
        self.pending_resident = Some(request);
        Ok(request)
    }

    fn check_action(&self, action: Action) -> Result<(), SubmitError> {
        if self.driving || self.residents.binary_search(&action.id()).is_err() {
            return Err(SubmitError::Unavailable);
        }
        let Some(key) = action.expected_panel() else {
            // View needs no panel. Aim, reach and occlusion belong to the
            // preview and server, not to the published greeting flag.
            return Ok(());
        };
        let panel = self
            .panel
            .filter(|p| p.key == key)
            .ok_or(SubmitError::Stale)?;
        let current = match action {
            Action::View { .. } | Action::Close { .. } => true,
            Action::Trade {
                expected_inventory_revision,
                ..
            } => expected_inventory_revision == self.inventory_revision,
            Action::Accept { serial, .. } => {
                serial == panel.serial
                    && matches!(
                        panel.phase,
                        Phase::Active {
                            holder: Holder::Posted,
                            ..
                        }
                    )
            }
            Action::Deliver {
                serial,
                expected_inventory_revision,
                ..
            } => {
                serial == panel.serial
                    && expected_inventory_revision == self.inventory_revision
                    && matches!(
                        panel.phase,
                        Phase::Active {
                            holder: Holder::Mine { .. },
                            ..
                        }
                    )
            }
        };
        current.then_some(()).ok_or(SubmitError::Stale)
    }

    pub fn first_page(&self) -> PageTurn {
        PageTurn {
            player_id: self.player_id,
            generation: self.generation,
            source: self.page,
            after: None,
        }
    }

    pub fn next_page(&self) -> Option<PageTurn> {
        Some(PageTurn {
            after: Some(self.next_after?),
            ..self.first_page()
        })
    }

    pub fn submit_page(
        &mut self,
        turn: PageTurn,
        send: impl FnOnce(PageRequest) -> Result<(), String>,
    ) -> Result<PageRequest, SubmitError> {
        if self.pending_page.is_some() {
            return Err(SubmitError::Pending);
        }
        if turn != self.first_page() && Some(turn) != self.next_page() {
            return Err(SubmitError::Stale);
        }
        let request = PageRequest {
            player_id: turn.player_id,
            generation: turn.generation,
            request_id: next_id(self.page.request_id)?,
            after: turn.after,
        };
        request
            .validate_for(self.player_id, self.generation)
            .map_err(|_| SubmitError::Stale)?;
        send(request).map_err(SubmitError::Queue)?;
        self.pending_page = Some(request);
        Ok(request)
    }
}

// While a request is pending it owns the next number. No new number can
// be issued until its echo becomes the last confirmed watermark.
fn next_id(last: u64) -> Result<u64, SubmitError> {
    if last >= MAX_REQUEST {
        return Err(SubmitError::Exhausted);
    }
    Ok(last + 1)
}
