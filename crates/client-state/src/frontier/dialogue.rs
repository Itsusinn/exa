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

/// Refresh click targets even when neither request stream has advanced.
#[derive(Debug)]
struct Display {
    inventory_revision: u64,
    driving: bool,
    panel: Option<Panel>,
    page: PageKey,
    next_after: Option<u32>,
}

impl Display {
    fn read(world: &Snapshot3d, scene: &PreparedScene, view: &PrivateSnapshot) -> Self {
        Self {
            inventory_revision: world.inventory.revision,
            driving: scene.driven_by(view.player_id).is_some(),
            panel: match &view.selection {
                Some(Selection::Resident(panel)) => Some(*panel),
                _ => None,
            },
            page: PageKey {
                request_id: view.tracking.request_id,
                after: view.tracking.after,
            },
            next_after: view.tracking.next_after,
        }
    }
}

#[derive(Debug)]
pub struct Dialogue {
    player_id: u32,
    generation: u32,
    display: Display,
    residents: Vec<u32>,
    receipt: Option<Receipt>,
    pending_resident: Option<Request>,
    pending_page: Option<PageRequest>,
}

/// The exclusive borrow prevents sending or adopting another frame between
/// the check and commit. Dropping the candidate has no observable effect.
#[must_use]
pub struct Candidate<'a> {
    current: &'a mut Dialogue,
    display: Display,
    changed_residents: Option<Vec<u32>>,
    effects: Effects,
}

impl Candidate<'_> {
    pub fn adopt(self) -> Effects {
        if let Some((_, receipt)) = &self.effects.resident {
            self.current.receipt = Some(receipt.clone());
            self.current.pending_resident = None;
        }
        if self.effects.page.is_some() {
            self.current.pending_page = None;
        }
        if let Some(ids) = self.changed_residents {
            self.current.residents = ids;
        }
        self.current.display = self.display;
        self.effects
    }
}

fn recipient(
    world: &Snapshot3d,
    scene: &PreparedScene,
    view: &PrivateSnapshot,
) -> Result<(u32, u32), FrameError> {
    let owner = world.survival.as_deref().ok_or(FrameError::Recipient)?;
    if world.hp <= 0
        || owner.life.died_at.is_some()
        || owner.life.generation != view.generation
        || scene.receiver() != view.player_id
    {
        return Err(FrameError::Recipient);
    }
    Ok((view.player_id, view.generation))
}

impl Dialogue {
    /// Initialize once from the first validated frame of this life. Existing
    /// replies seed the counters silently. Do not reinitialize on a bad echo.
    pub fn new(
        world: &Snapshot3d,
        scene: &PreparedScene,
        view: &PrivateSnapshot,
    ) -> Result<Self, FrameError> {
        let (player_id, generation) = recipient(world, scene, view)?;
        Ok(Self {
            player_id,
            generation,
            display: Display::read(world, scene, view),
            residents: scene.rows().residents().iter().map(|r| r.id).collect(),
            receipt: view.receipt.clone(),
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
        if recipient(world, scene, view)? != (self.player_id, self.generation) {
            return Err(FrameError::Recipient);
        }

        let display = Display::read(world, scene, view);
        let resident = self.matching_receipt(view.receipt.as_ref())?;
        let page = self.matching_page(display.page, view)?;

        // Own only changes, after both streams have passed validation.
        let ids = scene.rows().residents().iter().map(|r| r.id);
        let changed_residents = ids
            .clone()
            .ne(self.residents.iter().copied())
            .then(|| ids.collect());
        Ok(Candidate {
            current: self,
            display,
            changed_residents,
            effects: Effects {
                resident: resident.map(|(request, receipt)| (request, receipt.clone())),
                page,
            },
        })
    }

    fn matching_receipt<'a>(
        &self,
        incoming: Option<&'a Receipt>,
    ) -> Result<Option<(Request, &'a Receipt)>, FrameError> {
        // An echo must retain its exact outcome and text. Only matches()
        // correlates a new receipt, independently of the displayed panel.
        if incoming == self.receipt.as_ref() {
            return Ok(None);
        }
        let receipt = incoming.ok_or(FrameError::Receipt)?;
        let request = self
            .pending_resident
            .filter(|r| receipt.matches(r))
            .ok_or(FrameError::Receipt)?;
        Ok(Some((request, receipt)))
    }

    fn matching_page(
        &self,
        page: PageKey,
        view: &PrivateSnapshot,
    ) -> Result<Option<PageRequest>, FrameError> {
        // Total, rows and next_after can all change under an unchanged key.
        if page == self.display.page {
            return Ok(None);
        }
        let request = self
            .pending_page
            .filter(|r| view.echoes(r))
            .ok_or(FrameError::Page)?;
        Ok(Some(request))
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
        if self.display.driving || self.residents.binary_search(&action.id()).is_err() {
            return Err(SubmitError::Unavailable);
        }
        let Some(key) = action.expected_panel() else {
            // View needs no panel. Aim, reach and occlusion belong to the
            // preview and server, not to the published greeting flag.
            return Ok(());
        };
        let panel = self
            .display
            .panel
            .filter(|p| p.key == key)
            .ok_or(SubmitError::Stale)?;
        let current = match action {
            Action::View { .. } | Action::Close { .. } => true,
            Action::Trade {
                expected_inventory_revision,
                ..
            } => expected_inventory_revision == self.display.inventory_revision,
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
                    && expected_inventory_revision == self.display.inventory_revision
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
            source: self.display.page,
            after: None,
        }
    }

    pub fn next_page(&self) -> Option<PageTurn> {
        Some(PageTurn {
            after: Some(self.display.next_after?),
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
            request_id: next_id(self.display.page.request_id)?,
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
