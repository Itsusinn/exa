use super::input::{COMMIT, MESSAGE, PREEDIT};
use anyhow::{ensure, Context, Result};
use exa_native_client::input::Panel;
use exa_native_ui::{egui::Shape, Output};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Single,
    Survival,
    View,
    Body,
    Bag,
    Craft,
    Back,
    Journal,
    Home,
    Exit,
}

impl Target {
    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "单人游戏",
            Self::Survival => "生存世界",
            Self::View => "视角",
            Self::Body => "身体  B",
            Self::Bag => "返回背包  B",
            Self::Craft => "随身制作  C",
            Self::Back => "返回背包",
            Self::Journal => "行动记录与聊天",
            Self::Home => "返回主菜单",
            Self::Exit => "退出游戏",
        }
    }

    pub fn page(self) -> Panel {
        match self {
            Self::Single | Self::Exit => Panel::Home,
            Self::Survival => Panel::SinglePlayer,
            Self::View => Panel::None,
            Self::Body | Self::Craft | Self::Journal => Panel::Inventory,
            Self::Bag => Panel::Body,
            Self::Back => Panel::Craft,
            Self::Home => Panel::Pause,
        }
    }
}

pub(crate) struct Layout {
    pub panel: Panel,
    pub editing: bool,
    pub consumes: bool,
    labels: BTreeMap<&'static str, [f32; 2]>,
    pub echoes: usize,
}

impl Layout {
    /// Keep only visible allowlisted glyphs. Exclude arbitrary chat and paths from evidence.
    pub fn inspect(out: &Output, panel: Panel, editing: bool, consumes: bool, player: u32) -> Self {
        use Target::*;
        let mut result = Self {
            panel,
            editing,
            consumes,
            labels: BTreeMap::new(),
            echoes: 0,
        };
        let reply = format!("Player {player}: {MESSAGE}");
        for clipped in &out.full.shapes {
            let Shape::Text(t) = &clipped.shape else {
                continue;
            };
            let center = t.pos + t.galley.size() * 0.5;
            if !clipped.clip_rect.contains(center) {
                continue;
            }
            let label = t.galley.text();
            if label == reply {
                result.echoes += 1;
            }
            let tag = if label.starts_with("HP ") {
                "hp"
            } else if label.starts_with("饱食 ") {
                "needs"
            } else if label.starts_with("左键开始控制视角") {
                "free"
            } else if let Some(tag) = [
                "随身物品",
                "身体状况",
                "随身制作",
                "行动记录",
                "发送",
                "沙盒世界",
                "多人游戏",
                "设置",
                "游戏菜单",
                PREEDIT,
                COMMIT,
                "河谷w",
                MESSAGE,
            ]
            .into_iter()
            .chain(
                [
                    Single, Survival, Body, Bag, Craft, Back, Journal, Home, Exit,
                ]
                .map(Target::label),
            )
            .find(|&tag| tag == label)
            {
                tag
            } else {
                continue;
            };
            let pos = center.to_vec2() * out.full.pixels_per_point;
            result.labels.insert(tag, [pos.x, pos.y]);
        }
        result
    }

    pub fn has(&self, label: &str) -> bool {
        self.labels.contains_key(label)
    }

    pub fn matches(&self, page: Panel) -> bool {
        let labels: &[&str] = match page {
            Panel::Home => &["单人游戏", "多人游戏", "设置", "退出游戏"],
            Panel::SinglePlayer => &["生存世界", "沙盒世界"],
            Panel::None => &["hp", "needs", "free"],
            Panel::Inventory => &["随身物品", "行动记录与聊天"],
            Panel::Body => &["身体状况", "返回背包  B"],
            Panel::Craft => &["随身制作", "返回背包"],
            Panel::Journal => &["行动记录", "发送"],
            Panel::Pause => &["游戏菜单", "返回主菜单"],
            _ => return false,
        };
        self.panel == page
            && self.editing == (page == Panel::Journal)
            && labels.iter().all(|label| self.has(label))
    }

    pub(super) fn pixel(&self, target: Target, [w, h]: [u32; 2]) -> Result<[f32; 2]> {
        ensure!(
            self.matches(target.page()),
            "Unexpected control page for {target:?}"
        );
        let pixel = if target == Target::View {
            [w as f32 / 2., h as f32 / 2.]
        } else {
            *self
                .labels
                .get(target.label())
                .context("Missing visible button")?
        };
        ensure!(pixel[0] > 0. && pixel[0] < w as f32 && pixel[1] > 0. && pixel[1] < h as f32);
        Ok(pixel)
    }

    pub fn record(&self) -> Value {
        json!({"panel":format!("{:?}",self.panel),"editing":self.editing,
            "consumes":self.consumes,"labels":self.labels,"visible_echoes":self.echoes})
    }
}
