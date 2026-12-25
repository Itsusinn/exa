use super::{theme, Assembly, Kind, View};
use egui::{Color32, Ui};
use exa_protocol::{AssemblyLine, AssemblyStatus};

pub(super) fn scope(kind: Kind) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        Kind::HeatExchanger => (
            "检查换热单元结构",
            "A、B 侧各用独立进出罐，进料线各一泵一阀。检查结果不影响运行。",
        ),
        Kind::Column => (
            "检查三罐外部接管",
            "三口塔外接三个独立密闭罐。进料线一泵一阀，产品线各一阀。未检查冷凝、回流和再沸。",
        ),
        Kind::RefluxColumn => (
            "检查冷凝、回流与再沸工艺接管",
            "五口塔检查九条工艺线路。塔顶经冷凝器、回流罐、泵和三通分流，塔底经再沸器返汽并出料。不含公用工程。",
        ),
        _ => return None,
    })
}

pub(super) fn line(kind: Kind, l: &AssemblyLine) -> String {
    let roles: &[&str] = match kind {
        Kind::HeatExchanger => &["A 进料", "A 出料", "B 进料", "B 出料"],
        Kind::Column => &["进料", "塔顶产品", "塔底产品"],
        Kind::RefluxColumn => &[
            "进料",
            "塔顶蒸气",
            "冷凝液",
            "回流泵至三通",
            "回流返回",
            "馏出产品",
            "塔底至再沸器",
            "再沸蒸气返回",
            "塔底产品",
        ],
        _ => &[],
    };
    let id = l.port;
    let role = roles.get(usize::from(id)).copied().unwrap_or("未知");
    let mut parts = vec![if kind == Kind::RefluxColumn {
        format!("线路 {}　{role}", u16::from(id) + 1)
    } else {
        format!("端口 {id}　{role}")
    }];
    for (name, id) in [("罐", l.tank_id), ("泵", l.pump_id), ("阀", l.valve_id)] {
        if let Some(id) = id {
            parts.push(format!("{name} #{id}"));
        }
    }
    parts.push(l.message.clone());
    parts.join("  ·  ")
}

pub(super) fn status(state: Assembly<'_>) -> (Color32, &'static str) {
    use theme::{ACCENT, DANGER, GOOD, MUTED};
    match state {
        Assembly::Unsupported => (MUTED, "不支持"),
        Assembly::Idle => (MUTED, "尚未检查"),
        Assembly::Waiting => (ACCENT, "等待结构检查…"),
        Assembly::Retry => (ACCENT, "未收到报告，可重新检查。"),
        Assembly::Invalidated => (DANGER, "设备有变化，报告已失效，请重新检查。"),
        Assembly::Report(r) => match r.status {
            AssemblyStatus::Complete => (GOOD, "接管完整"),
            AssemblyStatus::Incomplete => (ACCENT, "接管不完整"),
            AssemblyStatus::Rejected => (DANGER, "检查被拒绝，可重新检查。"),
            AssemblyStatus::Stale => (DANGER, "报告已失效，请重新检查。"),
        },
    }
}

pub(super) fn show(ui: &mut Ui, v: &View<'_>) {
    let Some((_, description)) = scope(v.device.kind) else {
        return;
    };
    ui.colored_label(theme::MUTED, description);
    ui.colored_label(theme::MUTED, "仅检查接管结构，不能证明工艺合格或已投运。");
    let (color, summary) = status(v.assembly);
    if let Assembly::Report(r) = v.assembly {
        ui.colored_label(
            color,
            format!("{summary}　主机 #{}　请求 #{}", r.master_id, r.request_id),
        );
        ui.label(&r.message);
        if matches!(
            r.status,
            AssemblyStatus::Complete | AssemblyStatus::Incomplete
        ) {
            for l in &r.lines {
                let (tint, label) = if l.valid {
                    (theme::GOOD, "通过")
                } else {
                    (theme::DANGER, "待处理")
                };
                ui.colored_label(tint, format!("{label}　{}", line(r.master_kind, l)));
            }
        }
    } else {
        ui.colored_label(color, summary);
    }
}
