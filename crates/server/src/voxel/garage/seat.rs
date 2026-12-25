//! Live transfers only. Checkpoint projection and disconnect have different
//! fallback rules and must never choose the destination of a normal Leave.
use super::*;
use exa_model::vehicle::VehicleSlot;
use exa_simulation::vehicle::interaction::InteractionError;
use fleet::Change;

#[cfg(test)]
mod tests;

const PROFILE: &str = "当前角色身份或生命状态不符。";

impl VoxelWorld {
    // vehicle_command has already authenticated the envelope, live player
    // and request watermark. Check the same active profile as tick_driver.
    fn seat_user(&self, id: u32) -> Outcome<&Player> {
        let p = &self.players[&id];
        let uuid = p.profile.uuid.ok_or(PROFILE)?;
        if uuid == [0; 16]
            || self
                .players
                .iter()
                .any(|(&other, q)| other != id && q.profile.uuid == Some(uuid))
            || self
                .saved_players
                .get(&uuid)
                .is_some_and(|old| old.uuid != uuid)
            || self.frontier.fleet.tool_owner(&uuid).is_some()
            || !(1..=100).contains(&p.character.hp)
            || p.character.death_cause.is_some()
        {
            return Err(PROFILE);
        }
        self.check_returning_profile(uuid, p.character.life)
            .map_err(|_| PROFILE)?;
        Ok(p)
    }

    pub(super) fn board_vehicle(
        &mut self,
        request: &VehicleRequest,
        target: VehicleTarget,
    ) -> Outcome<Success> {
        let id = request.player_id;
        let p = self.seat_user(id)?;
        let key = access::key(target.id)?;
        if !p.actions.garage.inspected || p.actions.garage.selected != Some(key) {
            return Err("请先检查这辆车。");
        }
        self.available_for_vehicle(id, p)?;
        if self.tick < p.actions.edit_after {
            return Err("操作过快，请稍后重试。");
        }
        if !p.character.body.grounded
            || p.actions.flying
            || p.actions.teleport.is_some()
            || p.connection.pipe_start().is_some()
        {
            return Err("请先落地并结束传送或铺管。");
        }
        let car = self.frontier.fleet.get(key).ok_or(access::UNAVAILABLE)?;
        if car.driver.is_some() || car.state.speed_mm_s() != 0 {
            return Err("车辆有人驾驶或尚未停稳。");
        }
        // Spend one revision here, one for at least one drive step (which
        // may force a stop), and keep the last revision for Leave.
        if car.revision > fleet::MAX_REVISION - 3 {
            return Err("车辆修订余量不足，无法上车。");
        }
        car.assembly
            .check_pedal()
            .map_err(|_| "请先装好并修复车座和前后车轴。")?;

        let feet = p.character.body.position;
        let local = self.vehicle_neighbors(feet, id, Some(key))?;
        let current = VehicleTarget {
            id: car.id.get(),
            revision: car.revision,
        };
        // Board checks the exact revision, ray and Neighborhood::access
        // (dry footing and the whole transfer corridor). Unlike maintenance,
        // the operator vacates their old footprint in this same commit.
        let pose = car.state.pose;
        let intent = local
            .view(&self.terrain)
            .resolve_vehicle(
                feet,
                &request.interaction().ok_or(access::UNAVAILABLE)?,
                Some((current, pose)),
            )
            .map_err(|error| match error {
                InteractionError::Blocked(_) => "请靠近车辆，确认地面干燥且上车通道畅通。",
                _ => access::UNAVAILABLE,
            })?;
        if intent != Intent::Board(current) {
            return Err(access::UNAVAILABLE);
        }
        self.commit_seat(id, key, car.revision, &local.actors, None)
    }

    pub(super) fn leave_vehicle(&mut self, id: u32, requested: u64) -> Outcome<Success> {
        let p = self.seat_user(id)?;
        let fleet = &self.frontier.fleet;
        let key = access::key(requested)?;
        let car = fleet.get(key).ok_or(access::UNAVAILABLE)?;
        if car.driver != Some(id)
            || !fleet
                .driven_by(id)
                .is_some_and(|bound| std::ptr::eq(car, bound))
            || p.character.body.position != car.state.pose.driver_feet()
            || !matches!(car.assembly.durability(VehicleSlot::Seat), Some(1..))
        {
            return Err("你不在这辆车的驾驶座上。");
        }
        if car.state.speed_mm_s() != 0 {
            return Err("请先刹车停稳。");
        }
        // A broken axle must not trap the driver. No aim, selection or
        // edit cooldown is required. Use the live post-drive revision.
        let pose = car.state.pose;
        let local = self.vehicle_neighbors(pose.position(), id, Some(key))?;
        let feet = local
            .view(&self.terrain)
            .exit(pose)
            .map_err(|_| "没有安全的下车位置，请清出通道后重试。")?;
        self.commit_seat(id, key, car.revision, &local.actors, Some(feet))
    }

    fn commit_seat(
        &mut self,
        id: u32,
        key: VehicleId,
        revision: u64,
        actors: &[[f32; 3]],
        exit: Option<[f32; 3]>,
    ) -> Outcome<Success> {
        let p = self.players.get_mut(&id).ok_or(PROFILE)?;
        let (change, message) = match exit {
            Some(_) => (Change::Leave(id), "已安全下车。"),
            None => (Change::Board(id), "已坐上驾驶座。"),
        };
        let receipt = self
            .frontier
            .fleet
            .replace(key, revision, change, &self.terrain, actors)
            .map_err(|_| "车辆或周围环境已变化，请重试。")?;

        // Infallible publication. Reset stride without deleting pending
        // sounds, enemy memory, attack cooldowns or the live sight token.
        p.character.body = Body {
            position: exit.unwrap_or_else(|| receipt.state.pose.driver_feet()),
            velocity: [0.; 3],
            grounded: exit.is_some(),
        };
        p.actions.flying = false;
        p.footsteps(p.character.body.position, false, self.tick);
        // Reuse only the verified FIFO-clear transition. No life change,
        // no change to received or last_seq, no ACK for discarded controls.
        p.connection.inputs.end_life();
        if let Some(dialogue) = &mut p.actions.dialogue {
            dialogue.revoke();
        }
        p.actions.edit_after = p.actions.edit_after.max(self.tick.saturating_add(6));
        self.survival_dirty = true;
        // vehicle_command clears selection and pairs the requested (checked)
        // vehicle ID with this new revision in the owner's private receipt.
        Ok(Success {
            selected: None,
            revision: Some(receipt.revision),
            message,
        })
    }
}
