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
    selection: Selection,
    reply: Option<VehicleResult>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Selection {
    #[default]
    Closed,
    Maintenance(VehicleId),
    Inspected(VehicleId),
}

impl Selection {
    fn vehicle(self) -> Option<VehicleId> {
        match self {
            Self::Closed => None,
            Self::Maintenance(id) | Self::Inspected(id) => Some(id),
        }
    }

    // Only inspection grants boarding. A successful edit can preserve it
    // for this vehicle, but placing a new frame never transfers it.
    fn after_success(self, action: VehicleAction, selected: Option<VehicleId>) -> Self {
        let Some(id) = selected else {
            return Self::Closed;
        };
        match action {
            VehicleAction::Inspect { id: target } if target == id.get() => Self::Inspected(id),
            VehicleAction::Operate { target, .. }
                if target.id == id.get() && self == Self::Inspected(id) =>
            {
                self
            }
            _ => Self::Maintenance(id),
        }
    }
}

impl Session {
    // A rejection advances only the receipt.
    fn record(&mut self, request: &VehicleRequest, result: Outcome<Success>) {
        let requested = request.action.requested_id();
        let success = result.is_ok();
        let (id, revision, message) = match result {
            Ok(done) => {
                self.selection = self.selection.after_success(request.action, done.selected);
                (
                    done.selected.map(VehicleId::get).or(requested),
                    done.revision,
                    done.message,
                )
            }
            Err(message) => (requested, None, message),
        };
        self.reply = Some(VehicleResult {
            request_id: request.request_id,
            success,
            id,
            revision,
            message: message.into(),
        });
    }

    pub(super) fn revoke(&mut self) {
        self.selection = Selection::Closed;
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
        p.connected_survivor_uuid(self.mode)?;
        Some(p)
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
        if result.as_ref().is_ok_and(|done| done.selected.is_some()) {
            if let Some(dialogue) = &mut p.actions.dialogue {
                dialogue.revoke();
            }
        }
        p.actions.garage.record(&request, result);
    }

    fn available_for_vehicle(&self, id: u32, p: &Player) -> Outcome<()> {
        if self.frontier.fleet.driven_by(id).is_some() {
            return Err("驾驶中不能维护车辆。");
        }
        if !p.actions.available_for_interaction() {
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
                if p.actions.garage.selection.vehicle().map(VehicleId::get) != Some(target.id) =>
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
        self.commit_vehicle(id, intent, &actors, edit_after)
    }

    /// Refresh only for this owner before publishing. The live gaze comes
    /// from movement inputs. Never substitute the refreshed revision into a
    /// pending operation. Once revoked, access requires a new inspection.
    pub fn vehicle_cargo(&mut self, id: u32) -> Option<VehicleCargo> {
        let selected = self.players.get(&id)?.actions.garage.selection.vehicle()?;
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
