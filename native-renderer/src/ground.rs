//! 每个 Host 的当前区域一份缓存。只读完整发布的世界，动画时间由绘制端统一提供。
use exa_client::session::Model;
use exa_native_client::{Flow, Frame};
use exa_protocol::{frontier::ground::INLINE_LIMIT, CharacterLife, GroundItem3d, RemainsView};
use std::sync::atomic::{AtomicU64, Ordering};

mod batches;
mod pickup;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "gpu"))]
pub(crate) use tests::fixture;

use batches::Groups;
pub use batches::{Batch, Patch};
pub use pickup::{Candidate, MAX_CANDIDATES};

/// 物件原点，不含自转、模型中心和浮动偏移。每个 ID 独占一行。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub position: [f32; 3],
    pub id: u32,
}

impl From<&GroundItem3d> for Instance {
    fn from(row: &GroundItem3d) -> Self {
        Self {
            position: row.position,
            id: row.id,
        }
    }
}

fn kind<'a>(model: &Model, key: &'a str) -> &'a str {
    if model
        .item_registry
        .as_ref()
        .is_some_and(|r| r.get(key).is_some())
    {
        key
    } else {
        "unknown"
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Source {
    session: u64,
    connection: Option<u64>,
    player: u32,
    life: Option<CharacterLife>,
}

impl Source {
    fn read(frame: &Frame<'_>) -> Option<(Self, Option<u64>)> {
        let m = frame.world;
        if frame.flow != Flow::World || !m.ready || m.player_id == 0 {
            return None;
        }
        let changed = match (
            frame.demo,
            frame.connected,
            frame.frontier_source,
            m.online(),
        ) {
            (true, false, None, None) => None,
            (false, true, Some(connection), Some(s))
                if !s.failed()
                    && s.source().connection == connection
                    && s.source().player_id == m.player_id =>
            {
                Some(s.ground_changed_at()?)
            }
            _ => return None,
        };
        Some((
            Self {
                session: frame.generation,
                connection: frame.frontier_source,
                player: m.player_id,
                life: m.survival.as_ref().map(|v| v.life),
            },
            changed,
        ))
    }
}

// 帧号、地面戳和玩家号都可能在另一个会话复用。
fn serial() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// 由绘制端在两组资源都成功交接后保存，设备丢失时丢弃。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revision {
    drops: u64,
    bags: u64,
}

#[derive(Debug, PartialEq)]
pub enum Drops<'a> {
    Keep,
    /// 清除旧逐件和批绘资源，再按当前投影安装。允许为空。
    Replace,
    /// 仅相邻批绘版本，按顺序执行。
    Patch(&'a [Patch]),
}

pub struct Changes<'a> {
    pub drops: Drops<'a>,
    pub replace_remains: bool,
}

/// 仅统计本次地面投影，遗物独立比较。移除时比较旧 ID 序列，跳过重新分类。
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Work {
    pub compared: usize,
    pub built: usize,
    pub removed: usize,
}

#[derive(Default)]
pub struct Ground {
    source: Option<Source>,
    epoch: u64,
    changed: Option<u64>,
    singles: Vec<(String, Instance)>,
    groups: Groups,
    remains: Vec<RemainsView>,
    previous: Option<u64>,
    patches: Vec<Patch>,
    drops: u64,
    bags: u64,
}

impl Ground {
    /// 每次 tick 后调用，包括离开世界。发布和设备上传由不同的状态表示。
    pub fn update(&mut self, frame: &Frame<'_>) -> Work {
        let Some((source, changed)) = Source::read(frame) else {
            if self.source.is_some() {
                *self = Self {
                    drops: serial(),
                    bags: serial(),
                    ..Self::default()
                };
            }
            return Work::default();
        };
        let m = frame.world;
        let reset = self.source != Some(source);
        if reset {
            self.epoch = serial();
            self.source = Some(source);
        }
        let bags = m
            .survival
            .as_ref()
            .map_or(&[][..], |s| s.remains.as_slice());
        if reset || bags != self.remains {
            self.remains = bags.to_vec();
            self.bags = serial();
        }
        if !reset && changed.is_some() && changed == self.changed {
            return Work::default();
        }
        self.changed = changed;
        let rows = m.ground_items();
        let mut work = Work::default();
        // 漫游没有地面戳，逐件核对小集合，不能只看数量。
        if !reset && changed.is_none() && rows.len() == self.singles.len() && self.groups.is_empty()
        {
            let same = rows.iter().zip(&self.singles).all(|(row, (key, old))| {
                work.compared += 1;
                row.id == old.id
                    && row.position.map(f32::to_bits) == old.position.map(f32::to_bits)
                    && kind(m, &row.item_id) == key
            });
            if same {
                return work;
            }
        }
        self.previous = None;
        self.patches.clear();
        if !reset && changed.is_some() && self.groups.can_patch(rows.len()) {
            work.compared = self.groups.len();
            self.groups.remove_missing(rows, &mut self.patches);
            work.removed = self.patches.len();
            self.previous = Some(self.drops);
        } else {
            work.built = rows.len();
            self.singles.clear();
            self.groups = Groups::default();
            if rows.len() > INLINE_LIMIT {
                self.groups = Groups::build(m, rows);
            } else {
                self.singles.extend(
                    rows.iter()
                        .map(|row| (kind(m, &row.item_id).to_owned(), Instance::from(row))),
                );
            }
        }
        self.drops = serial();
        work
    }

    /// 世界已完整发布，地面可以为空。与设备是否已有相同版本无关。
    pub fn published(&self) -> bool {
        self.source.is_some()
    }

    /// 同一来源内 ID 可延续动画，换人、换代、换连接均失效。
    #[cfg(feature = "gpu")]
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn revision(&self) -> Revision {
        Revision {
            drops: self.drops,
            bags: self.bags,
        }
    }

    /// 首帧、丢设备、部分写入失败都传 None。跨过多次移除直接重建。
    pub fn changes_since(&self, uploaded: Option<Revision>) -> Changes<'_> {
        Changes {
            drops: match uploaded {
                Some(r) if r.drops == self.drops => Drops::Keep,
                Some(r) if Some(r.drops) == self.previous => Drops::Patch(&self.patches),
                _ => Drops::Replace,
            },
            replace_remains: uploaded.is_none_or(|r| r.bags != self.bags),
        }
    }

    pub fn len(&self) -> usize {
        self.singles.len() + self.groups.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 逐件和批绘互斥。按权威顺序遍历时用 ordered。
    pub fn singles(&self) -> &[(String, Instance)] {
        &self.singles
    }

    pub fn batches(&self) -> impl Iterator<Item = &Batch> {
        self.groups.batches()
    }

    pub fn remains(&self) -> &[RemainsView] {
        &self.remains
    }

    pub fn get(&self, id: u32) -> Option<(&str, Instance)> {
        self.groups
            .get(id)
            .or_else(|| self.singles.iter().find(|(_, v)| v.id == id).map(single))
    }

    pub fn ordered(&self) -> impl Iterator<Item = (&str, Instance)> {
        self.singles.iter().map(single).chain(self.groups.ordered())
    }
}

fn single((key, instance): &(String, Instance)) -> (&str, Instance) {
    (key, *instance)
}
