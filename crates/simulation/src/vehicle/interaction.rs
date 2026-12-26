//! Geometry and one-shot intents only. Recompute on live facts before any
//! inventory or fleet mutation. Session, life, replay, permissions, selection,
//! vehicle state, inventory and the atomic commit belong to the caller.

use super::{
    actor_bounds,
    cargo::{CargoRequest, Direction},
    equipment, in_world,
    service::ServiceRequest,
    Blocked, CollisionBox, Neighborhood, VehiclePose, ViewRay,
};
use exa_model::{
    block::{valid_block, CHEST, WATER},
    furniture::{block_parts, road_step},
    vehicle::{VehicleAction, VehicleInteraction, VehicleOperation, VehicleTarget},
    BLOCK_REACH,
};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub ground: [i32; 3],
    pub pose: VehiclePose,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Site {
    Place(Placement),
    Existing(VehicleTarget),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Intent {
    Service {
        site: Site,
        request: ServiceRequest,
        inventory_revision: u64,
    },
    Cargo {
        target: VehicleTarget,
        request: CargoRequest,
    },
    Inspect(VehicleTarget),
    Board(VehicleTarget),
    Leave(u64),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InteractionError {
    InvalidRequest,
    NotVisible,
    GroundMismatch,
    TargetMismatch,
    Blocked(Blocked),
}

impl From<Blocked> for InteractionError {
    fn from(reason: Blocked) -> Self {
        Self::Blocked(reason)
    }
}

// Compare the original angles to avoid rounding across a boundary when
// wrapping. At an exact 45-degree tie prefer the direction
// nearer +Z (yaw PI). Both signs of PI and TAU have one canonical result.
fn heading(yaw: f32) -> f32 {
    let angle = yaw.abs();
    if !(FRAC_PI_4..=7. * FRAC_PI_4).contains(&angle) {
        0.
    } else if (3. * FRAC_PI_4..=5. * FRAC_PI_4).contains(&angle) {
        PI
    } else if angle < PI {
        FRAC_PI_2.copysign(yaw)
    } else {
        -FRAC_PI_2.copysign(yaw)
    }
}

impl Neighborhood<'_> {
    /// Preview from the actor's feet and absolute gaze. Exclude the actor
    /// from the ray, but supply all other actors and vehicles (including
    /// occupied seats). A frame reserves driving clearance from the start.
    pub fn frame_placement(
        &self,
        feet: [f32; 3],
        yaw: f32,
        pitch: f32,
    ) -> Result<Placement, InteractionError> {
        use InteractionError::NotVisible;
        let ViewRay { eye, direction } =
            ViewRay::new(feet, yaw, pitch).ok_or(Blocked::InvalidPose)?;
        let actor = actor_bounds(feet);
        in_world(actor)?;
        let hit = equipment::terrain_hit(self.map, eye, direction, BLOCK_REACH, true, None)
            .ok_or(NotVisible)?;
        let ground = hit.position;
        let block = self.map.get(ground);
        if hit.normal != [0, 1, 0]
            || !valid_block(block)
            || matches!(block, WATER | CHEST)
            || (block_parts(block).is_some() && !road_step(block))
        {
            return Err(NotVisible);
        }
        // Cube and R3 tread tops are exact half-metre multiples. DDA can
        // accumulate a few ulps across cells. Compare against the contact
        // plane using the same single division as ray_box for exact ties.
        let y = ((eye[1] + direction[1] * hit.distance) * 2.).round() * 0.5;
        let distance = (y - eye[1]) / direction[1];
        if !(0.0..=BLOCK_REACH).contains(&distance) {
            return Err(NotVisible);
        }
        let contact = std::array::from_fn(|i| eye[i] + direction[i] * distance);
        // A shared voxel edge has no unique top face. DDA axis ordering
        // must not select one of two ground cells at the same distance.
        if [0, 2]
            .iter()
            .any(|&i| contact[i] <= ground[i] as f32 || contact[i] >= (ground[i] + 1) as f32)
        {
            return Err(NotVisible);
        }
        // equipment::target gives terrain priority at equal distance. Test
        // indexed device shapes directly so ties also block placement.
        let blocks = |area: CollisionBox| {
            equipment::ray_box(eye, direction, area).is_some_and(|(t, _)| t <= distance)
        };
        if self.map.equipment.candidates(eye, contact).any(|device| {
            blocks(equipment::bounds(device))
                && equipment::collision_boxes(device).into_iter().any(blocks)
        }) || self
            .vehicles
            .iter()
            .copied()
            .chain(self.actors.iter().copied().map(actor_bounds))
            .any(blocks)
        {
            return Err(NotVisible);
        }

        let [x, _, z] = ground;
        let hint = VehiclePose::new([x as f32 + 0.5, y, z as f32 + 0.5], heading(yaw))?;
        let pose = self.settle(hint, true)?;
        if pose.occupancy(true).any(|area| area.overlaps(&actor)) {
            return Err(Blocked::Actor.into());
        }
        Ok(Placement { ground, pose })
    }

    /// For Inspect, Operate and Board supply the actual target and pose
    /// from the same snapshot, excluding that vehicle and its driver from
    /// both obstacle lists. Inspect pins only the ID. Pass None for other
    /// actions. Leave and Close do not need a ray or a target snapshot.
    pub fn resolve_vehicle(
        &self,
        feet: [f32; 3],
        request: &VehicleInteraction,
        current: Option<(VehicleTarget, VehiclePose)>,
    ) -> Result<Intent, InteractionError> {
        use InteractionError::*;
        use VehicleAction::*;
        if !request.valid() {
            return Err(InvalidRequest);
        }
        let (yaw, pitch) = (request.yaw, request.pitch);
        let visible = |id, revision: Option<u64>| {
            let (target, pose) = current.ok_or(TargetMismatch)?;
            if target.id != id
                || !(1..=i64::MAX as u64).contains(&target.revision)
                || revision.is_some_and(|r| r != target.revision)
            {
                return Err(TargetMismatch);
            }
            self.target_distance(pose, feet, yaw, pitch)
                .ok_or(NotVisible)?;
            Ok((target, pose))
        };
        match request.action {
            Close => Ok(Intent::Close),
            Leave { id } => Ok(Intent::Leave(id)),
            PlaceFrame {
                ground,
                source,
                inventory_revision,
            } => {
                let placement = self.frame_placement(feet, yaw, pitch)?;
                if placement.ground != ground {
                    return Err(GroundMismatch);
                }
                Ok(Intent::Service {
                    site: Site::Place(placement),
                    request: ServiceRequest::PlaceFrame { source },
                    inventory_revision,
                })
            }
            Inspect { id } => Ok(Intent::Inspect(visible(id, None)?.0)),
            Board { target } => {
                let (_, pose) = visible(target.id, Some(target.revision))?;
                self.access(pose, feet)?;
                Ok(Intent::Board(target))
            }
            Operate {
                target,
                inventory_revision,
                operation,
            } => {
                visible(target.id, Some(target.revision))?;
                Ok(operation_intent(target, inventory_revision, operation))
            }
        }
    }
}

fn operation_intent(
    target: VehicleTarget,
    inventory_revision: u64,
    operation: VehicleOperation,
) -> Intent {
    use VehicleOperation::*;
    let cargo = |direction, cargo_slot, quantity| Intent::Cargo {
        target,
        request: CargoRequest {
            inventory_revision,
            vehicle_revision: target.revision,
            direction,
            cargo_slot,
            quantity,
        },
    };
    let request = match operation {
        RecoverFrame => ServiceRequest::RecoverFrame,
        Install { mount, source } => ServiceRequest::Install { mount, source },
        Remove { mount } => ServiceRequest::Remove { mount },
        Repair { mount, source } => ServiceRequest::Repair { mount, source },
        LoadFuel { source } => ServiceRequest::LoadFuel { source },
        DiscardFuel {
            expected_millijoules,
        } => ServiceRequest::DiscardFuel {
            expected_millijoules,
        },
        Deposit {
            cargo_slot,
            from,
            quantity,
        } => {
            return cargo(Direction::Deposit { from }, cargo_slot, quantity);
        }
        Withdraw {
            cargo_slot,
            target,
            quantity,
        } => {
            return cargo(Direction::Withdraw { target }, cargo_slot, quantity);
        }
    };
    Intent::Service {
        site: Site::Existing(target),
        request,
        inventory_revision,
    }
}
