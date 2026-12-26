//! Cache the temporary route by endpoints, terrain and equipment geometry.
use super::*;
use exa_simulation::pipe_route;

impl Session {
    pub(super) fn discard_pipe_plan(&mut self) {
        self.pipe_plan.clear();
        self.pipe_plan_key = None;
        self.pipe_plan_revision = self.pipe_plan_revision.wrapping_add(1);
    }

    fn nearby_start_revision(&self, start: PipeAnchor) -> Option<u64> {
        let device = self.model.terrain.equipment.get(&start.id)?;
        let ports = equipment::ports(device);
        let port = ports.get(usize::from(start.port))?;
        let distance = exa_simulation::distance(port.position, self.model.body.position);
        (distance <= PIPE_START_RANGE).then_some(device.revision)
    }

    pub fn update_pipe_route(&mut self, yaw: f32, pitch: f32) {
        if !self.pipe_mode() {
            return;
        }
        if !self.model.ready
            || self.model.hp <= 0
            || self.selected_equipment() != Some(EquipmentKind::Pipe)
        {
            self.cancel_pipe_route();
            return;
        }
        let start = if let Some(anchor) = self.pipe_start() {
            let Some(revision) = self.nearby_start_revision(anchor) else {
                self.cancel_pipe_route();
                return;
            };
            Some((anchor, revision))
        } else {
            None
        };
        // Keep the submitted preview visible while waiting for the authority.
        if self.pipe_pending().is_some() {
            return;
        }
        let target =
            pipe_route::resolve_anchor(&self.model.terrain, self.model.body.position, yaw, pitch);
        self.pipe_target = target.as_ref().ok().copied();
        let Some((start, revision)) = start else {
            return;
        };
        match target {
            Ok(end) => self.preview_pipe_plan(start, revision, end),
            Err(error) => {
                if self.pipe_plan.is_empty() {
                    self.pipe_plan_key = None;
                } else {
                    self.discard_pipe_plan();
                }
                self.pipe_status = error;
            }
        }
    }

    fn preview_pipe_plan(
        &mut self,
        start: PipeAnchor,
        observed_start_revision: u64,
        end: PipeAnchor,
    ) {
        let key = PipePlanKey {
            start,
            observed_start_revision,
            end,
            terrain: self.model.revision,
            geometry: self.model.equipment_geometry_revision,
        };
        if self.pipe_plan_key.as_ref() == Some(&key) {
            return;
        }
        self.discard_pipe_plan();
        self.pipe_plan_key = Some(key);
        match pipe_route::plan(&self.model.terrain, start, end).and_then(|cells| {
            let ends = pipe_route::validate(&self.model.terrain, start, end, &cells)?;
            Ok(cells.into_iter().zip(ends).collect::<Vec<_>>())
        }) {
            Ok(plan) => {
                self.pipe_status = if plan.is_empty() {
                    "两个接口已相接，无需新管段。".into()
                } else {
                    format!("铺管：{} 段，右键提交；Esc / P 取消。", plan.len())
                };
                self.pipe_plan = plan;
            }
            Err(error) => self.pipe_status = error,
        }
    }
}
