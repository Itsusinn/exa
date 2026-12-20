//! One exchange with one survivor. The caller advances and commits the NPC's
//! clock independently, including any default against the original claimant.
//! Accepting a request is a separate action. Neither path here grants practice.

use crate::crafting::{self, Craft, CraftError};
use exa_model::{
    community::{Bundle, Good, Offer, Terms},
    item::{ItemKind, ItemRegistry},
    relief::{self, Deal, Relief, Standing},
};
use exa_protocol::{InventoryEntry, PlayerInventory};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Trade(Offer),
    /// The serial is local to the NPC selected and verified by the caller.
    Deliver {
        serial: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub choice: Choice,
    pub expected_revision: u64,
}

/// Commit all three against the same snapshots or discard the entire result.
#[must_use]
#[derive(Debug, PartialEq)]
pub struct Candidate {
    pub inventory: PlayerInventory,
    pub deal: Deal,
    pub standing: Standing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Relief(relief::Error),
    /// A traded ID is absent or not an ordinary good in this catalog.
    InvalidGood(Good),
    Shortfall {
        required: Bundle,
        available: u32,
    },
    Inventory(CraftError),
}

impl Request {
    /// Display only. A successful preview never authorizes a later commit.
    pub fn preview(
        self,
        now: u64,
        npc: Relief,
        actor: Standing,
        inventory: &PlayerInventory,
        items: &ItemRegistry,
    ) -> Result<Terms, Error> {
        self.apply(now, npc, actor, inventory, items)
            .map(|candidate| candidate.deal.terms)
    }

    /// Recompute on the authority after checking identity, generation, access
    /// and deduplication. Read now, NPC, actor, bag and catalog from the world.
    pub fn apply(
        self,
        now: u64,
        npc: Relief,
        actor: Standing,
        inventory: &PlayerInventory,
        items: &ItemRegistry,
    ) -> Result<Candidate, Error> {
        // Report a replay even if the original delivery already closed the request.
        if inventory.revision != self.expected_revision {
            return Err(Error::Inventory(CraftError::RevisionMismatch));
        }
        let (deal, standing) = match self.choice {
            Choice::Trade(offer) => npc
                .preview_trade(now, offer, actor.reputation)
                .map(|deal| (deal, actor)),
            Choice::Deliver { serial } => npc.preview_delivery(now, serial, actor),
        }
        .map_err(Error::Relief)?;

        let required = deal.terms.player_pays;
        let payment = ordinary(items, required)?;
        let reward = ordinary(items, deal.terms.player_receives)?;
        let inventory = crafting::apply(
            items,
            inventory,
            self.expected_revision,
            Craft {
                materials: std::slice::from_ref(&payment),
                outputs: &[reward],
                ..Craft::default()
            },
        )
        .map_err(|error| match error {
            // Only count after R5 validated every slot and found a shortage.
            CraftError::MissingMaterial => Error::Shortfall {
                required,
                available: inventory
                    .iter()
                    .filter(|entry| entry.stacks_with(&payment))
                    .map(|entry| entry.quantity)
                    .sum(),
            },
            other => Error::Inventory(other),
        })?;
        Ok(Candidate {
            inventory,
            deal,
            standing,
        })
    }
}

fn ordinary(items: &ItemRegistry, bundle: Bundle) -> Result<InventoryEntry, Error> {
    let id = bundle.good.item_id();
    if !items
        .get(id)
        .is_some_and(|definition| matches!(definition.kind, ItemKind::Block(_) | ItemKind::Supply))
    {
        return Err(Error::InvalidGood(bundle.good));
    }
    Ok(InventoryEntry {
        item_id: id.into(),
        quantity: bundle.quantity.get(),
        instance: None,
    })
}

#[cfg(test)]
mod tests;
