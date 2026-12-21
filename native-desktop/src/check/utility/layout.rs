//! Record only visible allowlisted glyphs in physical pixels.
use anyhow::{ensure, Context, Result};
use exa_native_client::input::Panel;
use exa_native_ui::{egui::Shape, Output};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Layout {
    pub panel: Panel,
    pub consumes: bool,
    editing: bool,
    boxes: BTreeMap<String, [f32; 4]>,
    pub selected: Option<u8>,
    pub amount: Option<u32>,
    pub summary: Option<String>,
    pub exact: Option<String>,
}

impl Layout {
    pub fn inspect(out: &Output, panel: Panel, editing: bool, consumes: bool) -> Self {
        let mut l = Self {
            panel,
            editing,
            consumes,
            ..Self::default()
        };
        for s in &out.full.shapes {
            let Shape::Text(t) = &s.shape else { continue };
            let r = t.galley.rect.translate(t.pos.to_vec2());
            if !s.clip_rect.contains_rect(r) {
                continue;
            }
            let text = t.galley.text();
            let label = match text {
                "单人游戏"
                | "生存世界"
                | "返回主菜单"
                | "退出游戏"
                | "游戏菜单"
                | "设备检查"
                | "启动"
                | "停机"
                | "弃置燃料…"
                | "排空原水…"
                | "取消"
                | "确认弃置"
                | "确认排空"
                | "展开详情"
                | "收起详情"
                | "64 份"
                | "+1"
                | "燃料余量　0 J"
                | "燃料余量　960 kJ"
                | "饮用水　可取 0 份"
                | "饮用水　可取 6 份"
                | "饮用水　可取 3 份"
                | "装入第 12 格 × 1"
                | "装入第 1 格 × 1" => text,
                _ if text.starts_with("HP ") => "hp",
                _ if text.starts_with("左键开始控制视角") => "free",
                _ if text.starts_with("第 1 格 ·") => "第 1 格",
                _ if text.starts_with("第 12 格 ·") && text.contains("960000000 mJ") => {
                    "第 12 格"
                }
                _ if text.starts_with("已选　第 1 格 ·") => {
                    l.selected = Some(1);
                    "已选1"
                }
                _ if text.starts_with("已选　第 12 格 ·") && text.contains("960000000 mJ") => {
                    l.selected = Some(12);
                    "已选12"
                }
                _ if text.starts_with("整批领取 ") => {
                    l.amount = text
                        .strip_prefix("整批领取 ")
                        .and_then(|s| s.strip_suffix(" 份饮用水"))
                        .and_then(|s| s.parse().ok());
                    text
                }
                _ if text.starts_with("确认丢弃发电机 #1 ")
                    || text.starts_with("排空常压罐 #4 ") =>
                {
                    l.summary = Some(text.into());
                    "summary"
                }
                _ if text.starts_with("精确损耗　") => {
                    l.exact = Some(text.into());
                    "exact"
                }
                _ if text.contains("饮用水不足") => "rejected",
                _ if text.contains("供电不足") => "shortage",
                _ if text.contains("水　13.877 mol") => "moles",
                _ if text.contains("内能　20900.000 J") => "energy",
                _ if text.starts_with("上次本人请求 #") && text.contains(" 已完成") => {
                    text.split(" 已完成").next().unwrap()
                }
                _ => continue,
            };
            l.boxes.insert(
                label.into(),
                [r.min.x, r.min.y, r.max.x, r.max.y].map(|v| v * out.full.pixels_per_point),
            );
        }
        l
    }

    pub fn active(&self) -> bool {
        self.panel == Panel::Inspection && self.consumes && !self.editing && self.has("设备检查")
    }

    pub fn has(&self, key: &str) -> bool {
        self.boxes.contains_key(key)
    }

    pub fn bounds(&self, name: &str) -> Result<[f32; 4]> {
        let [x, y, u, v] = *self
            .boxes
            .get(name)
            .with_context(|| format!("Missing control on panel {:?}", self.panel))?;
        ensure!(0. <= x && x < u && u <= 1280. && 0. <= y && y < v && v <= 800.);
        Ok([x, y, u, v])
    }

    pub fn pixel(&self, name: &str) -> Result<[f32; 2]> {
        if name == "视角" {
            ensure!(self.panel == Panel::None && !self.consumes && self.has("free"));
            return Ok([640., 400.]);
        }
        let [x, y, u, v] = self.bounds(name)?;
        Ok([(x + u) * 0.5, (y + v) * 0.5])
    }

    pub fn record(&self) -> Value {
        json!({"panel":format!("{:?}",self.panel),"editing":self.editing,"consumes":self.consumes,"boxes":self.boxes})
    }
}
