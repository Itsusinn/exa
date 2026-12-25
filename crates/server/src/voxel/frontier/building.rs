//! Preflight only the changed physical facts. Existing reservations have
//! already passed admission and do not move during a construction command.
use super::*;
use exa_simulation::{
    equipment::{bounds, CollisionBox},
    vehicle::Neighborhood,
};
use survivors::patrol::standing_cells;

#[cfg(test)]
mod tests;

impl VoxelWorld {
    pub(in crate::voxel) fn check_frontier_edit(&self, cell: [i32; 3], block: u8) -> Result<()> {
        let area = CollisionBox {
            min: cell.map(|n| n as f32),
            max: cell.map(|n| (n + 1) as f32),
        };
        self.check_resident_space(area)?;
        let fleet = &self.frontier.fleet;
        if fleet.all().len() == 0 {
            return Ok(());
        }

        // Invert ground::surface's floor(anchor.y) - 2 lower bound.
        // The edited cell may sit a full metre below the highest tread.
        let mut query = area;
        query.max[1] += 2.;
        for vehicle in fleet.nearby(query) {
            let pose = vehicle.state.pose;
            let mut affected = pose.bounds();
            affected.min[1] = affected.min[1].floor() - 2.;
            for rider in vehicle.occupancy().skip(1) {
                affected.max[1] = affected.max[1].max(rider.max[1]);
            }
            if !area.overlaps(&affected) {
                continue;
            }
            // Driver is centred within the body footprint. Only terrain
            // changes; unchanged actors, vehicles and devices cannot create
            // a new conflict at this same pose. Never settle to another Y.
            let mut map = local_terrain(&self.terrain, affected);
            map.set(cell, block);
            Neighborhood {
                map: &map,
                actors: &[],
                vehicles: &[],
            }
            .check(pose, vehicle.driver.is_some())
            .map_err(|_| anyhow::anyhow!("不能破坏车辆支撑或占用车辆空间。"))?;
        }
        Ok(())
    }

    pub(in crate::voxel) fn check_frontier_device(
        &self,
        device: &Equipment,
        shapes: &[CollisionBox],
    ) -> Result<()> {
        let area = bounds(device);
        self.check_resident_space(area)?;
        let fleet = &self.frontier.fleet;
        anyhow::ensure!(
            fleet.all().len() == 0
                || !fleet
                    .obstacles(area, None)
                    .any(|b| shapes.iter().any(|shape| shape.overlaps(&b))),
            "设备与车辆或驾驶员重叠。"
        );
        Ok(())
    }

    // All callers either remove a solid voxel or fill AIR. In a valid
    // walkable column the only possible removal here is its wooden floor.
    // Filling either AIR cell breaks walkable/no_device even for a thin pipe.
    // Device bounds are exactly the rectangular occupied_cells, not shapes.
    fn check_resident_space(&self, area: CollisionBox) -> Result<()> {
        let Some(roster) = self.frontier.roster.as_ref().filter(|r| !r.is_empty()) else {
            return Ok(());
        };
        let [x0, z0] = column_at(area.min);
        let [x1, z1] = [0, 2].map(|i| (area.max[i] as i32 - 1).div_euclid(CHUNK_EDGE));
        let columns = (x0..=x1).flat_map(|x| (z0..=z1).map(move |z| [x, z]));
        for id in roster.nearby(columns) {
            let patrol = roster.patrol(id).context("居民状态不可用。")?;
            anyhow::ensure!(
                !standing_cells(patrol.facts().position).any(|[x, y, z]| {
                    (y - 1..=y + 1).any(|h| area.contains([x as f32, h as f32, z as f32]))
                }),
                "不能破坏居民脚下的地板或占用站立空间。"
            );
        }
        Ok(())
    }
}

// At most two sections per axis. Share their Arcs until Grid::set isolates
// the edited section; missing sections remain unknown.
fn local_terrain(source: &Grid, area: CollisionBox) -> Grid {
    let first = Grid::origin(area.min.map(|v| v.floor() as i32));
    let last = Grid::origin(area.max.map(|v| v.ceil() as i32 - 1));
    let axis = |i: usize| (first[i]..=last[i]).step_by(CHUNK_EDGE as usize);
    let mut map = Grid::unknown();
    for x in axis(0) {
        for z in axis(2) {
            for y in axis(1) {
                let origin = [x, y, z];
                if let Some(section) = source.blocks.get(&origin) {
                    map.blocks.insert(origin, section.clone());
                }
            }
        }
    }
    map
}
