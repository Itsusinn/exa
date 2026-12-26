use super::{
    actor_bounds, equipment, in_world, Blocked, CollisionBox, Neighborhood, VehiclePose, ViewRay,
};
use crate::RADIUS;
use exa_model::{
    block::{AIR, WATER},
    furniture::block_parts,
    valid_position,
};
use std::f32::consts::{PI, TAU};

fn union(a: CollisionBox, b: CollisionBox) -> CollisionBox {
    CollisionBox {
        min: std::array::from_fn(|i| a.min[i].min(b.min[i])),
        max: std::array::from_fn(|i| a.max[i].max(b.max[i])),
    }
}

impl Neighborhood<'_> {
    fn obstacles(&self, area: CollisionBox) -> Result<(), Blocked> {
        if self
            .actors
            .iter()
            .any(|&p| !valid_position(p) || actor_bounds(p).overlaps(&area))
        {
            return Err(Blocked::Actor);
        }
        if self.vehicles.iter().any(|b| b.overlaps(&area)) {
            return Err(Blocked::Vehicle);
        }
        if self
            .map
            .equipment
            .candidates(area.min, area.max)
            .any(|device| {
                equipment::bounds(device).overlaps(&area)
                    && equipment::collision_boxes(device)
                        .iter()
                        .any(|b| b.overlaps(&area))
            })
        {
            return Err(Blocked::Equipment);
        }
        Ok(())
    }

    fn clearance(&self, area: CollisionBox) -> Result<(), Blocked> {
        in_world(area)?;
        let cells = |i: usize| area.min[i].floor() as i32..area.max[i].ceil() as i32;
        for x in cells(0) {
            for z in cells(2) {
                for y in cells(1) {
                    let cell = [x, y, z];
                    match self.map.get(cell) {
                        AIR => continue,
                        WATER => return Err(Blocked::Water),
                        255 => return Err(Blocked::Unknown),
                        block => {
                            if block_parts(block).is_none_or(|parts| {
                                parts.iter().any(|part| {
                                    let (min, max) = part.bounds_at(cell);
                                    area.overlaps(&CollisionBox { min, max })
                                })
                            }) {
                                return Err(Blocked::Terrain);
                            }
                        }
                    }
                }
            }
        }
        self.obstacles(area)
    }

    /// Snap a placement hint by at most half a metre. For an existing
    /// pose use check instead: a terrain edit must not silently relocate it.
    pub fn settle(&self, hint: VehiclePose, occupied: bool) -> Result<VehiclePose, Blocked> {
        let mut pose = hint;
        pose.position[1] = self.ground(hint.bounds(), hint.position[1], false)?;
        for area in pose.occupancy(occupied) {
            self.clearance(area)?;
        }
        Ok(pose)
    }

    pub fn check(&self, pose: VehiclePose, occupied: bool) -> Result<(), Blocked> {
        if self.settle(pose, occupied)? != pose {
            return Err(Blocked::Unsupported);
        }
        Ok(())
    }

    /// One bounded pose trial, no integration. Subdivide larger moves. Lift
    /// before advancing uphill, lower after advancing downhill. The swept
    /// reservation can reject tight diagonal gaps even if both ends fit.
    pub fn try_step(
        &self,
        from: VehiclePose,
        [x, z]: [f32; 2],
        yaw: f32,
        occupied: bool,
    ) -> Result<VehiclePose, Blocked> {
        let [old_x, y, old_z] = from.position;
        let hint = VehiclePose::new([x, y, z], yaw)?;
        let delta = (yaw - from.yaw).abs() % TAU;
        let turn = if delta > PI { TAU - delta } else { delta };
        if (old_x - x).hypot(old_z - z) > super::MAX_STEP_DISTANCE || turn > super::MAX_STEP_TURN {
            return Err(Blocked::StepTooLarge);
        }
        self.check(from, occupied)?;
        let to = self.settle(hint, occupied)?;
        let mut sweep = union(from.bounds(), to.bounds());
        // Each rotating corner stays within r * angle² / 8 of its chord
        // (r < 1.31 m), including turns through the yaw wrap.
        let pad = 1.31 * turn * turn / 8.;
        for i in [0, 2] {
            sweep.min[i] -= pad;
            sweep.max[i] += pad;
        }
        let top = y.max(to.position[1]);
        if self.ground(sweep, y, false)? != top {
            return Err(Blocked::Riser);
        }
        self.obstacles(sweep)?;
        sweep.min[1] = top;
        self.clearance(sweep)?;
        if occupied {
            let driver = union(
                actor_bounds(from.driver_feet()),
                actor_bounds(to.driver_feet()),
            );
            self.obstacles(driver)?;
            let mut lifted = driver;
            lifted.min[1] = top + super::DRIVER_FLOOR;
            self.clearance(lifted)?;
        }
        Ok(to)
    }

    /// Nearest selected surface must precede even unknown terrain. The
    /// dynamic lists exclude the target and the aiming character.
    pub fn target_distance(
        &self,
        pose: VehiclePose,
        feet: [f32; 3],
        yaw: f32,
        pitch: f32,
    ) -> Option<f32> {
        let ray = ViewRay::new(feet, yaw, pitch)?;
        let hit = pose.intersect_ray(ray)?;
        let ViewRay { eye, direction } = ray;
        if equipment::terrain_hit(self.map, eye, direction, hit, true, None).is_some()
            || equipment::ray_target(self.map, ray, false, Default::default())
                .is_some_and(|h| h.distance <= hit)
            || self
                .vehicles
                .iter()
                .copied()
                .chain(self.actors.iter().copied().map(actor_bounds))
                .any(|area| equipment::ray_box(eye, direction, area).is_some_and(|(d, _)| d <= hit))
        {
            return None;
        }
        Some(hit)
    }

    /// Validate the rider, dry level footing and a full character-width
    /// transfer corridor. The caller checks stopped state and seat availability.
    pub fn access(&self, pose: VehiclePose, feet: [f32; 3]) -> Result<(), Blocked> {
        self.check(pose, true)?;
        self.transfer(pose, feet)
    }

    fn transfer(&self, pose: VehiclePose, feet: [f32; 3]) -> Result<(), Blocked> {
        if !valid_position(feet) {
            return Err(Blocked::InvalidPose);
        }
        let [x, y, z] = pose.position;
        if (feet[0] - x).hypot(feet[2] - z) > 2. || (feet[1] - y).abs() > 0.51 {
            return Err(Blocked::NoExit);
        }
        let standing = actor_bounds(feet);
        if standing.overlaps(&pose.bounds()) {
            return Err(Blocked::Vehicle);
        }
        let floor = self.ground(standing, y, true)?;
        // Allow the character controller's small positive contact offset.
        if !(0.0..=0.01).contains(&(feet[1] - floor)) {
            return Err(Blocked::Unsupported);
        }
        self.clearance(standing)?;
        let mut corridor = union(standing, actor_bounds(pose.driver_feet()));
        let high = self.ground(corridor, y, false)?;
        if high > y.max(floor) {
            return Err(Blocked::Riser);
        }
        self.obstacles(corridor)?;
        corridor.min[1] = high;
        self.clearance(corridor)
    }

    /// Prefer the road side nearest the vehicle's right, then its opposite,
    /// then the two remaining faces of the conservative reservation.
    pub fn exit(&self, pose: VehiclePose) -> Result<[f32; 3], Blocked> {
        self.check(pose, true)?;
        let (s, c) = pose.yaw.sin_cos();
        let (side, end) = if c.abs() >= s.abs() {
            ((0, c), (2, -c))
        } else {
            ((2, s), (0, s))
        };
        for (axis, sign) in [side, end] {
            for dir in [sign.signum(), -sign.signum()] {
                let mut feet = pose.position;
                feet[axis] += dir * (pose.bounds().max[axis] - feet[axis] + RADIUS + 0.06);
                if let Ok(y) = self.ground(actor_bounds(feet), feet[1], true) {
                    feet[1] = y;
                    if self.transfer(pose, feet).is_ok() {
                        return Ok(feet);
                    }
                }
            }
        }
        Err(Blocked::NoExit)
    }
}
