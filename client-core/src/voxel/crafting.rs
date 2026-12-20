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

    // Validate before acknowledging inputs or replacing any part of the world.
    // Missing recipes still allow ordinary play, including anonymous fixtures.
    pub(super) fn validate_survival(&self, snapshot: &mut Snapshot3d) -> bool {
        let Some(owner) = snapshot.survival.as_deref_mut() else {
            return self.survival.is_none()
                && !matches!(self.calendar, Some((GameMode::Survival, _)));
        };
        let life = owner.life;
        let dead = life.died_at.is_some();
        if matches!(self.calendar, Some((GameMode::Sandbox, _)))
            || (owner.craft.is_some() && (self.calendar.is_none() || self.item_registry.is_none()))
            || life.generation == 0
            || dead != (snapshot.hp <= 0)
        {
            return false;
        }
        if let Some(old) = &self.survival {
            if life.generation != old.life.generation {
                if old.life.died_at.is_none()
                    || old.life.generation.checked_add(1) != Some(life.generation)
                {
                    return false;
                }
            } else if old.life.died_at.is_some() && life != old.life {
                return false;
            }
        }
        let (Ok(table), Some(items)) = (self.recipe_table(), &self.item_registry) else {
            owner.craft = None;
            return true;
        };
        let Some(view) = &mut owner.craft else {
            return self.craft_view().is_none();
        };
        if view.progression.generation() != life.generation
            || view.request_id > i64::MAX as u64
            || snapshot.inventory.revision > i64::MAX as u64
        {
            return false;
        }
        let previous = self
            .craft_view()
            .filter(|v| v.progression.generation() == life.generation);
        if previous.is_some_and(|p| p.request_id > view.request_id) {
            return false;
        }
        if dead {
            view.active = None;
            view.result = None;
            return true;
        }
        if let Some(old) = previous {
            if snapshot.inventory.revision < self.inventory.revision {
                return false;
            }
            // Once idle, this life cannot acquire a different event, progression or
            // action without another request. A running action can still finish.
            if old.active.is_none() && old.request_id == view.request_id {
                return old == view;
            }
        }
        let Some(event) = &view.result else {
            return view.request_id == 0 && view.active.is_none();
        };
        if event.request_id == 0 || event.request_id > view.request_id {
            return false;
        }
        let Some(active) = &view.active else {
            // Completion or interruption can belong to a start older than the last rejection.
            return event.status != CraftStatus::Rejected || event.request_id == view.request_id;
        };
        let expected_status = if active.action_id == view.request_id {
            CraftStatus::Success
        } else {
            CraftStatus::Rejected
        };
        if owner.needs.rest.is_some()
            || owner.needs.dressing.is_some()
            || usize::from(snapshot.inventory.selected) >= HOTBAR_SLOTS
            || active.action_id == 0
            || active.action_id > view.request_id
            || !(1..=active.total_ticks).contains(&active.remaining_ticks)
            || event.request_id != view.request_id
            || event.status != expected_status
        {
            return false;
        }
        if let Some(old) = previous.filter(|old| active.action_id <= old.request_id) {
            // Same action, even when both the input ack and request watermark are unchanged.
            // Reuse the preflight only while all of its inputs still match.
            return old.active.as_ref().is_some_and(|a| {
                a.action_id == active.action_id
                    && a.recipe_id == active.recipe_id
                    && a.target_slot == active.target_slot
                    && a.total_ticks == active.total_ticks
                    && a.remaining_ticks >= active.remaining_ticks
                    && old.progression == view.progression
                    && self.inventory.revision == snapshot.inventory.revision
                    && self.inventory.slots == snapshot.inventory.slots
            });
        }
        RecipeRequest {
            recipe_id: &active.recipe_id,
            target_slot: active.target_slot,
            expected_revision: snapshot.inventory.revision,
        }
        .preflight_practice(
            life.generation,
            items,
            table,
            &snapshot.inventory,
            &view.progression,
        )
        .is_ok_and(|preview| preview.duration_ticks == active.total_ticks)
    }
}
