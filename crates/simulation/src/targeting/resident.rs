//! Geometry for one resident and a complete, current local neighborhood.
//! No identity resolution, standing/support checks, scheduling or authority.
use crate::{
    clear_line_grid, distance,
    equipment::{self, ray_box, CollisionBox},
    grid::Grid,
    overlaps_grid, EYE_HEIGHT, HEIGHT, RADIUS,
};
use exa_protocol::{valid_position, PlayerInput};

#[cfg(test)]
mod tests;

pub const REACH: f32 = 3.0;
pub const LOCAL_LIMIT: usize = 128;
/// Contact gap tolerated by the indoor patrol at the world coordinate limits.
pub const CONTACT_EPS: f32 = 0.004;
type Position = [f32; 3];

/// Full reservation, without the small vertical inset used for terrain movement.
pub fn actor_bounds([x, y, z]: Position) -> CollisionBox {
    CollisionBox {
        min: [x - RADIUS, y, z - RADIUS],
        max: [x + RADIUS, y + HEIGHT, z + RADIUS],
    }
}

fn eye([x, y, z]: Position) -> Position {
    [x, y + EYE_HEIGHT, z]
}

/// Borrow the same three bounded slices for all visitors to this resident.
pub struct Sight<'a> {
    grid: &'a Grid,
    resident: Position,
    players: &'a [(u32, Position)],
    others: &'a [Position],
    vehicles: &'a [CollisionBox],
}

impl<'a> Sight<'a> {
    /// Include each eligible living player once, including the viewer with
    /// their real or predicted feet. Others are zombies, other residents and
    /// non-interacting solid actors. Exclude this resident. Include all boxes
    /// from VehiclePose::occupancy, without repeating seated drivers on foot.
    /// Cover both rays and body footprints across seams. Never truncate lists.
    pub fn new(
        grid: &'a Grid,
        resident: Position,
        players: &'a [(u32, Position)],
        others: &'a [Position],
        vehicles: &'a [CollisionBox],
    ) -> Option<Self> {
        if players.len() > LOCAL_LIMIT
            || others.len() > LOCAL_LIMIT
            || vehicles.len() > LOCAL_LIMIT
            || !valid_position(resident)
            || !valid_position(eye(resident))
            || players.iter().enumerate().any(|(i, &(id, p))| {
                !(1..0x8000_0000).contains(&id)
                    || !valid_position(p)
                    || players[..i].iter().any(|&(other, _)| other == id)
            })
            || others.iter().any(|&p| !valid_position(p))
            || vehicles.iter().any(|v| {
                (0..3)
                    .any(|i| !v.min[i].is_finite() || !v.max[i].is_finite() || v.min[i] >= v.max[i])
            })
        {
            return None;
        }
        Some(Self {
            grid,
            resident,
            players,
            others,
            vehicles,
        })
    }

    fn blocked(&self, viewer: u32, origin: Position, direction: Position, limit: f32) -> bool {
        let intersects = |area| ray_box(origin, direction, area).is_some_and(|(t, _)| t <= limit);
        self.vehicles.iter().copied().any(intersects)
            || self.others.iter().any(|&p| intersects(actor_bounds(p)))
            || self
                .players
                .iter()
                .any(|&(id, p)| id != viewer && intersects(actor_bounds(p)))
    }

    /// Keep the resident-to-player direction, unnormalized dynamic segment
    /// and terrain endpoint tolerance of patrol greetings. No aim required.
    pub fn visible(&self, viewer: u32) -> bool {
        self.visible_player(viewer).is_some()
    }

    fn visible_player(&self, viewer: u32) -> Option<Position> {
        let &(_, feet) = self.players.iter().find(|&&(id, _)| id == viewer)?;
        let (a, b) = (eye(self.resident), eye(feet));
        if distance(self.resident, feet) > REACH + CONTACT_EPS
            || !valid_position(b)
            || actor_bounds(self.resident).overlaps(&actor_bounds(feet))
            || overlaps_grid(feet, self.grid)
            || !clear_line_grid(a, b, self.grid)
        {
            return None;
        }
        let direction = std::array::from_fn(|i| b[i] - a[i]);
        (!self.blocked(viewer, a, direction, 1.)).then_some(feet)
    }

    /// First contact in metres from the viewer's eyes, only if also visible.
    /// Reach is measured between feet, not along the pitched ray. The caller
    /// must still validate the live target, reservations and interaction rights.
    pub fn target_distance(&self, viewer: u32, yaw: f32, pitch: f32) -> Option<f32> {
        let view = PlayerInput {
            yaw,
            pitch,
            ..Default::default()
        };
        if !view.valid() {
            return None;
        }
        let origin = eye(self.visible_player(viewer)?);
        let direction = [
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        ];
        let (hit, _) = ray_box(origin, direction, actor_bounds(self.resident))?;
        // DDA accumulates cell steps, whereas ray_box divides once. Include
        // roundoff at the last face. Unknown is a blocker, water is transparent.
        if overlaps_grid(self.resident, self.grid)
            || self.blocked(viewer, origin, direction, hit)
            || equipment::terrain_hit(self.grid, origin, direction, hit + 1e-5, false, None)
                .is_some()
        {
            return None;
        }
        // Unlike clear_line_grid, an exact tie at the endpoint blocks too.
        let end = std::array::from_fn(|i| origin[i] + direction[i] * hit);
        let blocks = |area| ray_box(origin, direction, area).is_some_and(|(t, _)| t <= hit);
        let obstructed = self.grid.equipment.candidates(origin, end).any(|device| {
            blocks(equipment::bounds(device))
                && equipment::collision_boxes(device).into_iter().any(blocks)
        });
        (!obstructed).then_some(hit)
    }
}
