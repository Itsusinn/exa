//! Inspect final layout before painting. Export target and HUD bounds in physical pixels.
use super::{plan::*, Drawing, Stage};
use anyhow::{ensure, Context, Result};
use exa_native_client::{input::Panel, Controller};
use exa_native_renderer::{
    facility::Facility,
    gpu::{EquipmentDraws, EquipmentUploads, Renderer},
};
use exa_native_ui::{egui, world_text::Mesh, Output};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Hit {
    text: String,
    rect: [f32; 4],
    clip: [f32; 4],
    rows: Vec<[f32; 4]>,
}
impl Hit {
    #[cfg(test)]
    pub(super) fn test_at(y: f32) -> Self {
        let rect = [210., y, 290., y + 20.];
        Self {
            text: "配方".into(),
            rect,
            clip: [0., 0., 1280., 800.],
            rows: vec![rect],
        }
    }
    pub fn center(&self) -> [f32; 2] {
        let [x, y, u, v] = self.rect;
        [(x + u) * 0.5, (y + v) * 0.5]
    }
    fn record(&self) -> Value {
        json!({"text":self.text,"rect":self.rect,"clip":self.clip,"rows":self.rows})
    }
}

#[derive(Default)]
pub(crate) struct Upload {
    pub faces: BTreeMap<u64, u8>,
    pub ghost: Option<([i32; 3], u8, bool)>,
}
impl Upload {
    pub fn read(f: &Facility) -> Self {
        Self {
            faces: f
                .devices()
                .iter()
                .map(|(&id, d)| (id, d.leads.faces))
                .collect(),
            ghost: f
                .overlay()
                .placement
                .as_ref()
                .map(|p| (p.origin, p.leads.faces, p.blocked.is_none())),
        }
    }
}
#[derive(Default)]
pub(crate) struct Layout {
    pub panel: Panel,
    pub consumes: bool,
    pub upload: Upload,
    texts: Vec<Hit>,
    bad_hint: bool,
}
fn hint(s: &str) -> bool {
    s.starts_with("近区") || s.contains("相邻电缆") || s.contains("水源 (")
}
fn hud(s: &str) -> bool {
    hint(s)
        || s.contains(" · 右键建造")
        || s.contains("尚未开工")
        || s.starts_with("行动 #")
        || s.starts_with("左键开始控制视角")
}
impl Layout {
    pub fn inspect(out: &Output, panel: Panel, consumes: bool) -> Self {
        Self::read(&out.full, panel, consumes)
    }
    pub(super) fn read(out: &egui::FullOutput, panel: Panel, consumes: bool) -> Self {
        let scale = out.pixels_per_point;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 800.) / scale);
        let px = |r: egui::Rect| [r.left(), r.top(), r.right(), r.bottom()].map(|v| v * scale);
        let mut l = Self {
            panel,
            consumes,
            ..Default::default()
        };
        for s in &out.shapes {
            let egui::Shape::Text(t) = &s.shape else {
                continue;
            };
            let clip = screen.intersect(s.clip_rect);
            let rect = t.galley.rect.translate(t.pos.to_vec2());
            let text = t.galley.text();
            let mut rows = Vec::new();
            let complete = rect.is_positive()
                && clip.contains_rect(rect)
                && !t.galley.elided
                && !t.galley.rows.is_empty()
                && t.galley.rows.iter().all(|row| {
                    let r = row.rect().translate(t.pos.to_vec2());
                    rows.push(px(r));
                    r.is_positive() && clip.contains_rect(r) && !row.visuals.mesh.indices.is_empty()
                });
            if complete {
                l.texts.push(Hit {
                    text: text.into(),
                    rect: px(rect),
                    clip: px(clip),
                    rows,
                });
            } else if hint(text) {
                l.bad_hint = true;
            }
        }
        l
    }
    pub(super) fn visible(&self) -> Vec<Value> {
        self.texts.iter().map(Hit::record).collect()
    }
    pub fn has(&self, s: &str) -> bool {
        self.texts.iter().any(|h| h.text.contains(s))
    }
    pub fn hints(&self, water: Option<&str>, power: Option<&str>) -> Result<()> {
        ensure!(!self.bad_hint);
        let mut rows = self.texts.iter().filter(|h| hint(&h.text));
        let mut y = 0.;
        for expected in water.into_iter().chain(power) {
            let h = rows.next().context("missing utility hint")?;
            ensure!(h.text == expected && h.rect[1] >= y);
            y = h.rect[3];
        }
        ensure!(rows.next().is_none());
        Ok(())
    }
    pub(super) fn find(&self, label: &str) -> Option<Hit> {
        let mut hits = self.texts.iter().filter(|h| h.text.starts_with(label));
        let h = hits.next()?;
        hits.next().is_none().then(|| h.clone())
    }
    pub(super) fn record(&self, hit: Option<&Hit>) -> Value {
        let hud: Vec<_> = self
            .texts
            .iter()
            .filter(|h| hud(&h.text))
            .map(Hit::record)
            .collect();
        json!({"panel":format!("{:?}",self.panel),"hit":hit.map(Hit::record),"hud":hud})
    }
}

pub(super) fn label(stage: Stage, job: usize, g: &Controller) -> Result<Option<String>> {
    use Stage::*;
    let tab = if job == 5 { "拆解" } else { "制作" };
    let w = g.frame().world;
    Ok(Some(match stage {
        Single => "单人游戏".into(),
        Survival => "生存世界".into(),
        Home => "返回主菜单".into(),
        Exit => "退出游戏".into(),
        JobTab => format!("{tab}  "),
        Toolbox => format!("背包 5　{} ×1", w.item_label(BOX)),
        Prepare => format!("准备{tab}"),
        Start => format!("开始{tab}"),
        Recipe => {
            let (name, ticks, wear, delta) = JOBS[job - 1];
            let row = g
                .craft_catalog()
                .ok()
                .context("missing catalog")?
                .iter()
                .find(|r| r.id == format!("exa:{name}"))
                .context("missing recipe")?;
            ensure!(row.reason.is_none() && row.duration_ticks == ticks && row.experience == 2);
            if wear == 0 {
                ensure!(row.tools.is_empty());
            } else {
                ensure!(
                    row.tools.len() == 1
                        && row.tools[0].item_id == HAMMER
                        && row.tools[0].wear == wear
                );
            }
            let (id, n) = delta[0];
            let label = w.item_label(id);
            let title = if job == 5 {
                ensure!(
                    row.targets.len() == 1
                        && row.targets[0].prepare.is_ok()
                        && row.targets[0].item.slot == 13
                        && row.targets[0].item.entry.item_id == BOX
                );
                format!("拆解 {} ×1", w.item_label(BOX))
            } else if id == HAMMER {
                format!("{label} ×1（新工具）")
            } else if let [m] = row.materials.as_slice() {
                format!("{label} ×{n}  ·  {}", w.item_label(&m.item_id))
            } else {
                format!("{label} ×{n}")
            };
            format!("{title}  ·  可准备")
        }
        _ => return Ok(None),
    }))
}

pub(crate) fn drawing(
    renderer: &Renderer,
    work: Option<&(EquipmentUploads, EquipmentDraws)>,
    mesh: &Mesh,
    glyphs: usize,
) -> Result<Drawing> {
    let Some((uploads, draws)) = work else {
        ensure!(glyphs == 0 && mesh.labels() == 0);
        return Ok(Drawing::default());
    };
    ensure!(uploads.devices <= 15 && mesh.indices().len() == glyphs * 6);
    let mut d = Drawing {
        devices: uploads.devices,
        solid: draws.solid_parts,
        preview: draws.preview_parts,
        calls: [draws.solid_calls, draws.preview_calls],
        labels: mesh.labels(),
        glyphs,
        bounds: Drawing::projected(mesh)?,
        ..Default::default()
    };
    for (id, origin, rows) in renderer.equipment_labels() {
        for row in rows {
            ensure!(d.rows.len() < 90 && row.text.len() <= 96);
            let role = format!("{:?}", row.role);
            if role == "Quantity" {
                d.meter = Some((origin + row.offset).to_array());
            }
            d.rows.push(json!([id, role, row.text]));
        }
    }
    Ok(d)
}
