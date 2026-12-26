//! Transient calculation requests and replies.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

pub use exa_model::{DistillationResult, DistillationSpec, DistillationStage};
#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};
#[cfg(not(verus_keep_ghost))]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DistillationCommand {
    Calculate {
        request_id: u64,
        spec: DistillationSpec,
    },
    /// Cancels the named request, not a newer request in the same session.
    Cancel { request_id: u64 },
}
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(
    not(verus_keep_ghost),
    derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)
)]
pub enum DistillationStatus {
    Running,
    Completed,
    Cancelled,
    Rejected,
    Failed,
}
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(
    not(verus_keep_ghost),
    derive(Clone, Debug, PartialEq, Serialize, Deserialize)
)]
pub struct DistillationReply {
    pub request_id: u64,
    pub status: DistillationStatus,
    pub message: String,
    pub result: Option<DistillationResult>,
}
impl DistillationReply {
    /// A completed calculation must echo the submitted input, even after a draft edit.
    pub fn valid_for(&self, submitted: &DistillationSpec) -> bool {
        self.valid()
            && self
                .result
                .as_ref()
                .is_none_or(|result| result.spec == *submitted)
    }

    pub fn valid(&self) -> bool {
        self.request_id > 0
            && self.request_id <= i64::MAX as u64
            && self.message.len() <= 512
            && match (&self.status, &self.result) {
                (DistillationStatus::Completed, Some(result)) => result.valid(),
                (DistillationStatus::Completed, None) | (_, Some(_)) => false,
                (_, None) => true,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn specifications_are_bounded_and_nonfinite_values_are_rejected() {
        assert!(DistillationSpec::default().valid());
        for spec in [
            DistillationSpec {
                trays: 13,
                ..Default::default()
            },
            DistillationSpec {
                feed_tray: 0,
                ..Default::default()
            },
            DistillationSpec {
                feed_tray: 7,
                ..Default::default()
            },
            DistillationSpec {
                feed_mol_s: f64::INFINITY,
                ..Default::default()
            },
            DistillationSpec {
                butane_fraction: f64::NAN,
                ..Default::default()
            },
            DistillationSpec {
                pressure_pa: 1.0,
                ..Default::default()
            },
            DistillationSpec {
                reflux_ratio: 0.0,
                ..Default::default()
            },
        ] {
            assert!(!spec.valid());
        }
    }
    #[test]
    fn request_reply_roundtrip_and_result_shape_are_bounded() {
        let command = crate::ClientMessage::Distillation(DistillationCommand::Calculate {
            request_id: 9,
            spec: DistillationSpec::default(),
        });
        let encoded = rmp_serde::to_vec(&command).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<crate::ClientMessage>(&encoded).unwrap(),
            command
        );
        let spec = DistillationSpec {
            trays: 12,
            ..Default::default()
        };
        let result = DistillationResult {
            stages: (1..=13)
                .map(|number| DistillationStage {
                    number,
                    temperature_k: 330.0,
                    liquid_butane_fraction: 0.5,
                    vapor_butane_fraction: 0.6,
                    liquid_mol_s: 1e9,
                    vapor_mol_s: 1e9,
                })
                .collect(),
            spec,
            distillate_mol_s: 0.5,
            bottoms_mol_s: 0.5,
            distillate_butane_fraction: 0.8,
            bottoms_butane_fraction: 0.2,
            condenser_temperature_k: 310.0,
            condenser_duty_w: 1e15,
            reboiler_duty_w: 1e15,
            max_component_residual_mol_s: 0.0,
            max_energy_residual_w: 0.0,
            max_equilibrium_residual: 0.0,
            iterations: 1000,
        };
        let mut reply = DistillationReply {
            request_id: 9,
            status: DistillationStatus::Completed,
            message: "x".repeat(512),
            result: Some(result),
        };
        assert!(reply.valid());
        let submitted = reply.result.as_ref().unwrap().spec.clone();
        assert!(reply.valid_for(&submitted));
        let mut other = submitted.clone();
        other.pressure_pa = other.pressure_pa.next_up();
        assert!(!reply.valid_for(&other));
        let message = crate::ServerMessage::Distillation(reply.clone());
        let bytes = rmp_serde::to_vec(&message).unwrap();
        assert!(bytes.len() < 16_384);
        assert_eq!(
            rmp_serde::from_slice::<crate::ServerMessage>(&bytes).unwrap(),
            message
        );
        reply.result.as_mut().unwrap().stages.pop();
        assert!(!reply.valid());
        assert!(!reply.valid_for(&submitted));
        reply.result = None;
        assert!(!reply.valid());
        reply.status = DistillationStatus::Cancelled;
        assert!(reply.valid());
        assert!(reply.valid_for(&submitted));
        reply.request_id = 0;
        assert!(!reply.valid());
    }
}
