//! Resolve the active hotbar item for both local previews and authoritative edit requests.
use super::*;
use exa_simulation::equipment::Placement;

#[cfg(test)]
mod tests;

/// What was enqueued for this click. The server still decides whether the edit succeeds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SubmittedEdit {
    Block {
        target: [i32; 3],
        face: [i32; 3],
        place: bool,
        yaw: f32,
    },
    Equipment,
}

/// Local edit rejections that the HUD can explain before the next snapshot.
#[derive(Debug, PartialEq, Eq)]
pub enum EditFailure {
    MissingDesign,
    NoTarget,
    Action(ActionFailure),
}

impl From<EditFailure> for ActionFailure {
    fn from(reason: EditFailure) -> Self {
        match reason {
            EditFailure::MissingDesign => Self::NotSent("请按 J 准备塔体设计并用于建造。".into()),
            EditFailure::NoTarget => Self::NotSent("未瞄准可操作的方块。".into()),
            EditFailure::Action(error) => error,
        }
    }
}

impl Session {
    pub fn selected_equipment(&self) -> Option<EquipmentKind> {
        self.model
            .inventory
            .slots
            .get(self.model.inventory.selected as usize)
            .and_then(Option::as_ref)
            .and_then(|item| EquipmentKind::from_item(&item.item_id))
    }

    /// The rack has two horizontal poses. Other tools cycle through all their axes.
    pub fn placement_axis(&self, kind: EquipmentKind) -> u8 {
        if kind == EquipmentKind::PipeRack && self.equipment_axis != 2 {
            0
        } else {
            self.equipment_axis % kind.axis_count()
        }
    }

    fn selected_placement(&self) -> Result<Option<Placement>, EditFailure> {
        let Some(kind) = self.selected_equipment() else {
            return Ok(None);
        };
        let column_design = if kind.is_column() {
            Some(
                self.column_design
                    .clone()
                    .ok_or(EditFailure::MissingDesign)?,
            )
        } else {
            None
        };
        Ok(Some(Placement {
            kind,
            axis: self.placement_axis(kind),
            tank_size: matches!(kind, EquipmentKind::Tank | EquipmentKind::Vessel)
                .then_some(self.tank_size),
            column_design,
        }))
    }

    pub fn block_target(&self, yaw: f32, pitch: f32) -> Option<[i32; 3]> {
        exa_simulation::targeting::target_block(
            &self.model.terrain,
            self.model.body.position,
            yaw,
            pitch,
        )
        .map(|hit| hit.position)
    }

    pub fn edit_block(&mut self, yaw: f32, pitch: f32, place: bool) {
        let result = self.send_edit(yaw, pitch, place);
        self.report_action(result);
    }

    /// Use the same rejection messages as `edit_block`. For action-specific feedback use [`Self::try_edit`].
    pub fn send_edit(
        &mut self,
        yaw: f32,
        pitch: f32,
        place: bool,
    ) -> Result<SubmittedEdit, ActionFailure> {
        self.try_edit(yaw, pitch, place).map_err(Into::into)
    }

    /// Preserve the reason for an unsent edit until the HUD chooses its feedback.
    pub fn try_edit(
        &mut self,
        yaw: f32,
        pitch: f32,
        place: bool,
    ) -> Result<SubmittedEdit, EditFailure> {
        let placement = if place {
            self.selected_placement()?
        } else {
            None
        };
        if !self.model.ready || self.demo() {
            return Err(EditFailure::Action(ActionFailure::Unavailable));
        }
        let hit = equipment::target(&self.model.terrain, self.model.body.position, yaw, pitch);
        if let Some(hit) = hit {
            let command = if place {
                placement.map(|selection| EquipmentCommand::Place {
                    target: hit.position,
                    yaw,
                    pitch,
                    kind: selection.kind,
                    axis: selection.axis,
                    tank_size: selection.tank_size,
                    column_design: selection.column_design,
                    inventory_revision: self.model.inventory.revision,
                    slot: self.model.inventory.selected,
                })
            } else {
                hit.equipment
                    .and_then(|id| self.model.terrain.equipment.get(&id))
                    .map(|device| EquipmentCommand::Remove {
                        id: device.id,
                        revision: device.revision,
                        yaw,
                        pitch,
                        inventory_revision: self.model.inventory.revision,
                    })
            };
            if let Some(command) = command {
                self.send_equipment(command).map_err(EditFailure::Action)?;
                return Ok(SubmittedEdit::Equipment);
            }
        }
        let Some(hit) = hit.filter(|hit| hit.equipment.is_none()) else {
            // No edit packet will reach the server for an empty ray.
            if let Some(rest) = self.model.survival.as_ref().and_then(|s| s.needs.rest) {
                let _ = self.send_needs(NeedsAction::CancelRest {
                    action_id: rest.action_id,
                });
            }
            if let Some(d) = self.model.survival.as_ref().and_then(|s| s.needs.dressing) {
                let _ = self.send_needs(NeedsAction::CancelBandage {
                    action_id: d.action_id,
                });
            }
            return Err(match self.interrupt_craft_for_edit() {
                Ok(()) => EditFailure::NoTarget,
                Err(error) => EditFailure::Action(ActionFailure::NotSent(error.to_string())),
            });
        };
        let target = hit.position;
        let command = BlockEdit {
            target,
            expected: self.model.terrain.get(target),
            yaw,
            pitch,
            place,
            slot: self.model.inventory.selected,
            inventory_revision: self.model.inventory.revision,
        };
        self.enqueue(ClientMessage::EditBlock(self.life_generation(), command))
            .map_err(EditFailure::Action)?;
        Ok(SubmittedEdit::Block {
            target,
            face: hit.normal,
            place,
            yaw,
        })
    }

    pub fn equipment_target(&self, yaw: f32, pitch: f32) -> Option<&Equipment> {
        if !self.model.ready || self.demo() {
            return None;
        }
        let hit = equipment::target(&self.model.terrain, self.model.body.position, yaw, pitch)?;
        self.model.terrain.equipment.get(&hit.equipment?)
    }

    /// Local feedback only: the server repeats all reach, occupancy and inventory checks.
    pub fn equipment_preview(&self, yaw: f32, pitch: f32) -> Option<(Equipment, &'static str)> {
        let hit = equipment::target(&self.model.terrain, self.model.body.position, yaw, pitch)?;
        self.equipment_preview_at(hit)
    }

    /// Reuse a current-frame static hit without changing placement or authorizing an edit.
    pub fn equipment_preview_at(
        &self,
        hit: equipment::WorldHit,
    ) -> Option<(Equipment, &'static str)> {
        if !self.model.ready || self.demo() {
            return None;
        }
        let placement = self.selected_placement().ok().flatten()?;
        let device = placement.at(hit, 1, 0);
        let reason = self.placement_obstruction(&device);
        Some((device, reason))
    }

    fn placement_obstruction(&self, device: &Equipment) -> &'static str {
        if !device.valid() {
            return "超出世界边界";
        }
        let footprint = equipment::Footprint::of(device);
        if footprint.cells().any(|p| self.model.terrain.get(p) != AIR) {
            return "位置被占用或尚未加载";
        }
        if self.model.terrain.equipment.conflicts(device) {
            return "位置已有设备";
        }
        let boxes = equipment::collision_boxes(device);
        let overlaps = |feet| {
            let actor = exa_simulation::actor_bounds(feet);
            boxes.iter().any(|bounds| bounds.overlaps(&actor))
        };
        if overlaps(self.model.body.position)
            || self
                .model
                .actors
                .iter()
                .any(|a| a.id != self.model.player_id && overlaps(a.position))
        {
            return "位置与角色重叠";
        }
        if self.model.ground_view().occupies(footprint) {
            return "请先拾取地面物品";
        }
        ""
    }
}
