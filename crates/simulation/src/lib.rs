//! Deterministic, host-independent character movement shared by authority and prediction.
use exa_model::{
    block,
    furniture::{block_parts, container_block, furniture},
    player::{Body, PlayerInput, Wound},
};
pub mod barter;
pub mod crafting;
pub mod equipment;
mod equipment_store;
pub mod grid;
#[doc(hidden)]
pub mod palette;
mod physics;
pub mod pipe_route;
pub mod targeting;
pub mod utility;
pub mod vehicle;

#[cfg(test)]
fn test_items() -> &'static exa_model::item::ItemRegistry {
    exa_catalog::registry().unwrap()
}

pub const DT: f32 = 1.0 / exa_model::time::TICKS_PER_SECOND as f32;
pub const RADIUS: f32 = 0.29;
pub const HEIGHT: f32 = 1.75;
pub const EYE_HEIGHT: f32 = 1.58;
pub const SPEED: f32 = 4.2;

/// Full actor reservation, without the vertical inset used for terrain movement.
pub fn actor_bounds([x, y, z]: [f32; 3]) -> equipment::CollisionBox {
    equipment::CollisionBox {
        min: [x - RADIUS, y, z - RADIUS],
        max: [x + RADIUS, y + HEIGHT, z + RADIUS],
    }
}

fn player_bounds(position: [f32; 3]) -> equipment::CollisionBox {
    let mut body = actor_bounds(position);
    body.min[1] += 0.001;
    body.max[1] -= 0.001;
    body
}

pub fn overlaps(position: [f32; 3], solid: &impl Fn([i32; 3]) -> bool) -> bool {
    let equipment::CollisionBox { min, max } = player_bounds(position);
    for y in min[1].floor() as i32..=max[1].floor() as i32 {
        for z in min[2].floor() as i32..=max[2].floor() as i32 {
            for x in min[0].floor() as i32..=max[0].floor() as i32 {
                if solid([x, y, z]) {
                    return true;
                }
            }
        }
    }
    false
}

pub fn step(body: &mut Body, input: PlayerInput, solid: impl Fn([i32; 3]) -> bool) {
    step_with_actors(body, input, solid, &[]);
}

pub fn step_with_actors(
    body: &mut Body,
    input: PlayerInput,
    solid: impl Fn([i32; 3]) -> bool,
    actors: &[[f32; 3]],
) {
    step_player_with_actors(body, input, false, solid, actors);
}

/// Flying is an authoritative movement mode, never a client input permission.
pub fn step_player_with_actors(
    body: &mut Body,
    input: PlayerInput,
    flying: bool,
    solid: impl Fn([i32; 3]) -> bool,
    actors: &[[f32; 3]],
) {
    step_with_geometry(
        body,
        input,
        flying,
        |p| u8::from(solid(p)),
        actors,
        &[],
        Mobility::default(),
    );
}

/// Flight overrides floor contact. Ground contact for the next tick is
/// computed by the shared collision step, never inferred from key presses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Locomotion {
    Grounded,
    Airborne,
    Flying,
}

/// Both legs together can reduce walking speed by at most 60% and jump impulse by 12%.
#[derive(Default, Copy, Clone)]
pub struct Mobility(u16);

impl Mobility {
    pub fn from_wounds(wounds: &[Wound; 6]) -> Self {
        use exa_model::player::BodyPart::*;
        Self(
            (u16::from(wounds[LeftLeg as usize].damage)
                + u16::from(wounds[RightLeg as usize].damage))
            .min(200),
        )
    }

    pub fn walk_percent(self) -> u16 {
        100 - self.0 * 3 / 10
    }
    pub fn jump_percent(self) -> u16 {
        100 - self.0 * 6 / 100
    }
}

fn step_with_geometry(
    body: &mut Body,
    input: PlayerInput,
    flying: bool,
    block_at: impl Fn([i32; 3]) -> u8,
    actors: &[[f32; 3]],
    equipment: &[equipment::CollisionBox],
    mobility: Mobility,
) {
    if !input.valid() {
        return;
    }
    let mode = match (flying, body.grounded) {
        (true, _) => Locomotion::Flying,
        (false, true) => Locomotion::Grounded,
        (false, false) => Locomotion::Airborne,
    };
    let vertical = if mode == Locomotion::Flying {
        f32::from(input.jump) - f32::from(input.descend)
    } else {
        0.0
    };
    let length =
        (input.forward * input.forward + input.strafe * input.strafe + vertical * vertical)
            .sqrt()
            .max(1.0);
    let speed = SPEED
        * if mode == Locomotion::Flying {
            if input.sprint {
                3.0
            } else {
                1.0
            }
        } else {
            f32::from(mobility.walk_percent()) / 100.0
        };
    let (sin, cos) = input.yaw.sin_cos();
    body.velocity[0] = (sin * input.forward + cos * input.strafe) / length * speed;
    body.velocity[2] = (-cos * input.forward + sin * input.strafe) / length * speed;
    body.velocity[1] = match mode {
        Locomotion::Flying => vertical / length * speed,
        Locomotion::Grounded if input.jump => {
            8.2 * (f32::from(mobility.jump_percent()) / 100.0) - 23.0 * DT
        }
        Locomotion::Grounded | Locomotion::Airborne => (body.velocity[1] - 23.0 * DT).max(-20.0),
    };
    physics::move_character(body, &block_at, actors, equipment, !flying);
}

/// Authoritative movement and prediction share these exact equipment collision shapes.
pub fn step_player_in_grid(
    body: &mut Body,
    input: PlayerInput,
    flying: bool,
    map: &grid::Grid,
    actors: &[[f32; 3]],
) {
    step_player_with_mobility(body, input, flying, map, actors, Mobility::default());
}

pub fn step_player_with_mobility(
    body: &mut Body,
    input: PlayerInput,
    flying: bool,
    map: &grid::Grid,
    actors: &[[f32; 3]],
    mobility: Mobility,
) {
    step_player_with_vehicles(
        body,
        input,
        flying,
        map,
        actors,
        mobility,
        &Default::default(),
    );
}

/// One fixed step for a pedestrian or NPC. Supply nearby actors without
/// the subject or seated drivers, and vehicles covering the entire sweep.
pub fn step_player_with_vehicles(
    body: &mut Body,
    input: PlayerInput,
    flying: bool,
    map: &grid::Grid,
    actors: &[[f32; 3]],
    mobility: Mobility,
    vehicles: &vehicle::pedestrian::VehicleObstacles,
) {
    step_player_with_frontier(
        body,
        input,
        flying,
        map,
        actors,
        mobility,
        vehicle::pedestrian::FrontierObstacles {
            vehicles,
            residents: &[],
        },
    );
}

/// One authoritative or replayed fixed step. Collect frontier obstacles with
/// vehicle::pedestrian::sweep_bounds. Ordinary actors exclude the subject,
/// residents and seated drivers. Only frontier bodies get the archive veto.
pub fn step_player_with_frontier(
    body: &mut Body,
    input: PlayerInput,
    flying: bool,
    map: &grid::Grid,
    actors: &[[f32; 3]],
    mobility: Mobility,
    frontier: vehicle::pedestrian::FrontierObstacles<'_>,
) {
    use vehicle::pedestrian::{equipment_bounds, sweep_bounds, MAX_RISE_SPEED};
    // Do not pass an unbounded upward sweep into the voxel broad phase.
    if !body.velocity[1].is_finite() || body.velocity[1] > MAX_RISE_SPEED {
        return;
    }
    let nearby = equipment_bounds(body);
    let mut shapes: Vec<_> = map
        .equipment
        .candidates(nearby.min, nearby.max)
        .filter(|device| nearby.overlaps(&equipment::bounds(device)))
        .flat_map(equipment::collision_boxes)
        .collect();
    let sweep = sweep_bounds(body);
    shapes.extend(
        frontier
            .vehicles
            .boxes()
            .iter()
            .filter(|shape| sweep.overlaps(shape))
            .copied(),
    );
    let combined;
    let actors = if frontier.residents.is_empty() {
        actors
    } else if actors.is_empty() {
        frontier.residents
    } else {
        combined = [actors, frontier.residents].concat();
        &combined
    };
    let mut next = *body;
    step_with_geometry(
        &mut next,
        input,
        flying,
        |p| map.get(p),
        actors,
        &shapes,
        mobility,
    );
    // Contact skin can round away at large coordinates. Never publish a
    // positive overlap that would make a checkpoint fail its full-box audit.
    if !frontier.intersects(next.position) {
        *body = next;
    }
}

pub fn step_in_grid(body: &mut Body, input: PlayerInput, map: &grid::Grid, actors: &[[f32; 3]]) {
    step_player_in_grid(body, input, false, map, actors);
}

pub fn overlaps_block(position: [f32; 3], cell: [i32; 3], block: u8) -> bool {
    if let Some(parts) = block_parts(block) {
        let body = player_bounds(position);
        parts.iter().any(|part| {
            let (min, max) = part.bounds_at(cell);
            body.overlaps(&equipment::CollisionBox { min, max })
        })
    } else {
        !matches!(block, block::AIR | block::WATER) && overlaps(position, &|p| p == cell)
    }
}

pub fn overlaps_grid(position: [f32; 3], map: &grid::Grid) -> bool {
    if overlaps(position, &|p| {
        let block = map.get(p);
        if block_parts(block).is_some() {
            overlaps_block(position, p, block)
        } else {
            !matches!(block, block::AIR | block::WATER)
        }
    }) {
        return true;
    }
    let body = player_bounds(position);
    map.equipment.candidates(body.min, body.max).any(|device| {
        body.overlaps(&equipment::bounds(device))
            && equipment::collision_boxes(device)
                .iter()
                .any(|shape| body.overlaps(shape))
    })
}

pub fn clear_line_grid(a: [f32; 3], b: [f32; 3], map: &grid::Grid) -> bool {
    clear_line_grid_except(a, b, map, None)
}

fn clear_line_grid_except(
    a: [f32; 3],
    b: [f32; 3],
    map: &grid::Grid,
    ignored: Option<[i32; 3]>,
) -> bool {
    let length = distance(a, b);
    if length < 1e-6 {
        return true;
    }
    let direction = std::array::from_fn(|i| (b[i] - a[i]) / length);
    if equipment::terrain_hit(map, a, direction, length - 1e-4, false, ignored).is_some() {
        return false;
    }
    !map.equipment.candidates(a, b).any(|device| {
        equipment::ray_box(a, direction, equipment::bounds(device))
            .is_some_and(|(t, _)| t < length - 1e-4)
            && equipment::collision_boxes(device).into_iter().any(|shape| {
                equipment::ray_box(a, direction, shape).is_some_and(|(t, _)| t < length - 1e-4)
            })
    })
}

pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub fn clear_line(a: [f32; 3], b: [f32; 3], solid: impl Fn([i32; 3]) -> bool) -> bool {
    let steps = (distance(a, b) / 0.08).ceil().max(1.0) as usize;
    (1..steps).all(|i| {
        let t = i as f32 / steps as f32;
        let p = std::array::from_fn(|j| (a[j] + (b[j] - a[j]) * t).floor() as i32);
        !solid(p)
    })
}

/// Shared interaction rule; the target voxel itself is allowed to terminate sight.
pub fn container_reachable(map: &grid::Grid, feet: [f32; 3], target: [i32; 3]) -> bool {
    targeting::frontier::Obstacles::default().container_reachable(map, feet, target)
}

fn container_visible(
    map: &grid::Grid,
    feet: [f32; 3],
    target: [i32; 3],
    obstacles: targeting::frontier::Obstacles<'_>,
) -> bool {
    let eye = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
    let center = target.map(|v| v as f32 + 0.5);
    let block = map.get(target);
    if !exa_model::valid_position(eye)
        || !container_block(block)
        || distance(eye, center) > exa_model::CONTAINER_REACH
    {
        return false;
    }
    let visible = |point| {
        !obstacles.blocks_line(eye, point) && clear_line_grid_except(eye, point, map, Some(target))
    };
    if let Some((kind, facing)) = furniture(block) {
        // An open shelf can have air at the cell centre. Require a visible
        // solid part even for a direct network request without a client ray.
        return kind.boxes(facing).iter().any(|part| {
            let (min, max) = part.bounds_at(target);
            let point = std::array::from_fn(|i| (min[i] + max[i]) * 0.5);
            visible(point)
        });
    }
    visible(center)
}

/// Traverse voxels along the crosshair ray, stopping at the first solid block.
pub fn targeted_container(
    map: &grid::Grid,
    feet: [f32; 3],
    yaw: f32,
    pitch: f32,
) -> Option<[i32; 3]> {
    targeting::frontier::Obstacles::default().targeted_container(map, feet, yaw, pitch)
}

#[cfg(test)]
mod tests {
    #[test]
    fn actor_bounds_reserve_full_height_and_radius() {
        let feet = [-3.5, 2.2, 6.25];
        let actor = actor_bounds(feet);
        assert_eq!(actor.min, [-3.5 - RADIUS, 2.2, 6.25 - RADIUS]);
        assert_eq!(actor.max, [-3.5 + RADIUS, 2.2 + HEIGHT, 6.25 + RADIUS]);
        assert_eq!(targeting::resident::actor_bounds(feet), actor);

        let terrain = player_bounds(feet);
        assert_eq!(terrain.min, [actor.min[0], 2.2 + 0.001, actor.min[2]]);
        assert_eq!(
            terrain.max,
            [actor.max[0], 2.2 + HEIGHT - 0.001, actor.max[2]]
        );
    }

    #[test]
    fn actor_bounds_allow_face_contact_but_block_strict_overlap() {
        let actor = actor_bounds([0.; 3]);
        for (axis, span) in [2. * RADIUS, HEIGHT, 2. * RADIUS].into_iter().enumerate() {
            let mut other = [0.; 3];
            other[axis] = span;
            assert!(!actor.overlaps(&actor_bounds(other)));
            other[axis] -= 0.0005;
            assert!(actor.overlaps(&actor_bounds(other)));
        }
    }

    #[test]
    fn terrain_tolerates_shallow_overlap_at_feet_and_head_only() {
        for (depth, blocked) in [(0.0005, false), (0.0015, true)] {
            for (y, cell_y) in [(1. - depth, 0), (3. - HEIGHT + depth, 3)] {
                let feet = [0.5, y, 0.5];
                let cell = [0, cell_y, 0];
                let solid = equipment::CollisionBox {
                    min: [0., cell_y as f32, 0.],
                    max: [1., cell_y as f32 + 1., 1.],
                };
                assert!(actor_bounds(feet).overlaps(&solid));
                assert_eq!(overlaps_block(feet, cell, block::STONE), blocked);
            }
        }
        assert!(overlaps_block(
            [1. - RADIUS + 0.0005, 1., 0.5],
            [1, 1, 0],
            block::STONE
        ));
    }

    #[test]
    fn road_tread_requires_contact_known_headroom_and_a_real_riser() {
        use exa_model::block::{AIR, GRAVEL, ROAD_STEP, STONE};
        let mut g = grid::Grid::empty();
        for z in 6..=12 {
            g.set([10, 0, z], GRAVEL);
        }
        g.set([10, 1, 8], GRAVEL);
        let run = |g: &grid::Grid| {
            let mut b = Body {
                position: [10.5, 1., 10.5],
                grounded: true,
                ..Default::default()
            };
            for _ in 0..15 {
                step_in_grid(
                    &mut b,
                    PlayerInput {
                        forward: 1.,
                        ..Default::default()
                    },
                    g,
                    &[],
                );
                assert!(!overlaps_grid(b.position, g));
            }
            b.position
        };
        assert!(run(&g)[2] > 9.28);
        g.set([10, 1, 9], ROAD_STEP + 2);
        assert!(clear_line_grid([10.5, 1.6, 10.5], [10.5, 1.6, 9.1], &g));
        assert!(!clear_line_grid([10.5, 1.2, 10.5], [10.5, 1.2, 9.1], &g));
        assert!(run(&g)[1] > 1.99);
        g.set([10, 3, 9], STONE);
        assert!(run(&g)[2] > 9.78);
        g.set([10, 3, 9], AIR);
        g.set([10, 1, 8], STONE);
        assert!(run(&g)[2] > 9.28);
    }

    #[test]
    fn furniture_gaps_faces_and_reach_share_the_same_parts() {
        use exa_model::{
            block::CHEST,
            furniture::{FurnitureFacing::PosZ, FurnitureKind::*},
        };
        let mut map = grid::Grid::empty();
        let cell = [10, 2, 9];
        let behind = [10, 2, 8];
        let feet = [10.5, 1., 10.5];
        map.set(behind, CHEST);
        map.set(cell, Table.block(PosZ));
        assert_eq!(targeted_container(&map, feet, 0., 0.), Some(behind));
        let eye = [10.5, 2.58, 10.5];
        assert!(clear_line_grid(eye, [10.5, 2.58, 9.], &map));
        // The top is only two sixteenths deep vertically. The ray through a leg
        // is also blocked, including when the ray starts in the same cell.
        assert!(!clear_line_grid([10.5, 2.75, 10.5], [10.5, 2.75, 9.], &map));
        assert!(!clear_line_grid([10.1, 2.58, 9.5], [10.1, 2.58, 9.], &map));
        map.set(cell, Cabinet.block(PosZ));
        assert!(!container_reachable(&map, feet, behind));
        assert_eq!(targeted_container(&map, feet, 0., 0.), Some(cell));
        let hit = equipment::target(&map, feet, 0., 0.).unwrap();
        assert_eq!(hit.normal, [0, 0, 1]);
        assert!((hit.distance - 0.875).abs() < 0.0001);
        map.set(cell, Shelf.block(PosZ));
        assert_eq!(targeted_container(&map, feet, 0., 0.), Some(behind));
        assert!(!overlaps_block([10.5, 2., 9.9], cell, Shelf.block(PosZ)));
        assert!(overlaps_block([10.5, 2., 9.7], cell, Shelf.block(PosZ)));
    }

    #[test]
    fn mobility_bounds_apply_after_diagonal_normalization_and_leave_flight_unchanged() {
        let mut wounds = [Wound::default(); 6];
        wounds[4].damage = 100;
        wounds[5].damage = 100;
        let hurt = Mobility::from_wounds(&wounds);
        assert_eq!((hurt.walk_percent(), hurt.jump_percent()), (40, 88));
        let step = |mobility, flying| {
            let mut b = Body {
                position: [0., 10., 0.],
                grounded: true,
                ..Default::default()
            };
            step_with_geometry(
                &mut b,
                PlayerInput {
                    forward: 1.,
                    strafe: 1.,
                    jump: true,
                    ..Default::default()
                },
                flying,
                |_| 0,
                &[],
                &[],
                mobility,
            );
            b
        };
        assert_eq!(step(hurt, true), step(Mobility::default(), true));
        let healthy = step(Mobility::default(), false);
        let injured = step(hurt, false);
        assert!((injured.velocity[0] / healthy.velocity[0] - 0.4).abs() < 1e-6);
        assert!(injured.velocity[1] > 0. && injured.velocity[1] < healthy.velocity[1]);
    }

    use super::*;
    #[test]
    fn flight_ascends_descends_hovers_accelerates_and_resumes_gravity() {
        let start = Body {
            position: [10.0, 10.0, 10.0],
            ..Default::default()
        };
        let mut b = start;
        step_player_with_actors(
            &mut b,
            PlayerInput {
                jump: true,
                ..Default::default()
            },
            true,
            |_| false,
            &[],
        );
        assert!((b.position[1] - start.position[1] - SPEED * DT).abs() < 0.001);
        let hovering = b.position;
        for _ in 0..30 {
            step_player_with_actors(&mut b, PlayerInput::default(), true, |_| false, &[]);
        }
        assert_eq!(b.position, hovering);
        step_player_with_actors(
            &mut b,
            PlayerInput {
                descend: true,
                sprint: true,
                ..Default::default()
            },
            true,
            |_| false,
            &[],
        );
        assert!((hovering[1] - b.position[1] - 3.0 * SPEED * DT).abs() < 0.001);
        b = start;
        step_player_with_actors(
            &mut b,
            PlayerInput {
                jump: true,
                strafe: 1.0,
                forward: 1.0,
                sprint: true,
                ..Default::default()
            },
            true,
            |_| false,
            &[],
        );
        assert!((distance(start.position, b.position) - 3.0 * SPEED * DT).abs() < 0.001);
        step_player_with_actors(&mut b, PlayerInput::default(), false, |_| false, &[]);
        // Switching mode on the server zeroes velocity; simulate the same transition.
        b.velocity = [0.0; 3];
        let y = b.position[1];
        step_player_with_actors(
            &mut b,
            PlayerInput {
                descend: true,
                sprint: true,
                ..Default::default()
            },
            false,
            |_| false,
            &[],
        );
        assert!(b.position[1] < y);
        assert_eq!(b.velocity[0], 0.0);
    }

    #[test]
    fn accelerated_flight_respects_walls_ceiling_actors_and_unknown_terrain() {
        let mut b = Body {
            position: [0.5, 1.0, 0.5],
            ..Default::default()
        };
        for _ in 0..30 {
            step_player_with_actors(
                &mut b,
                PlayerInput {
                    jump: true,
                    strafe: 1.0,
                    sprint: true,
                    ..Default::default()
                },
                true,
                |p| p[0] >= 2 || p[1] >= 4,
                &[],
            );
        }
        assert!(b.position[0] < 2.0 - RADIUS);
        assert!(b.position[1] < 4.0 - HEIGHT);
        b.position = [0.5, 1.0, 0.5];
        for _ in 0..30 {
            step_player_with_actors(
                &mut b,
                PlayerInput {
                    strafe: 1.0,
                    sprint: true,
                    ..Default::default()
                },
                true,
                |_| false,
                &[[2.0, 1.0, 0.5]],
            );
        }
        assert!(b.position[0] < 2.0 - 2.0 * RADIUS);
        let map = grid::Grid::empty();
        b.position = [63.0, 10.0, 10.0];
        for _ in 0..30 {
            step_player_with_actors(
                &mut b,
                PlayerInput {
                    strafe: 1.0,
                    sprint: true,
                    ..Default::default()
                },
                true,
                |p| map.solid(p),
                &[],
            );
        }
        assert!(b.position[0] < 64.0 - RADIUS);
    }
    #[test]
    fn chest_targeting_stops_at_walls_and_respects_reach() {
        let mut map = grid::Grid::empty();
        map.set([10, 7, 10], exa_model::block::CHEST);
        let feet = [10.5, 7.0, 12.5];
        let pitch = (-1.08f32).atan2(2.0);
        assert_eq!(
            targeted_container(&map, feet, 0.0, pitch),
            Some([10, 7, 10])
        );
        assert_eq!(
            targeted_container(&map, feet, std::f32::consts::PI, pitch),
            None
        );
        map.set([10, 8, 11], exa_model::block::STONE);
        assert_eq!(targeted_container(&map, feet, 0.0, pitch), None);
        assert!(!container_reachable(&map, feet, [10, 7, 10]));
        map.set([10, 8, 11], block::AIR);
        assert!(!container_reachable(&map, [10.5, 7.0, 15.5], [10, 7, 10]));
        assert!(map.solid([10, 7, 10]));
    }
    fn ground(p: [i32; 3]) -> bool {
        p[1] < 0
    }
    fn body() -> Body {
        Body {
            position: [0.5, 0.0, 0.5],
            grounded: true,
            ..Body::default()
        }
    }
    #[test]
    fn continuous_motion_and_diagonal_speed_are_bounded() {
        let mut a = body();
        let mut b = body();
        for _ in 0..30 {
            step(
                &mut a,
                PlayerInput {
                    forward: 1.0,
                    ..Default::default()
                },
                ground,
            );
            step(
                &mut b,
                PlayerInput {
                    forward: 1.0,
                    strafe: 1.0,
                    ..Default::default()
                },
                ground,
            );
        }
        assert!(
            (distance(a.position, body().position) - SPEED).abs() < 0.01,
            "{a:?} {b:?}"
        );
        assert!(
            (distance(a.position, body().position) - distance(b.position, body().position)).abs()
                < 0.01,
            "{a:?} {b:?}"
        );
    }
    #[test]
    fn jump_lands_and_ceiling_and_wall_block_motion() {
        let mut b = body();
        step(
            &mut b,
            PlayerInput {
                jump: true,
                ..Default::default()
            },
            ground,
        );
        let mut peak = b.position[1];
        for _ in 0..90 {
            step(&mut b, PlayerInput::default(), ground);
            peak = peak.max(b.position[1]);
        }
        assert!(peak > 1.1);
        assert!(b.grounded);
        assert!(b.position[1].abs() < 0.01);
        for _ in 0..60 {
            step(
                &mut b,
                PlayerInput {
                    strafe: 1.0,
                    jump: true,
                    ..Default::default()
                },
                |p| ground(p) || p[0] >= 2 || p[1] >= 2,
            );
        }
        assert!(b.position[0] < 1.72);
        assert!(b.position[1] < 0.26);
    }
    #[test]
    fn invalid_input_and_occluded_attacks_are_rejected() {
        let mut b = body();
        let old = b;
        step(
            &mut b,
            PlayerInput {
                yaw: f32::NAN,
                ..Default::default()
            },
            ground,
        );
        assert_eq!(b, old);
        assert!(!clear_line([0.5, 1.0, 0.5], [3.5, 1.0, 0.5], |p| p[0] == 2));
    }
    #[test]
    fn characters_cannot_walk_through_each_other_or_world_bounds() {
        let mut b = body();
        for _ in 0..60 {
            step_with_actors(
                &mut b,
                PlayerInput {
                    strafe: 1.0,
                    ..Default::default()
                },
                ground,
                &[[2.0, 0.0, 0.5]],
            );
        }
        assert!(b.position[0] < 1.43);
        let grid = grid::Grid::empty();
        b.position = [0.5, 10.0, 0.5];
        for _ in 0..60 {
            step(
                &mut b,
                PlayerInput {
                    strafe: -1.0,
                    ..Default::default()
                },
                |p| grid.solid(p),
            );
        }
        assert!(b.position[0] >= RADIUS - 0.001);
        assert!(b.position[1] >= -0.002);
    }
}
pub mod inventory;
