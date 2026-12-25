//! One synchronous world transaction. The session supplies the authenticated
//! connection ID separately from the untrusted D1 record.
use super::*;
use exa_protocol::vehicle::{
    VehicleAction, VehicleCargo, VehicleRequest, VehicleResult, VehicleTarget,
};
use exa_simulation::vehicle::interaction::Intent;
use fleet::VehicleId;

mod access;
mod commit;
pub(super) mod neighbors;
mod seat;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Session {
    selected: Option<VehicleId>,
    // Placement also selects a car for maintenance. Boarding requires Inspect.
    inspected: bool,
    reply: Option<VehicleResult>,
}

impl Session {
    pub(super) fn revoke(&mut self) {
        self.selected = None;
        self.inspected = false;
    }
}

type Outcome<T> = std::result::Result<T, &'static str>;

struct Success {
    selected: Option<VehicleId>,
    revision: Option<u64>,
    message: &'static str,
}

impl Success {
    fn live(id: VehicleId, revision: u64, message: &'static str) -> Self {
        Self {
            selected: Some(id),
            revision: Some(revision),
            message,
        }
    }
}

impl VoxelWorld {
    fn vehicle_user(&self, id: u32) -> Option<&Player> {
        let p = self.players.get(&id)?;
        (self.mode == GameMode::Survival
            && p.profile.uuid.is_some()
            && !p.connection.tx.is_closed()
            && p.character.hp > 0
            && p.life_phase() == LifePhase::Alive)
            .then_some(p)
    }

    /// Private, for the authenticated connection only. No replay or invalid
    /// envelope can erase a failure or advance the independent watermark.
    pub fn vehicle_result(&self, id: u32) -> Option<&VehicleResult> {
        self.vehicle_user(id)?.actions.garage.reply.as_ref()
    }

    pub fn vehicle_command(&mut self, id: u32, request: VehicleRequest) {
        let Some(p) = self.vehicle_user(id) else {
            return;
        };
        if !request.valid()
            || request.player_id != id
            || request.generation != p.character.life.generation
            || p.actions
                .garage
                .reply
                .as_ref()
                .is_some_and(|r| r.request_id >= request.request_id)
        {
            return;
        }
        let result = self.apply_vehicle(&request);
        let p = self.players.get_mut(&id).expect("authenticated connection");
        let session = &mut p.actions.garage;
        let requested = match request.action {
            VehicleAction::Inspect { id } | VehicleAction::Leave { id } => Some(id),
            VehicleAction::Operate { target, .. } | VehicleAction::Board { target } => {
                Some(target.id)
            }
            _ => None,
        };
        let success = result.is_ok();
        let (id, revision, message) = match result {
            Ok(done) => {
                if let Some(selected) = done.selected {
                    if let Some(dialogue) = &mut p.actions.dialogue {
                        dialogue.revoke();
                    }
                    session.inspected = match request.action {
                        VehicleAction::Inspect { id } => id == selected.get(),
                        VehicleAction::Operate { target, .. } => {
                            session.inspected
                                && session.selected == Some(selected)
                                && target.id == selected.get()
                        }
                        _ => false,
                    };
                    session.selected = Some(selected);
                } else {
                    session.revoke();
                }
                (
                    done.selected.map(VehicleId::get).or(requested),
                    done.revision,
                    done.message,
                )
            }
            Err(message) => (requested, None, message),
        };
        session.reply = Some(VehicleResult {
            request_id: request.request_id,
            success,
            id,
            revision,
            message: message.into(),
        });
    }

    fn available_for_vehicle(&self, id: u32, p: &Player) -> Outcome<()> {
        if self.frontier.fleet.driven_by(id).is_some() {
            return Err("驾驶中不能维护车辆。");
        }
        if p.actions.open_container.is_some()
            || p.actions.rest.is_some()
            || p.actions.dressing.is_some()
            || p.actions.craft_action.is_some()
        {
            return Err("请先关闭容器或结束当前动作。");
        }
        Ok(())
    }

    fn apply_vehicle(&mut self, request: &VehicleRequest) -> Outcome<Success> {
        let id = request.player_id;
        let p = &self.players[&id];
        match request.action {
            VehicleAction::Close => {
                return Ok(Success {
                    selected: None,
                    revision: None,
                    message: "已关闭车辆面板。",
                })
            }
            VehicleAction::Board { target } => return self.board_vehicle(request, target),
            VehicleAction::Leave { id: vehicle } => return self.leave_vehicle(id, vehicle),
            VehicleAction::Operate { target, .. }
                if p.actions.garage.selected.map(VehicleId::get) != Some(target.id) =>
            {
                return Err("请先检查这辆车。")
            }
            _ => {}
        }
        self.available_for_vehicle(id, p)?;
        if self.tick < p.actions.edit_after {
            return Err("操作过快，请稍后重试。");
        }
        let (intent, actors) = self.resolve_garage(request)?;
        if let Intent::Inspect(target) = intent {
            return Ok(Success::live(
                access::key(target.id)?,
                target.revision,
                "已选中车辆。",
            ));
        }
        let edit_after = self.tick.checked_add(6).ok_or("操作时间已耗尽。")?;
        let prepared = self.prepare_vehicle(id, intent)?;
        let done = self.commit_vehicle(id, prepared, &actors, edit_after)?;
        self.survival_dirty = true;
        Ok(done)
    }

    /// Refresh only for this owner before publishing. The live gaze comes
    /// from movement inputs. Never substitute the refreshed revision into a
    /// pending operation. Once revoked, access requires a new inspection.
    pub fn vehicle_cargo(&mut self, id: u32) -> Option<VehicleCargo> {
        let selected = self.players.get(&id)?.actions.garage.selected?;
        let view = self.current_cargo(id, selected);
        if view.is_none() {
            self.players.get_mut(&id)?.actions.garage.revoke();
        }
        view
    }

    fn current_cargo(&self, id: u32, selected: VehicleId) -> Option<VehicleCargo> {
        let p = self.vehicle_user(id)?;
        self.available_for_vehicle(id, p).ok()?;
        let query = VehicleRequest {
            player_id: id,
            generation: p.character.life.generation,
            request_id: 1,
            yaw: p.character.yaw,
            pitch: p.character.pitch,
            action: VehicleAction::Inspect { id: selected.get() },
        };
        let (Intent::Inspect(target), _) = self.resolve_garage(&query).ok()? else {
            return None;
        };
        let row = self.frontier.fleet.get(selected)?;
        Some(VehicleCargo {
            target,
            slots: (row.assembly.cargo_slots() != 0).then(|| row.cargo.clone()),
        })
    }
}
