use super::{model, Action, Click, Kind, Row, Selection, Step, UtilityStatus};
use exa_protocol::UtilityAction;

type Rows<T> = Vec<Row<Action<T>>>;

pub(super) fn button<T>(rows: &mut Rows<T>, label: impl Into<String>, click: Option<Click<T>>) {
    rows.push(Row::Button {
        label: label.into(),
        action: click.map(Action),
    });
}

impl<T: Copy + Eq> Selection<T> {
    pub(super) fn fuels(
        &mut self,
        rows: &mut Rows<T>,
        fuels: &[model::Fuel],
        load: impl Fn(u8) -> Option<T>,
    ) {
        let mut retained = false;
        for f in fuels {
            let Some(action) = load(f.slot) else { continue };
            let selected = match *self {
                Self::Fuel(slot, old) if slot == f.slot && old == action => Some(old),
                _ => None,
            };
            let label = if selected.is_some() {
                format!("已选　{}", f.summary)
            } else {
                f.summary.clone()
            };
            button(rows, label, Some(Click::Select(f.slot, action)));
            if let Some(original) = selected {
                // Keep load beside the selected slot to avoid returning to the top of long lists.
                retained = true;
                button(
                    rows,
                    format!("装入第 {} 格 × 1", f.slot + 1),
                    Some(Click::Apply(original)),
                );
            }
        }
        if !retained {
            *self = Self::None;
            let label = if fuels.is_empty() {
                "没有可整件装入的燃料"
            } else {
                "请先选择随身燃料格"
            };
            button(rows, label, None);
        }
    }

    pub(super) fn batch(&mut self, rows: &mut Rows<T>, collect: impl Fn(u32) -> Option<T>) {
        // Use single-portion actions only to identify device and inventory revisions. Retain the actual batch action for claiming.
        let Some(key) = collect(1) else {
            *self = Self::None;
            return;
        };
        let n = self.count(key);
        *self = Self::Batch(n, key);
        rows.push(Row::Note(
            "制水每份消耗 0.5 L 原水和 300 J。领取只取成品，库存或背包容量不足时整批不取。".into(),
        ));
        button(
            rows,
            format!("整批领取 {n} 份饮用水"),
            collect(n).map(Click::Apply),
        );
        for (label, step) in [
            ("单份", Step::One),
            ("−10", Step::LessTen),
            ("−1", Step::Less),
            ("+1", Step::More),
            ("+10", Step::MoreTen),
            ("64 份", Step::Max),
        ] {
            button(
                rows,
                label,
                (step.change(n) != n).then_some(Click::Adjust(step, key)),
            );
        }
    }
}

pub(super) fn review<T>(rows: &mut Rows<T>, drain: bool, action: Option<T>) {
    let (label, note) = if drain {
        ("排空原水…", "原水全部损失，不会获得饮用水。")
    } else {
        ("弃置燃料…", "先停机再弃置。全部燃料损失，不返还物品。")
    };
    rows.push(Row::Warning(note.into()));
    button(rows, label, action.map(Click::Apply));
}

pub(super) fn decision<T>(
    rows: &mut Rows<T>,
    loss: UtilityAction,
    summary: &str,
    cancel: T,
    confirm: T,
) {
    rows.push(Row::Warning(summary.into()));
    let label = match loss {
        UtilityAction::DiscardFuel { .. } => Some("确认弃置"),
        UtilityAction::DrainWater {
            expected_moles,
            expected_internal_energy_j,
        } => {
            rows.push(Row::Warning(format!(
                "精确损耗　{expected_moles} mol 原水，内能 {expected_internal_energy_j} J。"
            )));
            Some("确认排空")
        }
        _ => None,
    };
    button(rows, "取消", Some(Click::Apply(cancel)));
    if let Some(label) = label {
        button(rows, label, Some(Click::Apply(confirm)));
    }
}

pub(super) fn feedback<T>(rows: &mut Rows<T>, status: Option<&UtilityStatus>, error: Option<&str>) {
    match status {
        Some(UtilityStatus::Pending { request_id, id }) => rows.push(Row::Note(format!(
            "本人请求 #{request_id} 已入队，等待设备 #{id} 的服务端回执。"
        ))),
        Some(UtilityStatus::Finished(r)) => {
            let request = r.request_id;
            let message = &r.message;
            rows.push(if r.success {
                Row::Note(format!("上次本人请求 #{request} 已完成　{message}"))
            } else {
                Row::Warning(format!("上次本人请求 #{request} 已拒绝　{message}"))
            });
        }
        Some(UtilityStatus::Superseded { request_id, .. }) => rows.push(Row::Warning(format!(
            "本人请求 #{request_id} 结果不明，请核对设备和背包。不会自动重试。"
        ))),
        _ => {}
    }
    if let Some(reason) = error.filter(|s| !s.is_empty()) {
        rows.push(Row::Warning(reason.into()));
    }
}

// Read switches, faults, flow, level, fuel and output from top meters. Wiring indicates local contact only.
pub(super) fn hints<T>(
    rows: &mut Rows<T>,
    meters: &model::Meters<'_>,
    hints: Option<&model::UtilityHints>,
) {
    if meters.kind == Kind::Tank {
        return;
    }
    let directions = directions(meters.wire_faces);
    let state = if meters.instruments.status.is_empty() {
        "供电未测"
    } else {
        "实际供电看服务端状态"
    };
    rows.push(Row::Note(format!("近区接线面　{directions}。{state}。")));
    if let Some(hints) = hints {
        if let Some(water) = &hints.water {
            rows.push(Row::Note(water.clone()));
        }
        rows.push(Row::Note(hints.power.clone()));
    }
}

pub(crate) fn directions(wire_faces: u8) -> String {
    let faces: Vec<_> = ["−X", "+X", "−Y", "+Y", "−Z", "+Z"]
        .into_iter()
        .enumerate()
        .filter_map(|(i, face)| (wire_faces & (1 << i) != 0).then_some(face))
        .collect();
    if faces.is_empty() {
        "未见连接".into()
    } else {
        faces.join("、")
    }
}
