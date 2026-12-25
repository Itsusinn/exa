//! Local driving from one immutable public frame. Replace the whole prediction
//! on correction, even for the same vehicle and the same acknowledgement.
//! Other bodies stay at their observed positions throughout this short window.
//! Only the server refreshes neighbors between drivers and commits changes.

use super::{
    actor_bounds, CollisionBox, DriveState, Feet, PreparedScene, VehicleSnapshot, MAX_REVISION,
};
use exa_protocol::{valid_voxel, Body, PlayerInput, MAX_PENDING_INPUTS};
use exa_simulation::{
    grid::Grid,
    vehicle::{
        drive::{self, DriveError, Stop},
        Blocked, Neighborhood, MAX_STEP_DISTANCE,
    },
};
use std::collections::VecDeque;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindError {
    WrongReceiver,
    NotDriving,
    BodyMismatch,
}

/// A paused input and every input after it remain unapplied. Neither a
/// successful step nor a pause says anything about server acknowledgement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    InvalidStart(Blocked),
    Unknown,
    Drive(DriveError),
    InvalidRow,
    WindowExceeded,
}

/// A copy for rendering. Keep the simulated row private so it cannot be
/// substituted for an authoritative snapshot or target in a request.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub state: DriveState,
    pub body: Body,
    row: VehicleSnapshot,
}

impl Sample {
    pub fn vehicle_id(&self) -> u64 {
        self.row.target.id
    }

    pub fn predicted_revision(&self) -> u64 {
        self.row.target.revision
    }

    pub fn view(&self) -> [f32; 2] {
        let driver = self.row.driver.expect("bound seat");
        [driver.yaw, driver.pitch]
    }

    pub fn fuel_millijoules(&self) -> u64 {
        self.row.fuel_millijoules
    }

    pub fn durability(&self) -> [Option<u8>; 5] {
        self.row.durability
    }

    fn next(
        self,
        near: &Neighborhood<'_>,
        input: PlayerInput,
    ) -> Result<(Self, Option<Stop>), Pause> {
        let mut row = self.row;
        let assembly = row.validated_assembly().ok_or(Pause::InvalidRow)?;
        let step = drive::step(near, self.state, assembly, input).map_err(Pause::Drive)?;
        if let Some(Stop::InvalidStart(reason)) = step.stop {
            return Err(Pause::InvalidStart(reason));
        }

        let driver = row.driver.as_mut().ok_or(Pause::InvalidRow)?;
        driver.yaw = input.yaw;
        driver.pitch = input.pitch;
        // PreparedScene and the last drive guarantee a parked seat here.
        // Like tick_driver, keep gaze after validating the start, even if
        // the discarded motion trial would enter an unknown section.
        if row.target.revision == MAX_REVISION - 1 {
            return Ok((Self { row, ..self }, None));
        }
        if step.stop == Some(Stop::Blocked(Blocked::Unknown))
            || (step.impact.is_some() && !impact_area_known(near.map, row.anchor))
        {
            return Err(Pause::Unknown);
        }
        let mut state = self.state;
        if step.state != state || step.assembly != assembly {
            row.target.revision += 1;
            // Fleet::prepare_replace overrides only speed on the last drive.
            state = if row.target.revision == MAX_REVISION - 1 {
                DriveState::parked(step.state.pose)
            } else {
                step.state
            };
            row = VehicleSnapshot::new(
                row.target,
                state.pose.position(),
                state.pose.yaw(),
                state.speed_mm_s(),
                step.assembly,
                row.driver,
            )
            .ok_or(Pause::InvalidRow)?;
        }
        let sample = Self {
            state,
            body: seated_body(state),
            row,
        };
        Ok((sample, step.stop))
    }
}

// closing_speed also probes individual axes. Unknown on a secondary probe
// is not surfaced in Stop. Before publishing damage, require the sections
// for *all* possible trials this tick, conservatively including corners.
// Two trials plus rotation fit within 2 m horizontally. Allow 1 m of lift
// or drop, a 2-cell ground search and the driver's full head clearance.
// Each interval is shorter than one 16-cell section, so endpoints suffice.
fn impact_area_known(map: &Grid, center: Feet) -> bool {
    let [x, y, z] = center.map(|v| v.floor() as i32);
    for i in [x - 2, x + 2] {
        for j in [y - 3, y + 4] {
            for k in [z - 2, z + 2] {
                let cell = [i, j, k];
                if valid_voxel(cell) && map.get(cell) == 255 {
                    return false;
                }
            }
        }
    }
    true
}

fn seated_body(state: DriveState) -> Body {
    Body {
        position: state.pose.driver_feet(),
        velocity: state
            .pose
            .forward()
            .map(|v| v * state.speed_mm_s() as f32 / 1000.),
        grounded: false,
    }
}

// At most two trials per drive::step. Each moves <= MAX_STEP_DISTANCE
// horizontally and changes ground by <= 0.5 m. A rotated corner (<1.31 m),
// sweep padding and rounding fit within 2 m. Rider top is at 2.05 m.
// Intersect whole boxes so feet and vehicle anchors may lie outside.
fn window(center: Feet) -> CollisionBox {
    let trials = (2 * MAX_PENDING_INPUTS) as f32;
    let horizontal = trials * MAX_STEP_DISTANCE + 2.;
    let half = [horizontal, trials * 0.5 + 3., horizontal];
    CollisionBox {
        min: std::array::from_fn(|i| center[i] - half[i]),
        max: std::array::from_fn(|i| center[i] + half[i]),
    }
}

#[derive(Debug)]
pub struct Prediction {
    anchor: Sample,
    current: Sample,
    actors: Vec<Feet>,
    vehicles: Vec<CollisionBox>,
    applied: usize,
    pause: Option<Pause>,
}

impl Prediction {
    /// Use the authoritative body before replay. The row, drive state and
    /// obstacle lists can only come from this recipient's one prepared scene.
    pub fn new(scene: &PreparedScene, receiver: u32, body: Body) -> Result<Self, BindError> {
        if receiver != scene.receiver {
            return Err(BindError::WrongReceiver);
        }
        let (&row, state) = scene.driven_by(receiver).ok_or(BindError::NotDriving)?;
        if body != seated_body(state) {
            return Err(BindError::BodyMismatch);
        }
        let anchor = Sample { row, state, body };
        let area = window(row.anchor);
        let actors = scene
            .walkers()
            .iter()
            .chain(&scene.residents)
            .copied()
            .filter(|&feet| area.overlaps(&actor_bounds(feet)))
            .collect();
        let vehicles = scene
            .other_boxes(row.target.id)
            .filter(|b| area.overlaps(b))
            .collect();
        Ok(Self {
            anchor,
            current: anchor,
            actors,
            vehicles,
            applied: 0,
            pause: None,
        })
    }

    /// Last complete sample, including when a later input is waiting.
    pub fn sample(&self) -> Sample {
        self.current
    }

    pub fn applied(&self) -> usize {
        self.applied
    }

    /// Advance once after successful enqueue. A known stop (including
    /// impact or a broken axle) is a complete tick. Never skip a paused tick.
    pub fn step(&mut self, map: &Grid, input: PlayerInput) -> Result<Option<Stop>, Pause> {
        if let Some(reason) = self.pause {
            return Err(reason);
        }
        if self.applied >= MAX_PENDING_INPUTS {
            self.pause = Some(Pause::WindowExceeded);
            return Err(Pause::WindowExceeded);
        }
        let near = Neighborhood {
            map,
            actors: &self.actors,
            vehicles: &self.vehicles,
        };
        match self.current.next(&near, input) {
            Ok((sample, stop)) => {
                self.current = sample;
                self.applied += 1;
                Ok(stop)
            }
            Err(reason) => {
                self.pause = Some(reason);
                Err(reason)
            }
        }
    }

    /// Restart at this frame's anchor after a map change or on initial
    /// reconciliation. Borrow the exact remaining FIFO after acknowledgement.
    /// Sequence numbers, life changes and queue mutation belong to inputs.
    pub fn replay(
        &mut self,
        map: &Grid,
        pending: &VecDeque<(u32, PlayerInput)>,
    ) -> Result<(), Pause> {
        self.current = self.anchor;
        self.applied = 0;
        self.pause = None;
        if pending.len() > MAX_PENDING_INPUTS {
            self.pause = Some(Pause::WindowExceeded);
            return Err(Pause::WindowExceeded);
        }
        for &(_, input) in pending {
            self.step(map, input)?;
        }
        Ok(())
    }
}
