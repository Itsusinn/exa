use super::{Frame, Ground, Instance, Source};
use glam::Vec3;

pub const MAX_CANDIDATES: usize = 16;

/// 仅用于拾取反馈。即使共用兜底外观，核账仍需要原物品键和原显示名。
#[derive(Debug)]
pub struct Candidate {
    epoch: u64,
    pub instance: Instance,
    pub item_id: String,
    pub label: String,
}

impl Ground {
    /// 只在开始观察拾取时调用。第 17 件即放弃反馈，绝不能据此阻止发送命令。
    pub fn candidates(&self, frame: &Frame<'_>) -> Option<Vec<Candidate>> {
        let (source, changed) = Source::read(frame)?;
        let m = frame.world;
        if frame.demo || m.dead() || self.source != Some(source) || changed != self.changed {
            return None;
        }
        let body = Vec3::from(m.body.position);
        let mut found = Vec::new();
        for row in m.ground_items() {
            if body.distance(Vec3::from(row.position)) < 2.0 {
                if found.len() == MAX_CANDIDATES {
                    return None;
                }
                found.push(Candidate {
                    epoch: self.epoch,
                    instance: row.into(),
                    item_id: row.item_id.clone(),
                    label: m.item_label(&row.item_id).to_owned(),
                });
            }
        }
        Some(found)
    }

    /// None 表示观察已失效。消失只是必要条件，仍须核对本人日志、背包版本和数量。
    pub fn disappeared(&self, candidate: &Candidate) -> Option<bool> {
        (candidate.epoch == self.epoch).then(|| self.get(candidate.instance.id).is_none())
    }
}
