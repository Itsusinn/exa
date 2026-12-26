//! One occupied transport, one fixed input tick. Authority and prediction must
//! use the same local snapshot and keep the returned state and assembly together.
//! Only accept state from a trusted simulation or snapshot, never from controls.

use super::{Blocked, Neighborhood, VehiclePose, MAX_STEP_DISTANCE, MAX_STEP_TURN};
use crate::DT;
use exa_model::{
    player::{Body, PlayerInput},
    vehicle::{VehicleAssembly, VehicleError, VehicleSlot, VehicleTarget},
};
use std::f32::consts::TAU;

#[cfg(test)]
mod tests;

pub const PEDAL_MM_S: i32 = 6_000;
pub const BOOST_MM_S: i32 = 10_500;
pub const REVERSE_MM_S: i32 = 3_000;
const ACCEL: i32 = 150; // 4.5 m/s²
const COAST: i32 = 75;
const BRAKE: i32 = 350;
const TURN_RADIUS: f32 = 2.2;
const MAX_YAW_RATE: f32 = 1.35;
const _: () = assert!(exa_model::time::TICKS_PER_SECOND == 30);

/// Signed longitudinal speed is the only transient field besides the pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveState {
    pub pose: VehiclePose,
    speed_mm_s: i32,
}

impl DriveState {
    pub fn parked(pose: VehiclePose) -> Self {
        Self {
            pose,
            speed_mm_s: 0,
        }
    }

    /// Restore after checking the pose with VehiclePose::new. The next step
    /// also validates the occupied footprint, even at zero speed.
    pub fn new(pose: VehiclePose, speed_mm_s: i32) -> Result<Self, DriveError> {
        if !(-REVERSE_MM_S..=BOOST_MM_S).contains(&speed_mm_s) {
            return Err(DriveError::InvalidSpeed);
        }
        Ok(Self { pose, speed_mm_s })
    }

    pub fn speed_mm_s(self) -> i32 {
        self.speed_mm_s
    }

    /// The driver's gaze is independent of the direction of travel.
    pub fn driver_body(self) -> Body {
        Body {
            position: self.pose.driver_feet(),
            velocity: self
                .pose
                .forward()
                .map(|v| v * self.speed_mm_s as f32 / 1000.),
            grounded: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveError {
    InvalidSpeed,
    InvalidInput,
    InvalidNeighbor,
    Assembly(VehicleError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Disabled(VehicleError),
    InvalidStart(Blocked),
    Blocked(Blocked),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boost {
    Idle,
    Active,
    /// The accepted powered tick consumed exactly the remaining fuel.
    Exhausted,
    Unavailable(VehicleError),
    /// Positive residue retained. This tick used the ordinary pedal rule.
    Short {
        required_millijoules: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Impact {
    pub slot: VehicleSlot,
    pub closing_mm_s: u32,
    pub damage: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveStep {
    pub state: DriveState,
    pub assembly: VehicleAssembly,
    /// Already deducted from assembly. Book once, do not deduct again.
    pub spent_millijoules: u64,
    pub boost: Boost,
    pub stop: Option<Stop>,
    pub impact: Option<Impact>,
}

impl DriveStep {
    /// Use the new revision after validating the trial. On the final drive
    /// keep the pose, fuel debit and impact, but stop before the reserved exit.
    pub fn state_for_revision(&self, revision: u64) -> DriveState {
        if revision == VehicleTarget::MAX_OCCUPIED_REVISION {
            DriveState::parked(self.state.pose)
        } else {
            self.state
        }
    }
}

fn slow(speed: i32, decrement: i32) -> i32 {
    speed.signum() * (speed.abs() - decrement).max(0)
}

/// Return the speed under ordinary control and an optional powered alternative.
/// Ctrl extends the forward range, with the same pedal acceleration below 6 m/s.
/// Passing through zero takes a separate tick. Reverse is always unpowered.
fn speeds(speed: i32, input: PlayerInput) -> (i32, Option<i32>) {
    if input.jump || input.forward * (speed as f32) < 0. {
        return (slow(speed, BRAKE), None);
    }
    if input.forward == 0. {
        return (slow(speed, COAST), None);
    }
    // A positive axis requests a fraction of full road speed. The pedals
    // clip that request, so Ctrl cannot change unpowered acceleration.
    let cap = if input.forward < 0. {
        REVERSE_MM_S
    } else {
        BOOST_MM_S
    };
    let demand = (input.forward * cap as f32).round() as i32;
    let target = demand.min(PEDAL_MM_S);
    let ordinary = if speed.abs() > target.abs() {
        speed.signum() * (speed.abs() - COAST).max(target.abs())
    } else {
        target.signum() * (speed.abs() + ACCEL).min(target.abs())
    };
    let powered =
        (input.sprint && demand > PEDAL_MM_S && speed <= demand && speed + ACCEL > PEDAL_MM_S)
            .then(|| (speed + ACCEL).min(demand));
    (ordinary, powered)
}

fn propulsion(speed: i32, input: PlayerInput, assembly: VehicleAssembly) -> (i32, Boost, u64) {
    let (ordinary, powered) = speeds(speed, input);
    let Some(powered) = powered else {
        return (ordinary, Boost::Idle, 0);
    };
    if let Err(reason) = assembly.check_boost() {
        return (ordinary, Boost::Unavailable(reason), 0);
    }
    // 300 J per commanded horizontal metre. At 30 Hz integer mm/s
    // gives exactly 10 mJ per mm/s with no fractional accounting state.
    let cost = powered as u64 * 10;
    if assembly.fuel_millijoules() < cost {
        return (
            ordinary,
            Boost::Short {
                required_millijoules: cost,
            },
            0,
        );
    }
    let boost = if assembly.fuel_millijoules() == cost {
        Boost::Exhausted
    } else {
        Boost::Active
    };
    (powered, boost, cost)
}

/// Probe only the rejected segment. A hard obstruction on one axis estimates
/// that normal. At a diagonal corner use the smaller component. A rotation-only
/// rejection has no demonstrated translational closing speed.
fn closing_speed(
    near: &Neighborhood<'_>,
    from: VehiclePose,
    [x, z]: [f32; 2],
    reason: Blocked,
    incoming: u32,
) -> u32 {
    if incoming <= 2_000
        || !matches!(
            reason,
            Blocked::Riser | Blocked::Terrain | Blocked::Equipment | Blocked::Vehicle
        )
    {
        return 0;
    }
    let [old_x, _, old_z] = from.position();
    let blocks = |point| near.try_step(from, point, from.yaw(), true) == Err(reason);
    let dx = (x - old_x).abs();
    let dz = (z - old_z).abs();
    let component = match (blocks([x, old_z]), blocks([old_x, z])) {
        (true, false) => dx,
        (false, true) => dz,
        (true, true) => dx.max(dz),
        (false, false) if blocks([x, z]) => dx.min(dz),
        _ => return 0,
    };
    (incoming as f32 * (component / dx.hypot(dz))).round() as u32
}

/// W/S forward/reverse, A/D steer, Space brakes, Ctrl requests forward assist.
/// View angles are validated but never steer. No action, pickup or flight input
/// is executed here. The caller supplies other actors and vehicles only.
pub fn step(
    near: &Neighborhood<'_>,
    state: DriveState,
    assembly: VehicleAssembly,
    input: PlayerInput,
) -> Result<DriveStep, DriveError> {
    if !input.valid() {
        return Err(DriveError::InvalidInput);
    }
    if near.actors.iter().any(|&p| !exa_model::valid_position(p))
        || near.vehicles.iter().any(|b| {
            super::in_world(*b).is_err()
                || (0..3)
                    .any(|i| !b.min[i].is_finite() || !b.max[i].is_finite() || b.min[i] >= b.max[i])
        })
    {
        return Err(DriveError::InvalidNeighbor);
    }
    let mut out = DriveStep {
        state: DriveState::parked(state.pose),
        assembly,
        spent_millijoules: 0,
        boost: Boost::Idle,
        stop: None,
        impact: None,
    };
    if let Err(reason) = near.check(state.pose, true) {
        out.stop = Some(Stop::InvalidStart(reason));
        return Ok(out);
    }
    if let Err(reason) = assembly.check_pedal() {
        out.stop = Some(Stop::Disabled(reason));
        return Ok(out);
    }
    let (speed, boost, cost) = propulsion(state.speed_mm_s, input, assembly);
    if speed == 0 {
        return Ok(out);
    }

    let distance = speed as f32 * 0.001 * DT;
    let turn = input.strafe * (distance / TURN_RADIUS).clamp(-MAX_YAW_RATE * DT, MAX_YAW_RATE * DT);
    let yaw = state.pose.yaw();
    let (sin, cos) = (yaw + turn * 0.5).sin_cos();
    let [x, _, z] = state.pose.position();
    // One midpoint chord per tick, split before querying. Absolute samples
    // avoid accumulating rounding at ±32768. Leave room for f32 rounding.
    let parts = if distance.abs() <= MAX_STEP_DISTANCE - 0.005 {
        1
    } else {
        2
    };
    const _: () = assert!(BOOST_MM_S as f32 * 0.001 * DT / 2. < MAX_STEP_DISTANCE - 0.005);
    const _: () = assert!(MAX_YAW_RATE * DT < MAX_STEP_TURN);
    let mut pose = state.pose;
    for i in 1..=parts {
        let fraction = i as f32 / parts as f32;
        let point = [x + distance * fraction * sin, z - distance * fraction * cos];
        if point == [x, z] {
            // Sub-ULP motion at the world edge must not rotate or spend fuel.
            return Ok(out);
        }
        let mut angle = yaw + turn * fraction;
        if angle.abs() > TAU {
            angle -= angle.signum() * TAU;
        }
        match near.try_step(pose, point, angle, true) {
            Ok(next) => pose = next,
            Err(reason) => {
                // Reject the whole tick, including tentative lift, steering
                // and fuel. Uncommitted acceleration cannot increase damage.
                out.stop = Some(Stop::Blocked(reason));
                let incoming = state.speed_mm_s.unsigned_abs().min(speed.unsigned_abs());
                let closing_mm_s = closing_speed(near, pose, point, reason, incoming);
                if closing_mm_s > 2_000 {
                    let slot = if speed > 0 {
                        VehicleSlot::FrontAxle
                    } else {
                        VehicleSlot::RearAxle
                    };
                    let damage = out
                        .assembly
                        .impact(slot, closing_mm_s)
                        .map_err(DriveError::Assembly)?;
                    out.impact = Some(Impact {
                        slot,
                        closing_mm_s,
                        damage,
                    });
                }
                return Ok(out);
            }
        }
    }
    if cost > 0 {
        out.assembly
            .consume_drive(cost)
            .map_err(DriveError::Assembly)?;
    }
    out.boost = boost;
    out.spent_millijoules = cost;
    out.state = DriveState::new(pose, speed)?;
    Ok(out)
}
