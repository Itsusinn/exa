//! Resolve live endpoints and revoke unusable starts before processing requests.
use super::*;
use exa_simulation::{
    equipment::EquipmentPort,
    pipe_route::{self, AnchorError},
};

const NO_ANCHOR: &str = "no loaded pipe anchor in sight";

impl VoxelWorld {
    pub(super) fn aimed_pipe_anchor(
        &self,
        player: u32,
        feet: [f32; 3],
        yaw: f32,
        pitch: f32,
    ) -> Result<PipeAnchor> {
        self.frontier
            .with_interaction(self.mode, player, feet, |view| {
                pipe_route::resolve_anchor_with_obstacles(&self.terrain, feet, yaw, pitch, view)
                    .map_err(|reason| match reason.as_str() {
                        NO_ANCHOR => self.construction_miss(feet, yaw, pitch, NO_ANCHOR),
                        "selected pipe port is obstructed" => {
                            anyhow::anyhow!("所选接口被车辆、驾驶员或居民挡住。")
                        }
                        // The client translates the remaining keys verbatim.
                        _ => anyhow::Error::msg(reason),
                    })
            })
            .context(NO_ANCHOR)?
    }

    pub(super) fn open_pipe_port(&self, anchor: PipeAnchor) -> Result<EquipmentPort> {
        pipe_route::anchor_port(&self.terrain, anchor).map_err(|error| {
            anyhow::Error::msg(match error {
                AnchorError::Unloaded => "铺管端点设备已移除。",
                AnchorError::Changed => "铺管端点设备已变化。",
                AnchorError::MissingPort => "铺管端口不存在。",
                AnchorError::Connected => "铺管端口已经连接。",
            })
        })
    }

    pub(in crate::voxel) fn expire_pipe_starts(&mut self) {
        let expired: Vec<_> = self
            .players
            .iter()
            .filter_map(|(&id, p)| {
                let anchor = p.connection.pipe_start()?;
                let expired = p.character.hp <= 0
                    || match pipe_route::anchor_port(&self.terrain, anchor) {
                        Err(_) => true,
                        Ok(port) => {
                            distance(p.character.body.position, port.position) > PIPE_START_RANGE
                        }
                    };
                expired.then_some(id)
            })
            .collect();
        // A failed cancellation can remove a player, so finish scanning first.
        for id in expired {
            self.cancel_pipe_start(id, "铺管起点已失效或距离过远。");
        }
    }
}
