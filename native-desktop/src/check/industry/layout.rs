//! Record only drawn allowlisted controls. Exclude paths, chat and identities.
use anyhow::{ensure, Context, Result};
use exa_native_client::input::Panel;
use exa_native_renderer::gpu::{EquipmentDraws, EquipmentUploads, Renderer};
use exa_native_ui::{egui::Shape, world_text::Mesh, Output};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Layout {
    pub panel: Panel,
    pub editing: bool,
    pub consumes: bool,
    meter_id: Option<u64>,
    labels: BTreeMap<&'static str, [f32; 4]>,
}

impl Layout {
    #[cfg(test)]
    pub(super) fn free_view(consumes: bool) -> Self {
        Self {
            labels: BTreeMap::from([("free", [412., 410., 804., 442.])]),
            consumes,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn meter_view(id: u64) -> Self {
        Self {
            meter_id: Some(id),
            labels: BTreeMap::from([("inspect", [476., 421., 804., 441.])]),
            ..Default::default()
        }
    }

    pub fn inspect(out: &Output, panel: Panel, editing: bool, consumes: bool) -> Self {
        let mut labels = BTreeMap::new();
        let mut meter_id = None;
        let mut plus = 0;
        let life = crate::check::life_layout();
        let aid = std::env::var_os("EXA_R10_NATIVE_AID").is_some();
        let rescue = std::env::var_os("EXA_R10_NATIVE_RESCUE").is_some();
        let scale = out.full.pixels_per_point;
        let survey =
            panel == Panel::Journal && std::env::var_os("EXA_R10_NATIVE_HORIZON").is_some();
        for clipped in &out.full.shapes {
            let Shape::Text(t) = &clipped.shape else {
                continue;
            };
            let rect = t.galley.rect.translate(t.pos.to_vec2());
            if !clipped.clip_rect.contains(rect.center()) {
                continue;
            }
            let text = t.galley.text();
            if clipped.clip_rect.contains_rect(rect) {
                if let Some(id) = text
                    .strip_prefix("E 查看储罐 #")
                    .and_then(|t| t.strip_suffix(" · 缺少塔体设计 · B 导入 · J 设计"))
                {
                    meter_id = id.parse().ok();
                }
            }
            if life && (t.galley.elided || !clipped.clip_rect.contains_rect(rect)) {
                continue;
            }
            let tag = match text {
                "单人游戏" if life => "single",
                "返回主菜单" if life => "home",
                "退出游戏" if life => "quit",
                "发送" if life => "send",
                "生存世界" if life => "survival",
                "创建下一代角色" if life => "successor",
                "/unsent" if life => "draft",
                "/spawn" if aid => "spawn",
                "身体状况" if aid => "body",
                "包扎左腿  Enter" if aid => "treat",
                "取消包扎  Enter" if aid => "cancel",
                "开始短休" if aid => "rest",
                "结束短休" if aid => "finish",
                _ if aid && text.starts_with("左腿    损伤 16 / 100\n流血 1 级") => "cut",
                _ if aid && text.starts_with("左腿    损伤 16 / 100\n已包扎") => "wrapped",
                _ if aid && text.starts_with("左腿    损伤 12 / 100\n已包扎") => "healed",
                _ if aid && text.starts_with("绷带 ×2    优先使用随身第 9 格") => "two",
                _ if aid && text.starts_with("绷带 ×1    优先使用随身第 9 格") => "one",
                _ if aid && text.starts_with("正在包扎左腿") => "progress",
                _ if aid && text.starts_with("行动 #2  已取消包扎") => "cancelled",
                _ if aid && text.starts_with("行动 #3  移动打断包扎") => "interrupted",
                _ if aid && text.starts_with("行动 #4  已止血") => "treated",
                _ if aid && text.starts_with("行动 #6  已结束短休") => "rested",
                "第 1 代结束 · 失温" if rescue => "cold",
                _ if rescue && text.contains("背包已满") => "full",
                _ if rescue
                    && text.starts_with("G 拾取遗物包")
                    && !text.starts_with("G 拾取遗物包 · 4 格") =>
                {
                    continue
                }
                "第 1 代结束 · 战斗" if life => "combat",
                "第 1 代结束 · 失血" if life => "blood_loss",
                _ if life && text.starts_with("第 ") && text.contains("    X ") => "location",
                _ if life && text.contains("遗物包对所有人开放") => "public",
                _ if life && text.contains("流血") => "bleeding",
                _ if life && text.contains("第 2 代") => "second",
                _ if life && text.starts_with("G 拾取遗物包") => "relic",
                _ if life && text.starts_with("左键开始控制视角") => "free",
                _ if life && !text.is_ascii() => continue,
                "/fly on" if survey => "/fly on",
                "/tp -191.5 53 0.5" if survey => "/tp -191.5 53 0.5",
                "/tp 192.5 88 16.5" if survey => "/tp 192.5 88 16.5",
                "+" => {
                    plus += 1;
                    match (panel, plus) {
                        (Panel::Build, 1) => "直径+",
                        (Panel::Build, 2) => "高度+",
                        (Panel::Design, 1) => "板数+",
                        _ => continue,
                    }
                }
                _ if text.starts_with("HP ") => "hp",
                _ if text.ends_with(" · 建造规格") => "建造规格",
                _ if text.starts_with("左键开始控制视角") => "free",
                _ if text.starts_with("有效容量") => "capacity",
                _ if text.starts_with("液量") => "liquid",
                _ if text.starts_with("绝压") => "pressure",
                _ if text.starts_with("设计已保存到") => "saved",
                _ if text.starts_with("已导入结构设计") => "imported",
                _ if text.starts_with("建造设计已冻结") => "frozen",
                _ if text.contains("结果匹配当前参数") => "matched",
                _ if text.contains("目标字段吻合") => "confirmed",
                _ if text.contains("塔高 8 m") && text.contains("6 块理想板") => "tower",
                _ if text.contains("E 查看") => "inspect",
                _ if text.contains("已领取工业测试补给") => "kit",
                _ => {
                    let Some(tag) = [
                        "单人游戏",
                        "沙盒世界",
                        "退出游戏",
                        "设置",
                        "游戏菜单",
                        "返回主菜单",
                        "发送",
                        "/industry kit",
                        "建造规格",
                        "应用并预览",
                        "3",
                        "4",
                        "设备检查",
                        "启动泵",
                        "停止泵",
                        "二元蒸馏设计器",
                        "计算设计",
                        "保存设计",
                        "导入设计",
                        "用于建造",
                        "导入塔体设计",
                        "返回",
                    ]
                    .into_iter()
                    .find(|&s| text == s) else {
                        continue;
                    };
                    tag
                }
            };
            let p = rect.intersect(clipped.clip_rect);
            labels.insert(tag, [p.min.x, p.min.y, p.max.x, p.max.y].map(|v| v * scale));
        }
        Self {
            panel,
            editing,
            consumes,
            labels,
            meter_id,
        }
    }

    pub fn meter_hint(&self, id: u64) -> bool {
        self.meter_id == Some(id)
            && self.pixel("inspect").is_ok()
            && self.labels["inspect"][1] > 400.
    }

    pub fn has(&self, label: &str) -> bool {
        self.labels.contains_key(label)
    }

    pub fn pixel(&self, target: &str) -> Result<[f32; 2]> {
        if target == "视角" || (target == "view" && crate::check::life_layout()) {
            ensure!(self.panel == Panel::None && !self.consumes && self.has("free"));
            return Ok([640., 400.]);
        }
        let [x, y, u, v] = *self.labels.get(target).context("No visible controls")?;
        ensure!(0. <= x && x < u && u <= 1280. && 0. <= y && y < v && v <= 800.);
        Ok([(x + u) * 0.5, (y + v) * 0.5])
    }

    pub fn record(&self) -> Value {
        json!({"panel":format!("{:?}",self.panel),"editing":self.editing,
            "consumes":self.consumes,"boxes":self.labels})
    }
}

/// Record submitted mesh screen bounds. Check depth, contrast and legibility independently in PNGs.
#[derive(Default)]
pub(crate) struct Drawing {
    pub devices: usize,
    pub solid: usize,
    pub preview: usize,
    pub labels: usize,
    pub glyphs: usize,
    pub bounds: Option<[f32; 4]>,
    pub rows: Vec<Value>,
    pub calls: [usize; 2],
    pub meter: Option<[f32; 3]>,
}

fn within_limit(devices: usize, rows: usize, utility: bool) -> bool {
    if utility {
        devices <= 4 && rows <= 24
    } else {
        devices <= 2 && rows <= 8
    }
}

#[test]
fn utility_limits_never_apply_to_industry() {
    assert!(within_limit(2, 8, false) && within_limit(4, 24, true));
    assert!(!within_limit(3, 8, false) && !within_limit(2, 9, false));
    assert!(!within_limit(5, 0, true) && !within_limit(4, 25, true));
}

impl Drawing {
    pub fn read(
        renderer: &Renderer,
        work: Option<&(EquipmentUploads, EquipmentDraws)>,
        mesh: &Mesh,
        glyphs: usize,
    ) -> Result<Self> {
        Self::measure(renderer, work, mesh, glyphs, false)
    }

    pub fn read_utility(
        renderer: &Renderer,
        work: Option<&(EquipmentUploads, EquipmentDraws)>,
        mesh: &Mesh,
        glyphs: usize,
    ) -> Result<Self> {
        Self::measure(renderer, work, mesh, glyphs, true)
    }

    fn measure(
        renderer: &Renderer,
        work: Option<&(EquipmentUploads, EquipmentDraws)>,
        mesh: &Mesh,
        glyphs: usize,
        utility: bool,
    ) -> Result<Self> {
        let Some((uploads, draws)) = work else {
            ensure!(glyphs == 0 && mesh.labels() == 0);
            return Ok(Self::default());
        };
        ensure!(within_limit(uploads.devices, 0, utility) && mesh.indices().len() == glyphs * 6);
        let mut result = Self {
            devices: uploads.devices,
            solid: draws.solid_parts,
            preview: draws.preview_parts,
            calls: [draws.solid_calls, draws.preview_calls],
            labels: mesh.labels(),
            glyphs,
            ..Self::default()
        };
        for (id, origin, rows) in renderer.equipment_labels() {
            for row in rows {
                ensure!(
                    within_limit(uploads.devices, result.rows.len() + 1, utility)
                        && row.text.len() <= 96
                );
                let role = format!("{:?}", row.role);
                if role == "Quantity" {
                    result.meter = Some((origin + row.offset).to_array());
                }
                result.rows.push(json!([id, role, row.text]));
            }
        }
        result.bounds = Self::projected(mesh)?;
        Ok(result)
    }
    pub(in crate::check) fn projected(mesh: &Mesh) -> Result<Option<[f32; 4]>> {
        let mut bounds = None;
        for v in mesh.vertices() {
            ensure!(v[3] > 0.);
            let x = (1. + v[0] / v[3]) * 640.;
            let y = (1. - v[1] / v[3]) * 400.;
            ensure!(x.is_finite() && y.is_finite());
            let b = bounds.get_or_insert([x, y, x, y]);
            *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
        Ok(bounds)
    }

    pub fn readable(&self) -> bool {
        self.labels > 0
            && self.glyphs > 0
            && self.bounds.is_some_and(|[x, y, u, v]| {
                x >= 0. && y >= 0. && u <= 1280. && v <= 800. && u - x >= 60. && v - y >= 24.
            })
    }

    pub fn matches_tank(&self, id: u64, readings: &Value) -> bool {
        let Some(volume) = readings["liquid_m3"][0].as_f64() else {
            return false;
        };
        let Some(capacity) = readings["liquid_m3"][1].as_f64() else {
            return false;
        };
        let Some(pressure) = readings["pressure_pa"].as_f64() else {
            return false;
        };
        let contains = |role: &str, text: String| {
            self.rows
                .iter()
                .any(|r| r[0] == id && r[1] == role && r[2] == text)
        };
        volume == 0.
            && capacity > 0.
            && pressure > 0.
            && self.rows.len() == 5
            && contains("Range", "显示 0–200 kPa".into())
            && self.rows.iter().all(|r| r[0] == id)
            && contains("Tag", format!("TK  常压罐  #{id}"))
            && contains("Quantity", "液量  0.0%".into())
            && contains("Volume", format!("0.000 / {capacity:.3} m³"))
            && contains("Pressure", format!("绝压  {:.2} kPa", pressure / 1000.))
    }

    pub fn record(&self) -> Value {
        json!({"devices":self.devices,"solid_parts":self.solid,"preview_parts":self.preview,
            "calls":self.calls,"rows":self.rows,"labels":self.labels,"glyphs":self.glyphs,
            "bounds":self.bounds,"meter":self.meter})
    }
}
