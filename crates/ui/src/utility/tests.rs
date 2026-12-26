//! Numbers identify test buttons only. Offline Controller cannot issue utility actions.
use super::*;
use exa_client_runtime::{
    inspection::{Instruments, Target},
    Scope,
};
use exa_protocol::{InventoryEntry, UtilityAction, UtilityResult};

mod interaction;

type Lines = Vec<Row<Action<u32>>>;

fn enabled(rows: &[Row<Action<u32>>]) -> Vec<Action<u32>> {
    rows.iter()
        .filter_map(|r| match r {
            Row::Button { action, .. } => *action,
            _ => None,
        })
        .collect()
}

fn text(rows: &[Row<Action<u32>>]) -> String {
    rows.iter()
        .map(|r| match r {
            Row::Warning(s) | Row::Note(s) | Row::Button { label: s, .. } => s.as_str(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fuel(slot: u8) -> model::Fuel {
    model::Fuel {
        slot,
        entry: InventoryEntry {
            item_id: "exa:wood".into(),
            quantity: 2,
            instance: None,
        },
        summary: format!("第 {} 格 · 原木 × 1（持有 2）· 增加 240000000 mJ", slot + 1),
    }
}

#[test]
fn load_requires_the_original_slot_and_action_even_with_identical_labels() {
    let mut selection = Selection::default();
    let choices = [fuel(0), fuel(11)];
    let draw = |s: &mut Selection<u32>, version| {
        let mut rows = Lines::new();
        s.fuels(&mut rows, &choices, |i| Some(version + u32::from(i)));
        rows
    };
    let first = draw(&mut selection, 100);
    assert_eq!(enabled(&first).len(), 2);
    assert_eq!(selection.take_action(enabled(&first)[1]), None);
    let selected = draw(&mut selection, 100);
    assert!(
        text(&selected).contains("装入第 12 格 × 1"),
        "Wrong fuel slot or quantity"
    );
    let load = enabled(&selected)[2];
    assert_eq!(load, Action(Click::Apply(111)));
    let replaced = draw(&mut selection, 200);
    assert_eq!(text(&replaced), text(&first));
    assert_ne!(enabled(&replaced), enabled(&first));
    assert_eq!(enabled(&draw(&mut selection, 100)).len(), 2);
    assert!(selection.take_action(enabled(&first)[1]).is_none());
    let mut empty = Lines::new();
    selection.fuels(&mut empty, &[], |_| None);
    assert!(enabled(&empty).is_empty());
    assert_eq!(enabled(&draw(&mut selection, 100)).len(), 2);
}

fn batch(s: &mut Selection<u32>, version: u32) -> Lines {
    let mut rows = Lines::new();
    s.batch(&mut rows, |n| Some(version + n));
    rows
}

#[test]
fn whole_batch_and_limits_follow_the_displayed_version() {
    let mut s = Selection::default();
    let mut current = batch(&mut s, 100);
    assert!(
        text(&current).contains("整批领取 1 份"),
        "Wrong claim amount"
    );
    assert_eq!(enabled(&current).len(), 4);
    for (step, n) in [
        (Step::More, 2),
        (Step::MoreTen, 12),
        (Step::Less, 11),
        (Step::LessTen, 1),
        (Step::Max, 64),
        (Step::Less, 63),
        (Step::MoreTen, 64),
        (Step::One, 1),
        (Step::More, 2),
        (Step::LessTen, 1),
        (Step::Max, 64),
    ] {
        let click = Action(Click::Adjust(step, 101));
        assert!(enabled(&current).contains(&click));
        assert_eq!(s.take_action(click), None);
        current = batch(&mut s, 100);
        assert_eq!(enabled(&current)[0], Action(Click::Apply(100 + n)));
    }
    assert_eq!(enabled(&current).len(), 4);
    assert_eq!(enabled(&batch(&mut s, 200))[0], Action(Click::Apply(201)));
    assert_eq!(enabled(&batch(&mut s, 100))[0], Action(Click::Apply(101)));
}

fn water() -> Lines {
    let mut rows = Lines::new();
    rows::decision(
        &mut rows,
        UtilityAction::DrainWater {
            expected_moles: 13.876543210987,
            expected_internal_energy_j: 20900.0000001,
        },
        "约 0.25 L，不会获得饮用水。",
        21,
        22,
    );
    rows
}

#[test]
fn review_has_no_confirm_action_and_expanded_loss_is_not_rounded() {
    let mut rows = Lines::new();
    rows::review(&mut rows, false, None);
    assert!(enabled(&rows).is_empty());
    assert!(text(&rows).contains("先停机"), "Missing stop requirement");
    rows::review(&mut rows, true, Some(20));
    assert_eq!(enabled(&rows), [Action(Click::Apply(20))]);
    let water = water();
    assert!(text(&water).contains("13.876543210987 mol"));
    assert!(text(&water).contains("20900.0000001 J"));
    assert_eq!(
        enabled(&water),
        [Action(Click::Apply(21)), Action(Click::Apply(22))]
    );
    rows.clear();
    rows::decision(
        &mut rows,
        UtilityAction::DiscardFuel {
            expected_millijoules: 238200001,
        },
        "丢弃全部 238200001 mJ 燃料，不返还物品。",
        31,
        32,
    );
    assert!(text(&rows).contains("238200001 mJ"));
    assert!(
        text(&rows).contains("取消\n确认弃置"),
        "Missing discard confirmation controls"
    );
    assert_eq!(enabled(&rows)[1], Action(Click::Apply(32)));
}

#[test]
fn receipt_does_not_turn_pending_or_superseded_into_success() {
    let finished = |success| {
        UtilityStatus::Finished(UtilityResult {
            request_id: 9,
            id: 7,
            success,
            message: "服务端回执".into(),
        })
    };
    for (status, expected, warning) in [
        (
            UtilityStatus::Pending {
                request_id: 9,
                id: 7,
            },
            "等待设备 #7",
            false,
        ),
        (finished(true), "已完成　服务端回执", false),
        (finished(false), "已拒绝　服务端回执", true),
        (
            UtilityStatus::Superseded {
                request_id: 9,
                id: 7,
            },
            "结果不明",
            true,
        ),
    ] {
        let mut rows = Lines::new();
        rows::feedback(&mut rows, Some(&status), None);
        assert!(
            text(&rows).contains("本人请求 #9"),
            "Missing request number"
        );
        assert!(text(&rows).contains(expected));
        assert_eq!(matches!(rows[0], Row::Warning(_)), warning);
        assert!(enabled(&rows).is_empty());
    }
}

#[test]
fn read_only_panel_keeps_nearby_wiring_separate_from_server_fault() {
    let mut utility = Utility::default();
    let target = Target {
        scope: Scope::default(),
        id: 7,
        revision: 2,
    };
    let hints = model::UtilityHints {
        server_status: Some("供电不足".into()),
        power: "近区推断 · 同网可见 1 台发电机".into(),
        water: Some("近区常压罐 #4".into()),
    };
    let panel = model::Panel {
        target,
        meters: model::Meters {
            kind: Kind::WaterIntake,
            enabled: Some(true),
            stock: None,
            wire_faces: 0b101001,
            instruments: Instruments {
                status: "供电不足",
                temperature_k: None,
                pressure_pa: None,
                flow_m3_s: None,
                tee_throughput_m3_s: None,
                design_capacity_m3: None,
                liquid_m3: None,
                thermal: None,
            },
        },
        hints: Some(&hints),
        controls: None,
        confirmation: None,
        status: None,
        error: Some("确认已过期"),
    };
    let extra = utility.build(panel, &mut RawInput::default());
    assert_eq!(extra.target, target);
    assert!(extra
        .rows
        .iter()
        .all(|row| !matches!(row, Row::Button { .. })));
    let has = |s| {
        extra
            .rows
            .iter()
            .any(|row| matches!(row, Row::Note(t) if t.contains(s)))
    };
    assert!(
        has("−X、+Y、+Z") && has("近区推断") && has("近区常压罐 #4"),
        "Wrong inferred connections or tank identity"
    );
    assert!(
        !has("0 L/s") && !has("已供电"),
        "Unverified flow or power appeared confirmed"
    );
    assert!(
        matches!(&extra.rows[0], Row::Warning(t) if t == "确认已过期"),
        "Missing expired confirmation warning"
    );
}
