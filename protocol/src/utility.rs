//! Protocol 35. One request stream per current session and survival character generation.
use crate::EquipmentKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct UtilityRequest {
    pub player_id: u32,
    /// Must also match the outer Equipment generation.
    pub generation: u32,
    pub request_id: u64,
    pub id: u64,
    /// Device control revision, independent of continuous production.
    pub revision: u64,
    pub yaw: f32,
    pub pitch: f32,
    pub action: UtilityAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum UtilityAction {
    SetEnabled {
        enabled: bool,
    },
    LoadFuel {
        slot: u8,
        expected_inventory_revision: u64,
    },
    CollectWater {
        servings: u32,
        expected_inventory_revision: u64,
    },
    /// Compare the confirmed balance exactly. Never sets a balance.
    DiscardFuel {
        expected_millijoules: u64,
    },
    /// Exact snapshot values, never a requested drain quantity or ledger delta.
    DrainWater {
        expected_moles: f64,
        expected_internal_energy_j: f64,
    },
}

impl UtilityAction {
    pub fn supports(self, kind: EquipmentKind) -> bool {
        use EquipmentKind::*;
        match self {
            Self::SetEnabled { .. } => matches!(kind, Generator | WaterIntake | WaterPurifier),
            Self::LoadFuel { .. } | Self::DiscardFuel { .. } => kind == Generator,
            Self::CollectWater { .. } => kind == WaterPurifier,
            Self::DrainWater { .. } => kind == Tank,
        }
    }
}

pub const UTILITY_MESSAGE_BYTES: usize = 128;

/// Last processed request, including failures. Replays leave this unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UtilityResult {
    pub request_id: u64,
    /// Zero only for a rejected out-of-range device ID.
    pub id: u64,
    pub success: bool,
    #[serde(deserialize_with = "bounded_message")]
    pub message: String,
}

fn bounded_message<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let message = String::deserialize(d)?;
    if message.len() > UTILITY_MESSAGE_BYTES {
        return Err(serde::de::Error::custom("oversized utility message"));
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientMessage, EquipmentCommand, SurvivalSnapshot};

    #[test]
    fn utility_requests_are_small_and_preserve_exact_confirmation() {
        let max = i64::MAX as u64;
        for action in [
            UtilityAction::SetEnabled { enabled: true },
            UtilityAction::LoadFuel {
                slot: u8::MAX,
                expected_inventory_revision: max,
            },
            UtilityAction::CollectWater {
                servings: u32::MAX,
                expected_inventory_revision: max,
            },
            UtilityAction::DiscardFuel {
                expected_millijoules: u64::MAX,
            },
            UtilityAction::DrainWater {
                expected_moles: 2.0_f64.next_up(),
                expected_internal_energy_j: 1234.0_f64.next_down(),
            },
        ] {
            let message = ClientMessage::Equipment(
                u32::MAX,
                EquipmentCommand::Utility(UtilityRequest {
                    player_id: i32::MAX as u32,
                    generation: u32::MAX,
                    request_id: max,
                    id: max,
                    revision: max,
                    yaw: 1.234,
                    pitch: -0.34,
                    action,
                }),
            );
            let bytes = rmp_serde::to_vec(&message).unwrap();
            assert!(bytes.len() <= 128, "{}", bytes.len());
            assert_eq!(
                rmp_serde::from_slice::<ClientMessage>(&bytes).unwrap(),
                message
            );
        }
    }

    #[test]
    fn private_utility_result_is_bounded() {
        let mut snapshot = SurvivalSnapshot {
            craft: None,
            death_cause: None,
            life: Default::default(),
            needs: Default::default(),
            remains: vec![],
            utility: Some(UtilityResult {
                request_id: i64::MAX as u64,
                id: i64::MAX as u64,
                success: false,
                message: "a".repeat(UTILITY_MESSAGE_BYTES),
            }),
        };
        let bytes = rmp_serde::to_vec(&snapshot).unwrap();
        assert!(bytes.len() < 512);
        assert_eq!(
            rmp_serde::from_slice::<SurvivalSnapshot>(&bytes).unwrap(),
            snapshot
        );
        snapshot.utility.as_mut().unwrap().message.push('!');
        assert!(
            rmp_serde::from_slice::<SurvivalSnapshot>(&rmp_serde::to_vec(&snapshot).unwrap())
                .is_err()
        );
    }
}
