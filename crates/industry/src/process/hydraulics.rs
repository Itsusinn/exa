//! Series resistance and pressure gain in the traversal direction.
//! Circuit solvers decide whether a conflict closes a path or pauses the group.
use super::{Equipment, EquipmentKind, MAX_FLOW, PUMP_PRESSURE_PA};

const SEGMENT_RESISTANCE: f64 = 1e6;

#[derive(Clone, Copy)]
pub(super) struct Resistance {
    pub(super) value: f64,
    pub(super) head: f64,
    pub(super) pump: i8,
    pub(super) blocked: bool,
}

pub(super) struct OpposedPumps;

impl Resistance {
    pub(super) fn new() -> Self {
        Self {
            value: SEGMENT_RESISTANCE,
            head: 0.0,
            pump: 0,
            blocked: false,
        }
    }

    /// A closed valve or a stopped pump still has a resistance. Unit circuits
    /// must detect opposing pumps even beyond a closed valve.
    pub(super) fn include(
        &mut self,
        device: &Equipment,
        direction: i8,
    ) -> Result<(), OpposedPumps> {
        match device.kind {
            EquipmentKind::Valve => {
                self.blocked |= device.opening == 0.0;
                self.value += SEGMENT_RESISTANCE / device.opening.max(0.001).powi(2);
                return Ok(());
            }
            EquipmentKind::Pump => {
                self.blocked |= !device.enabled;
                let sign = if device.pump_reversed {
                    -direction
                } else {
                    direction
                };
                if self.pump != 0 && self.pump != sign {
                    return Err(OpposedPumps);
                }
                self.pump = sign;
                self.head += f64::from(sign) * PUMP_PRESSURE_PA;
            }
            _ => {}
        }
        self.value += SEGMENT_RESISTANCE;
        Ok(())
    }

    /// The caller supplies the full pressure difference, including pump head.
    pub(super) fn flow(&self, drive: f64) -> Option<f64> {
        let rate = (drive / self.value).clamp(-MAX_FLOW, MAX_FLOW);
        if self.blocked || rate == 0.0 || self.pump != 0 && rate.signum() != f64::from(self.pump) {
            None
        } else {
            Some(rate)
        }
    }
}
