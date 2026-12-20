//! Shared recipe practice preflight and candidate settlement.
//!
//! Preflight metadata is descriptive only. Settlement takes the original
//! request and authoritative live inputs again, then delegates inventory
//! changes to `RecipeRequest`.

use super::{CraftError, RecipeRequest};
use exa_model::{
    progression::{Progression, Skill},
    recipe::{RecipeOperation, RecipeOutput, RecipePracticeTable},
};
use exa_protocol::{ItemRegistry, PlayerInventory};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PracticeError {
    InvalidGeneration,
    GenerationMismatch {
        expected: u32,
        actual: u32,
    },
    UnknownRecipe,
    SkillLocked {
        skill: Skill,
        required_level: u8,
        current_level: u8,
    },
    InvalidPracticeRule,
    Craft(CraftError),
}

impl From<CraftError> for PracticeError {
    fn from(error: CraftError) -> Self {
        if error == CraftError::UnknownRecipe {
            Self::UnknownRecipe
        } else {
            Self::Craft(error)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PracticePreview {
    pub skill: Skill,
    pub required_level: u8,
    pub current_level: u8,
    pub duration_ticks: u16,
    pub success_experience: u8,
    /// Number of UUIDs required, supplied in recipe output order at settlement.
    pub new_tool_uuid_count: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PracticeCandidate {
    pub inventory: PlayerInventory,
    pub progression: Progression,
}

impl RecipeRequest<'_> {
    /// Validate current generation, skill gate, and the ordinary recipe preview.
    /// `items` must be the registry used to validate `table`. This does not
    /// allocate item identities, award experience, or mutate input.
    pub fn preflight_practice(
        self,
        expected_generation: u32,
        items: &ItemRegistry,
        table: &RecipePracticeTable,
        inventory: &PlayerInventory,
        progression: &Progression,
    ) -> Result<PracticePreview, PracticeError> {
        check_generation(expected_generation, progression)?;
        let (definition, rule) = table
            .get(self.recipe_id)
            .ok_or(PracticeError::UnknownRecipe)?;
        self.preview(items, table.recipes(), inventory)?;
        let current_level = progression.level(rule.skill());
        if !rule.is_unlocked(progression) {
            return Err(PracticeError::SkillLocked {
                skill: rule.skill(),
                required_level: rule.minimum_level(),
                current_level,
            });
        }
        let new_tool_uuid_count = match &definition.operation {
            RecipeOperation::Craft { outputs } | RecipeOperation::Dismantle { outputs, .. } => {
                outputs
                    .iter()
                    .filter(|output| matches!(output, RecipeOutput::NewTool { .. }))
                    .count()
            }
            RecipeOperation::Repair { .. } => 0,
        };
        Ok(PracticePreview {
            skill: rule.skill(),
            required_level: rule.minimum_level(),
            current_level,
            duration_ticks: rule.duration_ticks(progression),
            success_experience: rule.success_experience(),
            new_tool_uuid_count,
        })
    }

    /// Re-run preflight against live inputs and return uncommitted candidates.
    /// UUIDs must contain one world-unique identity per new tool in output order.
    pub fn settle_practice(
        self,
        expected_generation: u32,
        items: &ItemRegistry,
        table: &RecipePracticeTable,
        inventory: &PlayerInventory,
        progression: &Progression,
        new_tool_uuids: &[[u8; 16]],
    ) -> Result<PracticeCandidate, PracticeError> {
        let preview =
            self.preflight_practice(expected_generation, items, table, inventory, progression)?;
        let next_inventory = self.apply(items, table.recipes(), inventory, new_tool_uuids)?;
        let mut next_progression = progression.clone();
        if !next_progression.practice(preview.skill, preview.success_experience) {
            return Err(PracticeError::InvalidPracticeRule);
        }
        Ok(PracticeCandidate {
            inventory: next_inventory,
            progression: next_progression,
        })
    }
}

fn check_generation(
    expected_generation: u32,
    progression: &Progression,
) -> Result<(), PracticeError> {
    if expected_generation == 0 {
        return Err(PracticeError::InvalidGeneration);
    }
    if progression.generation() != expected_generation {
        return Err(PracticeError::GenerationMismatch {
            expected: expected_generation,
            actual: progression.generation(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting::tests::{stack, REGISTRY};
    use exa_model::{
        progression::{PracticeRule, Skill},
        recipe::{
            ItemAmount, RecipeDefinition, RecipeOperation, RecipeOutput, RecipePracticeEntry,
        },
    };
    use exa_protocol::{PlayerInventory, CROWBAR};

    const WOOD: &str = "exa:wood";

    fn table() -> RecipePracticeTable {
        let amount = |item_id: &str, quantity| ItemAmount {
            item_id: item_id.into(),
            quantity,
        };
        let definitions = vec![
            RecipeDefinition {
                id: "exa:make_plank".into(),
                materials: vec![amount(WOOD, 2)],
                tools: vec![],
                operation: RecipeOperation::Craft {
                    outputs: vec![RecipeOutput::Ordinary(amount(WOOD, 1))],
                },
            },
            RecipeDefinition {
                id: "exa:make_tools".into(),
                materials: vec![amount(WOOD, 1)],
                tools: vec![],
                operation: RecipeOperation::Craft {
                    outputs: vec![
                        RecipeOutput::NewTool {
                            item_id: CROWBAR.into(),
                        },
                        RecipeOutput::Ordinary(amount(WOOD, 1)),
                        RecipeOutput::NewTool {
                            item_id: CROWBAR.into(),
                        },
                    ],
                },
            },
        ];
        let entries = ["exa:make_plank", "exa:make_tools"]
            .into_iter()
            .map(|recipe_id| RecipePracticeEntry {
                recipe_id: recipe_id.into(),
                rule: PracticeRule::new(Skill::Carpentry, 1, 11, 2).unwrap(),
            })
            .collect();
        RecipePracticeTable::new(&REGISTRY, definitions, entries).unwrap()
    }

    fn bag(id: &str, quantity: u32) -> PlayerInventory {
        let mut inventory = PlayerInventory::default();
        inventory.slots[0] = Some(stack(id, quantity));
        inventory
    }

    fn recipe_request(
        recipe_id: &'static str,
        inventory: &PlayerInventory,
    ) -> RecipeRequest<'static> {
        RecipeRequest {
            recipe_id,
            expected_revision: inventory.revision,
            target_slot: None,
        }
    }

    #[test]
    fn preflight_and_settlement_share_recipe_rules_and_award_once() {
        let table = table();
        let inventory = bag(WOOD, 2);
        let original_inventory = inventory.clone();
        let mut progress = Progression::new(4).unwrap();
        let original_progress = progress.clone();
        let request = recipe_request("exa:make_plank", &inventory);
        assert_eq!(
            request.preflight_practice(4, &REGISTRY, &table, &inventory, &progress),
            Err(PracticeError::SkillLocked {
                skill: Skill::Carpentry,
                required_level: 1,
                current_level: 0,
            })
        );
        assert_eq!(inventory, original_inventory);
        assert_eq!(progress, original_progress);

        assert!(progress.practice(Skill::Carpentry, 10));
        let request = recipe_request("exa:make_plank", &inventory);
        let preview = request
            .preflight_practice(4, &REGISTRY, &table, &inventory, &progress)
            .unwrap();
        assert_eq!(preview.duration_ticks, 10);
        assert_eq!(preview.success_experience, 2);
        assert_eq!(preview.new_tool_uuid_count, 0);
        let candidate = request
            .settle_practice(4, &REGISTRY, &table, &inventory, &progress, &[])
            .unwrap();
        assert_eq!(candidate.inventory.revision, inventory.revision + 1);
        assert_eq!(candidate.inventory.slots[0].as_ref().unwrap().quantity, 1);
        assert_eq!(candidate.progression.experience(Skill::Carpentry), 12);
        assert_eq!(inventory, original_inventory);
        assert_eq!(progress.experience(Skill::Carpentry), 10);
    }

    #[test]
    fn generation_and_craft_errors_are_preserved_without_mutation() {
        let table = table();
        let inventory = bag(WOOD, 1);
        let progress = Progression::new(7).unwrap();
        let request = recipe_request("exa:make_plank", &inventory);
        assert_eq!(
            request.preflight_practice(0, &REGISTRY, &table, &inventory, &progress),
            Err(PracticeError::InvalidGeneration)
        );
        assert_eq!(
            request.preflight_practice(6, &REGISTRY, &table, &inventory, &progress),
            Err(PracticeError::GenerationMismatch {
                expected: 6,
                actual: 7,
            })
        );
        assert_eq!(
            request
                .settle_practice(6, &REGISTRY, &table, &inventory, &progress, &[])
                .unwrap_err(),
            PracticeError::GenerationMismatch {
                expected: 6,
                actual: 7,
            }
        );
        assert_eq!(
            recipe_request("exa:unknown", &inventory)
                .preflight_practice(7, &REGISTRY, &table, &inventory, &progress),
            Err(PracticeError::UnknownRecipe)
        );

        let mut unlocked = progress.clone();
        assert!(unlocked.practice(Skill::Carpentry, 10));
        let request = recipe_request("exa:make_plank", &inventory);
        let stale = RecipeRequest {
            expected_revision: inventory.revision + 1,
            ..request
        };
        assert_eq!(
            stale.preflight_practice(7, &REGISTRY, &table, &inventory, &unlocked),
            Err(PracticeError::Craft(CraftError::RevisionMismatch))
        );
        assert_eq!(
            stale
                .settle_practice(7, &REGISTRY, &table, &inventory, &unlocked, &[])
                .unwrap_err(),
            PracticeError::Craft(CraftError::RevisionMismatch)
        );
        assert_eq!(
            request
                .preflight_practice(7, &REGISTRY, &table, &inventory, &unlocked)
                .unwrap_err(),
            PracticeError::Craft(CraftError::MissingMaterial)
        );
        assert_eq!(
            request
                .settle_practice(7, &REGISTRY, &table, &inventory, &unlocked, &[])
                .unwrap_err(),
            PracticeError::Craft(CraftError::MissingMaterial)
        );
        assert_eq!(inventory.slots[0].as_ref().unwrap().quantity, 1);
        assert_eq!(unlocked.experience(Skill::Carpentry), 10);
    }

    #[test]
    fn new_tool_uuid_count_order_conflicts_and_experience_cap_are_checked() {
        let table = table();
        let inventory = bag(WOOD, 1);
        let mut progress = Progression::new(2).unwrap();
        assert!(progress.practice(Skill::Carpentry, 59));
        let request = recipe_request("exa:make_tools", &inventory);
        let preview = request
            .preflight_practice(2, &REGISTRY, &table, &inventory, &progress)
            .unwrap();
        assert_eq!(preview.new_tool_uuid_count, 2);
        assert_eq!(preview.duration_ticks, 9);
        assert_eq!(
            request.settle_practice(
                2,
                &REGISTRY,
                &table,
                &inventory,
                &progress,
                &[[1; 16], [2; 16], [3; 16]],
            ),
            Err(PracticeError::Craft(CraftError::InvalidInstance))
        );
        assert_eq!(
            request.settle_practice(2, &REGISTRY, &table, &inventory, &progress, &[[1; 16]]),
            Err(PracticeError::Craft(CraftError::InvalidInstance))
        );
        assert_eq!(
            request.settle_practice(
                2,
                &REGISTRY,
                &table,
                &inventory,
                &progress,
                &[[1; 16], [1; 16]],
            ),
            Err(PracticeError::Craft(CraftError::DuplicateUuid))
        );
        let candidate = request
            .settle_practice(
                2,
                &REGISTRY,
                &table,
                &inventory,
                &progress,
                &[[1; 16], [2; 16]],
            )
            .unwrap();
        assert_eq!(candidate.progression.experience(Skill::Carpentry), 60);
        assert_eq!(inventory.slots[0].as_ref().unwrap().quantity, 1);
        let tools = candidate
            .inventory
            .iter()
            .filter(|entry| entry.item_id == CROWBAR)
            .collect::<Vec<_>>();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].instance.unwrap().uuid, [1; 16]);
        assert_eq!(tools[1].instance.unwrap().uuid, [2; 16]);

        let mut occupied = bag(WOOD, 1);
        occupied.slots[1] = Some(exa_protocol::InventoryEntry {
            item_id: CROWBAR.into(),
            quantity: 1,
            instance: Some(exa_protocol::ItemInstance {
                uuid: [9; 16],
                durability: 60,
            }),
        });
        let occupied_request = recipe_request("exa:make_tools", &occupied);
        assert_eq!(
            occupied_request.settle_practice(
                2,
                &REGISTRY,
                &table,
                &occupied,
                &progress,
                &[[9; 16], [10; 16]],
            ),
            Err(PracticeError::Craft(CraftError::DuplicateUuid))
        );
    }
}
