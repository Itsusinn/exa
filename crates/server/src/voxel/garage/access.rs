use super::*;
use exa_simulation::vehicle::service::ServiceRequest;

pub(super) const UNAVAILABLE: &str = "车辆不可见或已变化，请重新检查。";

pub(super) fn key(id: u64) -> Outcome<VehicleId> {
    VehicleId::new(id).map_err(|_| UNAVAILABLE)
}

impl VoxelWorld {
    pub(super) fn resolve_garage(
        &self,
        request: &VehicleRequest,
    ) -> Outcome<(Intent, Vec<[f32; 3]>)> {
        let id = request.player_id;
        let feet = self
            .players
            .get(&id)
            .ok_or(UNAVAILABLE)?
            .character
            .body
            .position;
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

        let mut neighbors = self.vehicle_neighbors(feet, id, target)?;
        let near = neighbors.view(&self.terrain);
        let intent = near
            .resolve_vehicle(feet, &request.interaction().ok_or(UNAVAILABLE)?, current)
            .map_err(|_| {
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
        neighbors.actors.push(feet);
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
                neighbors
                    .view(&self.terrain)
                    .check(v.state.pose, false)
                    .map_err(|_| "车身被阻挡或支承不足。")?;
            }
        }
        Ok((intent, neighbors.actors))
    }
}
