//! Cache the temporary route by endpoints, terrain and equipment geometry.
use super::*;
use exa_simulation::pipe_route;

impl Session {
    pub(super) fn discard_pipe_plan(&mut self) {
        self.pipe_plan.clear();
        self.pipe_plan_key = None;
        self.pipe_plan_revision = self.pipe_plan_revision.wrapping_add(1);
    }

    fn pipe_start_lost(&self, start: PipeAnchor) -> bool {
        let Some(device) = self.model.terrain.equipment.get(&start.id) else {
            return true;
        };
        equipment::ports(device)
            .get(usize::from(start.port))
            .is_none_or(|port| {
                exa_simulation::distance(port.position, self.model.body.position) > PIPE_START_RANGE
            })
    }

    pub fn update_pipe_route(&mut self, yaw: f32, pitch: f32) {
        if !self.pipe_mode() {
            return;
        }
        if !self.model.ready
            || self.model.hp <= 0
            || self.selected_equipment() != Some(EquipmentKind::Pipe)
            || self
                .pipe_start()
                .is_some_and(|start| self.pipe_start_lost(start))
        {
            self.cancel_pipe_route();
            return;
        }
        // Keep the submitted preview visible while waiting for the authority.
        if self.pipe_pending().is_some() {
            return;
        }
        let target =
            pipe_route::resolve_anchor(&self.model.terrain, self.model.body.position, yaw, pitch);
        self.pipe_target = target.as_ref().ok().copied();
        let Some(start) = self.pipe_start() else {
            return;
        };
        match target {
            Ok(end) => self.preview_pipe_plan(start, end),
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

    fn preview_pipe_plan(&mut self, start: PipeAnchor, end: PipeAnchor) {
        let key = PipePlanKey {
            start,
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
