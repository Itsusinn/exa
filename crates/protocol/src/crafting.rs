//! Survival login catalog, crafting requests and private player view.

pub use exa_model::{
    progression::{
        Profession, Progression, Skill, EXPERIENCE_THRESHOLDS, MAX_EXPERIENCE, MAX_LEVEL,
    },
    recipe::{
        RecipeDefinition, RecipeOperation, RecipeOutput, RecipePracticeEntry, RecipePracticeTable,
    },
};
use serde::{Deserialize, Serialize};

/// Source rows only. The receiver must validate both sets against this login's ItemCatalog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecipeCatalog {
    pub definitions: Vec<RecipeDefinition>,
    pub practice: Vec<RecipePracticeEntry>,
}

impl From<&RecipePracticeTable> for RecipeCatalog {
    fn from(table: &RecipePracticeTable) -> Self {
        Self {
            definitions: table.recipes().iter().cloned().collect(),
            practice: table.practice_entries().collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftRequest {
    pub player_id: u32,
    pub generation: u32,
    pub request_id: u64,
    pub revision: u64,
    pub action: CraftAction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftAction {
    SelectProfession {
        profession: Profession,
    },
    Start {
        recipe_id: String,
        target_slot: Option<u8>,
    },
    Cancel {
        action_id: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftView {
    pub progression: Progression,
    pub active: Option<CraftActionView>,
    /// Highest processed request in this connection and generation, including rejections.
    pub request_id: u64,
    /// Most recent event, including completion of an earlier request.
    pub result: Option<CraftResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftActionView {
    pub action_id: u64,
    pub recipe_id: String,
    pub target_slot: Option<u8>,
    pub total_ticks: u16,
    pub remaining_ticks: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftResult {
    /// Request producing the event. Passive interruptions and completion refer to the start.
    pub request_id: u64,
    pub status: CraftStatus,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftStatus {
    Success,
    Rejected,
    Interrupted,
}

impl CraftRequest {
    pub fn valid_envelope(&self) -> bool {
        self.generation > 0
            && self.request_id > 0
            && self.request_id <= i64::MAX as u64
            && self.revision <= i64::MAX as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_messagepack_roundtrips_request_and_private_view() {
        let request = CraftRequest {
            player_id: 19,
            generation: 2,
            request_id: i64::MAX as u64,
            revision: 11,
            action: CraftAction::Start {
                recipe_id: "exa:craft_bandage".into(),
                target_slot: None,
            },
        };
        assert!(request.valid_envelope());
        let bytes = rmp_serde::to_vec(&request).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<CraftRequest>(&bytes).unwrap(),
            request
        );
        let view = CraftView {
            progression: Progression::new(2).unwrap(),
            active: Some(CraftActionView {
                action_id: request.request_id,
                recipe_id: "exa:craft_bandage".into(),
                target_slot: None,
                total_ticks: 90,
                remaining_ticks: 1,
            }),
            request_id: request.request_id,
            result: Some(CraftResult {
                request_id: request.request_id,
                status: CraftStatus::Success,
                message: "开始制作。".into(),
            }),
        };
        let bytes = rmp_serde::to_vec(&view).unwrap();
        assert_eq!(rmp_serde::from_slice::<CraftView>(&bytes).unwrap(), view);
    }

    #[test]
    fn compact_actions_and_events_preserve_owner_and_idle_state() {
        let mut view = CraftView {
            progression: Progression::new(1).unwrap(),
            active: None,
            request_id: 0,
            result: None,
        };
        let roundtrip = |v: &CraftView| {
            let bytes = rmp_serde::to_vec(v).unwrap();
            assert_eq!(rmp_serde::from_slice::<CraftView>(&bytes).unwrap(), *v);
        };
        roundtrip(&view);
        view.request_id = 2;
        view.result = Some(CraftResult {
            request_id: 1,
            status: CraftStatus::Interrupted,
            message: "受伤打断制作。".into(),
        });
        roundtrip(&view);
        for action in [
            CraftAction::SelectProfession {
                profession: Profession::Medic,
            },
            CraftAction::Start {
                recipe_id: format!("exa:{}", "a".repeat(60)),
                target_slot: Some(u8::MAX),
            },
            CraftAction::Cancel {
                action_id: i64::MAX as u64,
            },
        ] {
            let bytes = rmp_serde::to_vec(&action).unwrap();
            assert_eq!(
                rmp_serde::from_slice::<CraftAction>(&bytes).unwrap(),
                action
            );
            let message = crate::ClientMessage::Craft(CraftRequest {
                player_id: 7,
                generation: 1,
                request_id: 12,
                revision: 3,
                action,
            });
            let bytes = rmp_serde::to_vec(&message).unwrap();
            assert_eq!(
                rmp_serde::from_slice::<crate::ClientMessage>(&bytes).unwrap(),
                message
            );
        }
    }

    #[test]
    fn request_id_envelope_rejects_zero_and_signed_overflow() {
        let mut request = CraftRequest {
            player_id: 1,
            generation: 1,
            request_id: 0,
            revision: 0,
            action: CraftAction::SelectProfession {
                profession: Profession::Carpenter,
            },
        };
        assert!(!request.valid_envelope());
        request.request_id = i64::MAX as u64;
        assert!(request.valid_envelope());
        request.request_id += 1;
        assert!(!request.valid_envelope());
        request.request_id = 1;
        request.revision = i64::MAX as u64 + 1;
        assert!(!request.valid_envelope());
        request.revision -= 1;
        assert!(request.valid_envelope());
        request.generation = 0;
        assert!(!request.valid_envelope());
    }
}
