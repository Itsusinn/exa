use super::*;
use exa_simulation::{
    equipment::CollisionBox,
    vehicle::{service::ServiceRequest, Neighborhood, LENGTH, WIDTH},
};

const UNAVAILABLE: &str = "车辆不可见或已变化，请重新检查。";

pub(super) fn key(id: u64) -> Outcome<VehicleId> {
    VehicleId::new(id).map_err(|_| UNAVAILABLE)
}

impl VoxelWorld {
    pub(super) fn resolve_garage(
        &self,
        request: &VehicleRequest,
    ) -> Outcome<(Intent, Vec<[f32; 3]>)> {
        let id = request.player_id;
        let feet = self.players[&id].body.position;
        if !valid_position(feet) {
            return Err(UNAVAILABLE);
        }
        let fleet = &self.frontier.fleet;
        let target = match request.action {
            VehicleAction::Inspect { id } => Some(key(id)?),
            VehicleAction::Operate { target, .. } => Some(key(target.id)?),
            VehicleAction::PlaceFrame { .. } => None,
            _ => return Err("不支持此车辆操作。"),
        };
        let row = target.and_then(|key| fleet.get(key));
        let current = row.map(|v| {
            (
                VehicleTarget {
                    id: v.id.get(),
                    revision: v.revision,
                },
                v.state.pose,
            )
        });

        // A ray can hit the near corner. Include the entire rotated diagonal,
        // ground-cell snapping, seat, eye height and the radius of a blocker.
        // Roster patrols stay inside home. Query all intersecting columns.
        const RANGE: f32 = BLOCK_REACH + LENGTH + WIDTH + 3.;
        let area = CollisionBox {
            min: feet.map(|v| v - RANGE),
            max: feet.map(|v| v + RANGE),
        };
        let [x0, z0] = column_at(area.min);
        let [x1, z1] = column_at(area.max);
        let mut actors = Vec::new();
        for (&other, p) in &self.players {
            if other != id
                && p.hp > 0
                && Some(other) != row.and_then(|v| v.driver)
                && [0, 2]
                    .iter()
                    .all(|&i| (p.body.position[i] - feet[i]).abs() <= RANGE)
            {
                actors.push(p.body.position);
            }
        }
        actors.extend(self.npcs.nearby(feet, RANGE).map(|(_, n)| n.body.position));
        let roster = self.frontier.roster.as_ref().ok_or("居民状态不可用。")?;
        for actor in roster.nearby((x0..=x1).flat_map(|x| (z0..=z1).map(move |z| [x, z]))) {
            actors.push(
                roster
                    .patrol(actor)
                    .ok_or("居民位置不可用。")?
                    .facts()
                    .position,
            );
        }
        let vehicles: Vec<_> = fleet.obstacles(area, target).collect();
        let near = Neighborhood {
            map: &self.terrain,
            actors: &actors,
            vehicles: &vehicles,
        };
        let intent = near.resolve_vehicle(feet, request, current).map_err(|_| {
            if target.is_some() {
                UNAVAILABLE
            } else {
                "放置点不可见、地面不符或空间不足。"
            }
        })?;

        // The operator is excluded from their own ray, but still occupies
        // space. Fleet::replace checks the full footprint with these actors,
        // live equipment and other vehicles. Only inspection (including
        // publication) and recovery have no such commit-time check.
        actors.push(feet);
        if let Some(v) = row {
            if v.driver.is_some() || v.state.speed_mm_s() != 0 {
                return Err("车辆有人驾驶或尚未停稳。");
            }
            if matches!(
                intent,
                Intent::Inspect(_)
                    | Intent::Service {
                        request: ServiceRequest::RecoverFrame,
                        ..
                    }
            ) {
                Neighborhood {
                    map: &self.terrain,
                    actors: &actors,
                    vehicles: &vehicles,
                }
                .check(v.state.pose, false)
                .map_err(|_| "车身被阻挡或支承不足。")?;
            }
        }
        Ok((intent, actors))
    }
}
