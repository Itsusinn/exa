//! The login catalog belongs to this welcome. A life change only replaces owner state.
use super::*;
use exa_simulation::crafting::RecipeRequest;

#[derive(Default)]
pub(super) enum Catalog {
    #[default]
    Unavailable,
    AwaitRecipes,
    Ready(RecipePracticeTable),
    Invalid(String),
}

impl Client3d {
    pub fn recipe_table(&self) -> Result<&RecipePracticeTable, &str> {
        match &self.recipes {
            Catalog::Ready(table) => Ok(table),
            Catalog::Invalid(error) => Err(error),
            _ => Err("尚未收到本次生存登录的配方表。"),
        }
    }

    pub fn craft_view(&self) -> Option<&CraftView> {
        self.survival.as_ref()?.craft.as_ref()
    }

    pub(super) fn accept_recipes(&mut self, rows: RecipeCatalog) {
        if !matches!(self.recipes, Catalog::AwaitRecipes) || self.survival.is_some() {
            return;
        }
        let Some(items) = &self.item_registry else {
            return;
        };
        self.recipes = match RecipePracticeTable::new(items, rows.definitions, rows.practice) {
            Ok(table) => Catalog::Ready(table),
            Err(error) => Catalog::Invalid(format!("配方表校验失败：{error}")),
        };
    }

    // Only the incoming snapshot may change before the frame is acknowledged.
    pub(super) fn validate_survival(&self, snapshot: &mut Snapshot3d) -> bool {
        let Some(owner) = snapshot.survival.as_deref_mut() else {
            return self.survival.is_none()
                && !matches!(self.calendar, Some((GameMode::Survival, _)));
        };
        let previous_life = self.survival.as_ref().map(|old| old.life);
        if matches!(self.calendar, Some((GameMode::Sandbox, _)))
            || !valid_life(previous_life, owner.life, snapshot.hp)
        {
            return false;
        }

        // A craft view cannot precede the clock or items. Missing or invalid
        // recipes only hide crafting, so ordinary play can continue.
        if owner.craft.is_some() && (self.calendar.is_none() || self.item_registry.is_none()) {
            return false;
        }
        let (Ok(table), Some(items)) = (self.recipe_table(), &self.item_registry) else {
            owner.craft = None;
            return true;
        };
        let generation = owner.life.generation;
        match self.craft_update(owner, &snapshot.inventory) {
            CraftUpdate::Reject => false,
            CraftUpdate::Accept => true,
            CraftUpdate::Preflight(active, progression) => RecipeRequest {
                recipe_id: &active.recipe_id,
                target_slot: active.target_slot,
                expected_revision: snapshot.inventory.revision,
            }
            .preflight_practice(generation, items, table, &snapshot.inventory, progression)
            .is_ok_and(|preview| preview.duration_ticks == active.total_ticks),
        }
    }

    fn craft_update<'a>(
        &self,
        owner: &'a mut SurvivalSnapshot,
        inventory: &PlayerInventory,
    ) -> CraftUpdate<'a> {
        let Some(view) = &mut owner.craft else {
            return CraftUpdate::checked(self.craft_view().is_none());
        };
        let life = owner.life;
        let previous = self
            .craft_view()
            .filter(|old| old.progression.generation() == life.generation);
        if view.progression.generation() != life.generation
            || view.request_id > i64::MAX as u64
            || inventory.revision > i64::MAX as u64
            || previous.is_some_and(|old| old.request_id > view.request_id)
        {
            return CraftUpdate::Reject;
        }
        if life.died_at.is_some() {
            view.active = None;
            view.result = None;
            return CraftUpdate::Accept;
        }
        if let Some(old) = previous {
            if inventory.revision < self.inventory.revision {
                return CraftUpdate::Reject;
            }
            // Only a running action may change the view at the same watermark.
            if old.active.is_none() && old.request_id == view.request_id {
                return CraftUpdate::checked(old == view);
            }
        }
        if !valid_action_and_receipt(view, &owner.needs, inventory.selected) {
            return CraftUpdate::Reject;
        }
        let Some(active) = &view.active else {
            return CraftUpdate::Accept;
        };
        let Some(old) = previous.filter(|old| active.action_id <= old.request_id) else {
            return CraftUpdate::Preflight(active, &view.progression);
        };
        // Hotbar selection may change without invalidating the recipe preview.
        CraftUpdate::checked(
            old.active
                .as_ref()
                .is_some_and(|prior| continues_action(prior, active))
                && old.progression == view.progression
                && self.inventory.revision == inventory.revision
                && self.inventory.slots == inventory.slots,
        )
    }
}

enum CraftUpdate<'a> {
    Reject,
    Accept,
    Preflight(&'a CraftActionView, &'a Progression),
}

impl CraftUpdate<'_> {
    fn checked(valid: bool) -> Self {
        if valid {
            Self::Accept
        } else {
            Self::Reject
        }
    }
}

fn valid_life(previous: Option<CharacterLife>, life: CharacterLife, hp: i32) -> bool {
    if life.generation == 0 || life.died_at.is_some() != (hp <= 0) {
        return false;
    }
    let Some(old) = previous else {
        return true;
    };
    if life.generation == old.generation {
        return old.died_at.is_none() || life == old;
    }
    old.died_at.is_some() && old.generation.checked_add(1) == Some(life.generation)
}

fn valid_action_and_receipt(view: &CraftView, needs: &NeedsView, selected: u8) -> bool {
    let Some(event) = &view.result else {
        return view.request_id == 0 && view.active.is_none();
    };
    if event.request_id == 0 || event.request_id > view.request_id {
        return false;
    }
    let Some(active) = &view.active else {
        // An earlier start can complete or be interrupted after a later rejection.
        return event.status != CraftStatus::Rejected || event.request_id == view.request_id;
    };
    let expected_status = if active.action_id == view.request_id {
        CraftStatus::Success
    } else {
        CraftStatus::Rejected
    };
    needs.rest.is_none()
        && needs.dressing.is_none()
        && usize::from(selected) < HOTBAR_SLOTS
        && (1..=view.request_id).contains(&active.action_id)
        && (1..=active.total_ticks).contains(&active.remaining_ticks)
        && event.request_id == view.request_id
        && event.status == expected_status
}

fn continues_action(prior: &CraftActionView, active: &CraftActionView) -> bool {
    prior.action_id == active.action_id
        && prior.recipe_id == active.recipe_id
        && prior.target_slot == active.target_slot
        && prior.total_ticks == active.total_ticks
        && prior.remaining_ticks >= active.remaining_ticks
}

#[cfg(test)]
mod tests;
