//! 实时地形。每帧在会话步进后更新一次，窗口按票据保存资源。
//! 上传回调只能同步确认可用于随后绘制的资源。延后、取消或设备错误返回 false，
//! 不保留借用，也不能用旧回调确认新票据。提交不表示 GPU 已执行完毕。
use exa_client::{
    mesh::Mesh,
    presentation::near::{Near, Output, SolidFaces},
    session::{Model, Session},
};
use exa_render_replay::coverage::{Display, Snapshot, StageError, Version};
pub use exa_render_replay::{
    coverage::{Changes, Network, Report, Resident, Section, Ticket, Work},
    Coverage,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

mod sync;
#[cfg(test)]
mod tests;

const BUDGET: Duration = Duration::from_millis(2);

pub type Groups = Vec<(&'static str, Vec<[f32; 3]>)>;

pub enum Geometry {
    Near {
        solid: SolidFaces,
        water: Mesh,
        anchors: Groups,
    },
    /// 只更新已驻留票据的植被，不替换实体或水面。
    Anchors(Groups),
    Far {
        mesh: Mesh,
        effective_stride: u16,
    },
}

impl Geometry {
    fn near(output: Output) -> Self {
        let anchors = output
            .anchors
            .into_groups()
            .map(|(name, points)| (name, points.collect()))
            .collect();
        if output.anchors_only {
            Self::Anchors(anchors)
        } else {
            Self::Near {
                solid: output.solid,
                water: output.water,
                anchors,
            }
        }
    }

    /// 回退池和远景上限按展开后的顶点数计费。空网格也需要确认。
    pub fn vertices(&self) -> usize {
        match self {
            Self::Near { solid, water, .. } => solid.faces.len() * 6 + water.vertices.len(),
            Self::Far { mesh, .. } => mesh.vertices.len(),
            Self::Anchors(_) => 0,
        }
    }
}

#[derive(Default)]
pub(crate) struct Terrain {
    start: Option<Instant>,
    display: Display,
    network: Network,
    revision: u64,
    near: Near,
    equipment: u64,
    bounds: BTreeSet<(Section, Section)>,
    refresh: BTreeSet<Section>,
    staged: BTreeMap<Ticket, Geometry>,
    rebuild: bool,
    far_error: Option<&'static str>,
}

#[must_use = "按 installed 接管新资源，切换可见集合后再处理 released"]
pub struct Frame<'a> {
    scene: &'a Terrain,
    pub changes: Changes,
    pub work: Work,
    pub network: Option<Network>,
    pub attempts: usize,
    pub near_error: Option<&'a str>,
    pub far_error: Option<&'a str>,
}

impl Frame<'_> {
    /// 含空结果和临时回退。只根据 released 销毁，隐藏的父层仍有所有权。
    pub fn visible(&self) -> impl Iterator<Item = &Resident> {
        self.scene.display.visible()
    }

    /// 卸载回退、编辑和设备变化期间不绘制旧植被。
    pub fn anchors_visible(&self, ticket: Ticket) -> bool {
        let Ticket::Near { origin, .. } = ticket else {
            return false;
        };
        self.scene.display.near_targets().get(&origin) == Some(&ticket)
            && !self.scene.refresh.contains(&origin)
    }

    pub fn near_columns(&self) -> usize {
        self.scene.display.cut().near_columns.len()
    }

    pub fn near_current(&self) -> usize {
        let d = &self.scene.display;
        d.near()
            .iter()
            .filter(|(p, r)| d.near_targets().get(*p) == Some(&r.ticket))
            .count()
    }

    /// 离线漫游没有远景计划。按需统计，静止帧不必扫描整片森林。
    pub fn coverage(&self) -> Option<Report> {
        self.network.map(|_| self.scene.display.report(self.work))
    }
}

impl Terrain {
    pub(crate) fn device_lost(&mut self) {
        self.rebuild = true;
    }

    pub(crate) fn update<'a>(
        &'a mut self,
        session: &'a mut Session,
        mut upload: impl FnMut(Ticket, &Geometry) -> bool,
    ) -> Result<Frame<'a>, &'static str> {
        let start = Instant::now();
        let now = start
            .duration_since(*self.start.get_or_insert(start))
            .as_millis() as u64;
        let mut changes = self.sync(session, now)?;
        let mut attempts = 0;
        let mut submitted = Vec::new();
        if self.network.session != 0 {
            let far = &mut session.distant_mesher;
            far.set_fallback_columns(self.display.fallback_priority().into_iter());
            let reserve = !self.display.fallback().is_empty()
                && (self.staged.keys().any(|t| matches!(t, Ticket::Far { .. }))
                    || far
                        .peek_key(&mut session.model, session.generation)
                        .is_some());
            let limit = if reserve { 1 } else { 2 };
            let mut retry = false;
            while attempts < limit && (attempts == 0 || start.elapsed() < BUDGET) {
                let Some(ticket) = self.next_near(session, &submitted) else {
                    break;
                };
                attempts += 1;
                let data = &self.staged[&ticket];
                if !upload(ticket, data) {
                    retry = true;
                    break;
                }
                if let Geometry::Anchors(_) = data {
                    self.staged.remove(&ticket);
                    if let Ticket::Near { origin, .. } = ticket {
                        self.refresh.remove(&origin);
                    }
                } else {
                    submitted.push(ticket);
                }
            }
            // 待重试的近区结果占一个槽，不再补发任务或重复调度锚点。
            if !retry {
                self.near.schedule(
                    &session.model,
                    session.model.body.position,
                    self.refresh.iter().copied(),
                );
            }
            if attempts == 0 || (attempts < 2 && start.elapsed() < BUDGET) {
                if let Some(ticket) = self.next_far(session) {
                    attempts += 1;
                    if upload(ticket, &self.staged[&ticket]) {
                        submitted.push(ticket);
                    }
                }
            }
        }
        let done = self.display.complete(submitted, now);
        for t in &done.installed {
            self.staged.remove(t);
        }
        changes.installed = done.installed;
        changes.released.extend(done.released);
        let far = &session.distant_mesher;
        let work = Work {
            near_pending: self.near.pending()
                + self.refresh.len()
                + self
                    .display
                    .ready()
                    .keys()
                    .filter(|t| matches!(t, Ticket::Near { .. }))
                    .count(),
            far_pending: session.model.distant.dirty.len(),
            in_flight: self.near.outstanding() + usize::from(far.in_flight()),
            ready: self.near.ready() + usize::from(far.ready()),
        };
        Ok(Frame {
            scene: self,
            changes,
            work,
            network: (session.model.distant.epoch != 0 && self.network.session != 0)
                .then_some(self.network),
            attempts,
            near_error: self.near.error(),
            far_error: far.error().or(self.far_error),
        })
    }

    fn next_near(&mut self, session: &Session, submitted: &[Ticket]) -> Option<Ticket> {
        if let Some(&retry) = self
            .staged
            .keys()
            .find(|t| matches!(t, Ticket::Near { .. }) && !submitted.contains(t))
        {
            return Some(retry);
        }
        let result = self.near.take(&session.model, session.generation)?;
        let origin = result.origin;
        let &ticket = self.display.near_targets().get(&origin)?;
        if result.anchors_only {
            if !self.refresh.contains(&origin) {
                return None;
            }
        } else {
            self.refresh.remove(&origin);
        }
        let data = Geometry::near(result);
        if !matches!(data, Geometry::Anchors(_)) {
            self.display.stage(ticket, data.vertices()).ok()?;
        }
        self.staged.insert(ticket, data);
        Some(ticket)
    }

    fn next_far(&mut self, session: &mut Session) -> Option<Ticket> {
        // 同帧最多两个近区票据排在远景之前。
        let far_ticket = |t: &Ticket| matches!(t, Ticket::Far { .. });
        let waiting = self.staged.keys().any(far_ticket);
        let mesher = &mut session.distant_mesher;
        let model = &mut session.model;
        let generation = session.generation;
        if waiting {
            let plan = self.display.uploads(3);
            if let Some(ticket) = plan.tickets.into_iter().find(far_ticket) {
                return Some(ticket);
            }
            // 一个被容量阻挡的结果可暂留。让单槽 Mesher 优先生成能腾位的粗层。
            let tile = plan.prioritize?;
            if mesher.peek_key(model, generation).map(|k| k.tile) != Some(tile) {
                mesher.prioritize(model, generation, tile);
                return None;
            }
        }
        let result = mesher.take(model, generation)?;
        let k = result.key;
        let ticket = Ticket::Far {
            network: Network {
                session: k.generation,
                epoch: k.epoch,
            },
            tile: k.tile,
            version: Version {
                revision: k.revision,
                mesh_revision: k.mesh_revision,
            },
        };
        match self.display.stage(ticket, result.mesh.vertices.len()) {
            Ok(()) => {
                self.staged.insert(
                    ticket,
                    Geometry::Far {
                        mesh: result.mesh,
                        effective_stride: result.effective_stride,
                    },
                );
                self.display.uploads(3).tickets.into_iter().find(far_ticket)
            }
            Err(StageError::Duplicate | StageError::Stale) => None,
            Err(StageError::OverBudget) => {
                // 同帧可能已有近区提交和释放，仍须完成本帧交接。
                self.far_error = Some("远景网格超过顶点上限");
                None
            }
        }
    }
}
