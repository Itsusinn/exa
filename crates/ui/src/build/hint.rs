//! Show the available action or blocker on the single HUD line. Fall back to the normal crosshair outside industrial interactions.
use super::{industry, Build, Controller, Kind, Panel, Scope};
use crate::hud;
use exa_client_runtime::item_name;
use exa_client_runtime::{
    industry::{Operation, Route},
    input::Capture,
    inventory::Target,
};
use std::time::Duration;

#[derive(Default)]
pub struct Hints {
    text: String,
    receipt: Option<ReceiptHint>,
}

struct ReceiptHint {
    key: (u64, u64, bool),
    // Retain the identity after dismissal so the same receipt cannot replay.
    visible: Option<(Scope, Duration)>,
}

impl Hints {
    /// Call once before Hud::begin with monotonic UI time.
    pub fn update(
        &mut self,
        game: &Controller,
        panel: Panel,
        now: Duration,
    ) -> Option<hud::Hint<'_>> {
        let visible = panel == Panel::None && game.capture() == Capture::Captured;
        if !visible {
            if let Some(hint) = &mut self.receipt {
                hint.visible = None;
            }
            return None;
        }
        let build = game.industry()?;
        let (text, invalid) = self
            .route(game.frame().generation, build.scope(), &build.route, now)
            .or_else(|| placement(&build, game))?;
        self.text = text;
        Some(hud::Hint {
            text: &self.text,
            invalid,
        })
    }

    fn route(
        &mut self,
        generation: u64,
        scope: Scope,
        r: &Route<'_>,
        now: Duration,
    ) -> Option<(String, bool)> {
        if let Some(request) = r.pending {
            let what = match request.operation {
                Operation::Begin => "铺管起点",
                Operation::Lay => "整条管路",
                Operation::Cancel => "取消草稿",
            };
            return Some((format!("等待服务端确认{what}…"), false));
        }
        // Session hides the raw receipt phase. Show the message briefly without inferring placement from localized text.
        if let Some(reply) = r.receipt.filter(|v| !v.message.is_empty()) {
            let key = (generation, reply.request.id, reply.active);
            if self.receipt.as_ref().is_none_or(|hint| hint.key != key) {
                self.receipt = Some(ReceiptHint {
                    key,
                    visible: Some((scope, now)),
                });
            }
            if self
                .receipt
                .as_ref()
                .and_then(|hint| hint.visible)
                .is_some_and(|(s, t)| s == scope && now.saturating_sub(t) < Duration::from_secs(3))
            {
                return Some((format!("铺管反馈 · {}", reason(&reply.message)), false));
            }
        } else {
            self.receipt = None;
        }
        if !r.active {
            return None;
        }
        let Some(start) = r.start else {
            let step = if r.target.is_some() {
                "右键选起点"
            } else {
                "瞄准空闲接口选起点"
            };
            return Some((
                format!("铺管 · {step} · 持有 {} · Esc/P 取消", r.held),
                false,
            ));
        };
        let origin = format!("起点 #{}·口{}", start.key.id, start.key.port);
        let need = r.materials();
        let (step, invalid) = if r.can_submit() {
            ("右键提交", false)
        } else if need > r.held as usize {
            ("管道不足", true)
        } else {
            let detail = if r.message.is_empty() {
                "瞄准终点"
            } else {
                reason(&r.message)
            };
            return Some((format!("选终点 · {detail} · {origin} · Esc/P 取消"), true));
        };
        Some((
            format!(
                "{step} · 需{need}/有{} · {}弯 · {origin} · Esc/P 取消",
                r.held, r.elbows
            ),
            invalid,
        ))
    }
}

fn reason(key: &str) -> &str {
    match key {
        "pipe anchor is no longer loaded" => "接口区块尚未加载",
        "pipe anchor revision changed" => "接口已变化，请重选",
        "pipe anchor has no such port" => "接口不存在",
        "pipe anchor is already connected" => "接口已连接",
        "no loaded pipe anchor in sight" => "视线内没有已加载的接口",
        "aim at an equipment port or an open pipe end" => "瞄准接口或开放管端",
        "no visible free port within reach" => "附近没有可见的空闲接口",
        "pipe anchor faces outside build bounds" => "接口朝向世界边界外",
        "choose ports on two different devices" => "请选择另一台设备",
        "pipe route exceeds 32 new cells" => "线路超过 32 段",
        "pipe route endpoint is blocked or unknown" => "端点被占用或尚未加载",
        "no pipe route through known free cells" => "已加载区域内没有可用路线",
        "pipe route is blocked, unknown, or crosses a rack vertically" => {
            "管路受阻、未加载或竖穿管架"
        }
        "pipe route search reached its 8192 expansion limit" => "已达搜索上限，请缩短路线",
        other => other,
    }
}

fn placement(b: &Build<'_>, game: &Controller) -> Option<(String, bool)> {
    // Plain E inspection belongs to the HUD. Only construction can override the target card.
    let kind = b.selected?;
    let world = game.frame().world;
    let inspect = b
        .target
        .filter(|device| {
            game.crosshair().and_then(|aim| aim.target)
                == Some(Target::Equipment {
                    id: device.id,
                    revision: device.revision,
                })
        })
        .map(|d| format!("E 查看{} #{}", item_name(world, d.kind.item_id()), d.id));
    let mut parts = Vec::new();
    let mut invalid = false;
    if let Some(p) = &b.preview {
        invalid = p.blocked.is_some();
        let action = p.blocked.unwrap_or("右键建造");
        parts.push(format!("{} · {action}", item_name(world, kind.item_id())));
    }
    let inspect_at = parts.len();
    if let Some(size) = b.tank {
        let liters = industry::capacity_m3(size)? * 1000.;
        parts.push(format!(
            "B 规格 Ø{}×{} m {liters:.0} L",
            size.diameter, size.height
        ));
    } else if kind.is_column() {
        if let Some(d) = b.column {
            parts.push(format!("B 规格 Ø{}×{} m · J 设计", d.diameter, d.size()[1]));
        } else {
            parts.push("缺少塔体设计 · B 导入 · J 设计".into());
            invalid = true;
        }
    }
    if kind.axis_count() > 1 {
        parts.push(rotation(kind, b.axis));
    }
    if kind == Kind::Pipe {
        parts.push("P 两点铺管".into());
    }
    if parts.is_empty() {
        return None;
    }
    if let Some(target) = inspect {
        parts.insert(inspect_at, target);
    }
    Some((parts.join(" · "), invalid))
}

fn rotation(kind: Kind, axis: u8) -> String {
    match kind.axis_count() {
        3 => format!("R 旋转 {}轴", ["X", "Y", "Z"][usize::from(axis)]),
        count => format!("R 姿态 {}/{count}", axis + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_client_runtime::industry::{Anchor, Receipt, Request};
    use exa_protocol::PipeAnchor;

    #[test]
    fn route_steps_materials_pending_and_receipt() {
        let anchor = |id| Anchor {
            key: PipeAnchor {
                id,
                revision: 3,
                port: 1,
            },
            position: [0.; 3],
            normal: [1, 0, 0],
        };
        let generation = 2;
        let scope = Scope::default();
        let mut hints = Hints::default();
        let mut route = Route {
            active: true,
            pending: None,
            receipt: None,
            revision: 0,
            start: None,
            target: None,
            cells: &[],
            elbows: 0,
            held: 2,
            message: "".into(),
        };
        let mut show = |r: &Route<'_>| hints.route(generation, scope, r, Duration::ZERO).unwrap();
        assert!(show(&route).0.contains("瞄准"), "Missing aim prompt");
        route.target = Some(anchor(9));
        assert!(
            show(&route).0.contains("右键选起点"),
            "Missing route start shortcut"
        );
        route.start = Some(anchor(7));
        route.message = "pipe route endpoint is blocked or unknown".into();
        let (text, invalid) = show(&route);
        assert!(
            invalid && text.contains("端点被占用"),
            "Occupied endpoint was not flagged"
        );
        route.cells = &[([0; 3], [0, 3]), ([0, 1, 0], [2, 3])];
        route.elbows = 1;
        let (text, invalid) = show(&route);
        assert!(
            !invalid && text.contains("右键提交") && text.contains("1弯") && text.contains("#7"),
            "Missing bend or route submission details"
        );
        route.held = 1;
        let (text, invalid) = show(&route);
        assert!(
            invalid && text.contains("管道不足") && text.contains("需2/有1"),
            "Incorrect pipe shortage"
        );
        let request = Request {
            id: 4,
            operation: Operation::Lay,
        };
        route.pending = Some(request);
        assert!(
            show(&route).0.contains("等待服务端"),
            "Missing pending route notice"
        );
        route.pending = None;
        let rejected = Receipt {
            request,
            retained: route.start.map(|a| a.key),
            active: true,
            message: "终点已变化".into(),
        };
        route.receipt = Some(&rejected);
        let (text, invalid) = show(&route);
        assert!(
            !invalid && text.contains("终点已变化"),
            "Missing endpoint change notice"
        );
        route.active = false;
        assert!(hints
            .route(generation, Scope::default(), &route, Duration::from_secs(1))
            .is_none());
        assert!(hints
            .route(generation, scope, &route, Duration::from_secs(4))
            .is_none());
        assert!(rotation(Kind::Tee, 11).contains("12/12"));
        assert!(
            rotation(Kind::PipeRack, 2).contains("Z轴"),
            "Wrong rack axis"
        );
    }
}
