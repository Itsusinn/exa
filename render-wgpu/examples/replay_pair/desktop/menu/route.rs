use super::{records, ADAPTER, LARGE, PROFILE, SHOTS, SMALL};
use anyhow::{ensure, Context, Result};
use records::{fields, number};
use serde_json::{json, Value};

// 每行先呈现，再派发并检查页面、焦点，最后才允许一批虚拟输入。
// 回读步骤可以等待动效，调整尺寸可等待系统；其余步骤必须只占一次呈现。
type Step = (&'static str, &'static str, &'static str, &'static str);
const HOME: &str = "Home";
const SINGLE: &str = "SinglePlayer";
const MULTI: &str = "Multiplayer";
const PREFS: &str = "Settings";
const STEPS: &[Step] = &[
    ("Focus", HOME, "", "focus"),
    ("Home", HOME, "单人游戏", ""),
    ("River", HOME, "单人游戏", "ArrowDown"),
    ("Down", HOME, "多人游戏", "ArrowUp"),
    ("Up", HOME, "单人游戏", "Enter"),
    ("OpenSingle", SINGLE, "", ""),
    ("Single", SINGLE, "沙盒世界", "Escape"),
    ("BackSingle", HOME, "", ""),
    ("MultiplayerButton", HOME, "单人游戏", "left-down"),
    ("MultiplayerPress", HOME, "单人游戏", "left-up"),
    ("OpenMulti", MULTI, "", ""),
    ("Server", MULTI, "服务器地址与端口", "Tab"),
    ("Name", MULTI, "玩家名称", "select-all"),
    ("Selected", MULTI, "玩家名称", "ime-preedit"),
    ("Composing", MULTI, "玩家名称", "ime-commit-echo"),
    ("Multi", MULTI, "玩家名称", "Escape"),
    ("BackMulti", HOME, "", ""),
    ("ToSettings", HOME, "多人游戏", "ArrowDown"),
    ("SettingsButton", HOME, "设置", "Enter"),
    ("OpenSettings", PREFS, "", ""),
    ("Auto", PREFS, "界面缩放", "ArrowRight"),
    ("Saving", PREFS, "界面缩放", ""),
    ("Settings", PREFS, "界面缩放", "resize"),
    ("Resizing", PREFS, "界面缩放", "Escape"),
    ("BackSettings", HOME, "", ""),
    ("Small", HOME, "设置", "left-down"),
    ("ExitPress", HOME, "设置", "left-up"),
    ("Exiting", "None", "", ""),
];

fn shot(stage: &str) -> Option<&'static str> {
    ["Home", "River", "Single", "Multi", "Settings", "Small"]
        .iter()
        .position(|s| *s == stage)
        .map(|i| SHOTS[i])
}

fn real(f: &Value, key: &str) -> Result<f64> {
    f[key].as_f64().with_context(|| format!("缺少 {key}"))
}

fn input(row: &Value, key: &str, frame: &Value) -> Result<()> {
    let mut expected = json!({"virtual":key,"after_present":frame["present"]});
    if key == "resize" {
        expected["request_size"] = json!(SMALL);
    }
    if key == "left-down" {
        let [x, y]: [f64; 2] = serde_json::from_value(row["pixel"].clone())?;
        let [w, h]: [f64; 2] = serde_json::from_value(frame["size"].clone())?;
        let ppp = real(frame, "ppp")?;
        // 左侧按钮列，第二行多人和第四行退出。用文字中心，避开相邻按钮。
        let dy = if frame["stage"] == "Small" { 140. } else { 32. };
        ensure!(
            (20.0..80.0).contains(&((x - 0.08 * w) / ppp))
                && ((y - 0.5 * h) / ppp - dy).abs() < 23.,
            "点击偏离菜单按钮"
        );
        expected["pixel"] = row["pixel"].clone();
    }
    ensure!(row == &expected, "虚拟事件不符，预期 {expected}");
    Ok(())
}

fn check_frame(f: &Value, prev: &Value, step: Step, count: u64, small: bool) -> Result<()> {
    let (stage, page, focus, _) = step;
    let action = match stage {
        "Saving" => "Settings",
        "Exiting" => "RequestExit",
        _ => "None",
    };
    let label = (!focus.is_empty()).then_some(focus);
    let scale = if stage == "Saving" {
        json!(100)
    } else {
        prev["after_scale_percent"].clone()
    };
    let png = if f["readback"] == true {
        Some(shot(stage).context("非预期回读")?)
    } else {
        None
    };
    let dpi = real(f, "dpi")?;
    let ppp = real(f, "ppp")?;
    let ratio = if small { 0.8 } else { 1. };
    ensure!(dpi > 0. && (ppp - dpi.max(0.5) * ratio).abs() < 1e-5);
    ensure!(count == 1 || prev["dpi"] == f["dpi"], "非预期 DPI 变化");
    let seconds = real(f, "seconds")?;
    ensure!(seconds >= real(prev, "seconds")? && seconds < 90.);
    let labels = match prev["after_page"].as_str() {
        Some(HOME) => 4,
        Some("None") | None => anyhow::bail!("非法页面"),
        _ => 1,
    };
    let expected = json!({
        "present":count,"stage":stage,"size":if small { SMALL } else { LARGE },
        "dpi":f["dpi"],"ppp":f["ppp"],"seconds":f["seconds"],
        "page":prev["after_page"],"focus":prev["after_focus"],
        "scale_percent":prev["after_scale_percent"],"action":action,
        "after_page":page,"after_focus":label,"after_scale_percent":scale,
        "readback":png.is_some(),"png":png,"focused":stage != "Focus",
        "home_labels":labels,"preedit":stage == "Composing",
        "committed":matches!(stage,"Multi"|"BackMulti"),
        "percent":prev["after_page"] == PREFS && prev["after_scale_percent"] == 100,
        "flow":if stage == "Exiting" { "Exited" } else { "Home" },
        "capture":"Free","connected":false,"local_running":false,"shutdown_pending":false,
        "solid":0,"near":0,"pending":0,"columns":0
    });
    fields(f, &expected)?;
    ensure!(f == &expected, "帧内存在多余字段");
    Ok(())
}

pub(super) fn timeline(log: &[Value], result: &Value, report: &Value) -> Result<Value> {
    let pid = number(report, "pid")?;
    ensure!(pid > 0 && pid <= u32::MAX as u64);
    fields(
        report,
        &json!({"window_pid":pid,"exit":0,"window_exit":0,"timeout":false,
            "mode":"native-menu","profile":PROFILE}),
    )?;
    let desktop = report["desktop"].as_str().context("桌面名")?;
    let mut rows = Vec::new();
    let mut os = Vec::new();
    let mut us = 0;
    let mut resize = None;
    for row in log {
        ensure!(row.as_object().is_some_and(|m| m.len() == 2));
        let now = number(row, "us")?;
        ensure!((us..90_000_000).contains(&now), "事件时间异常");
        us = now;
        let f = &row["data"];
        // 窗口创建期间系统可能先报告桌面工作区大小，此时尚未呈现。
        let initial_size = rows.len() == 2
            && serde_json::from_value::<[u32; 2]>(f["os_size"].clone())
                .is_ok_and(|size| size.iter().all(|n| *n > 0));
        if f.as_object().is_some_and(|m| m.len() == 1)
            && (f["os_focus"].is_boolean()
                || f["os_dpi"].as_f64().is_some_and(|v| v > 0.)
                || initial_size
                || f["os_size"] == json!(LARGE)
                || f["os_size"] == json!(SMALL))
        {
            if f["os_size"] == json!(SMALL) {
                resize.get_or_insert(rows.len());
            }
            os.push(row);
        } else {
            rows.push((us, f));
        }
    }
    let [(_, start), (_, gpu), body @ .., (end, done)] = rows.as_slice() else {
        anyhow::bail!("缺少启动或结束记录")
    };
    ensure!(*start == &json!({"pid":pid,"desktop":desktop,"input":"virtual"}));
    fields(
        gpu,
        &json!({"adapter":ADAPTER,"backend":"Vulkan","kind":"DiscreteGpu"}),
    )?;
    ensure!(gpu.as_object().is_some_and(|m| m.len() == 5));
    for key in ["driver", "driver_info"] {
        ensure!(gpu[key].as_str().is_some_and(|s| !s.is_empty()));
    }
    let initial = json!({"after_page":HOME,"after_focus":null,"after_scale_percent":0,"seconds":0});
    let mut prev = &initial;
    let mut i = 0;
    let mut count = 0;
    let mut small = false;
    let mut shots = Vec::new();
    let mut inputs = Vec::new();
    let mut home = 0.;
    let mut saved = 0;
    for &step in STEPS {
        let (stage, _, _, key) = step;
        loop {
            let (_, f) = *body.get(i).context("缺少呈现")?;
            i += 1;
            count += 1;
            if stage == "Resizing" && f["size"] == json!(SMALL) {
                small = true;
            }
            check_frame(f, prev, step, count, small)
                .with_context(|| format!("第 {count} 帧 {stage}"))?;
            prev = f;
            if stage == "Saving" {
                saved = count;
            }
            if shot(stage).is_some() {
                if f["readback"] == false {
                    continue;
                }
                if stage == "Home" {
                    home = real(f, "seconds")?;
                } else if stage == "River" {
                    ensure!(real(f, "seconds")? - home >= 1., "河谷运动观察不足一秒");
                }
                shots.push(f);
            }
            if stage != "Resizing" || small {
                break;
            }
        }
        if !key.is_empty() {
            let (_, row) = *body.get(i).context("缺少虚拟事件")?;
            input(row, key, prev)?;
            inputs.push(row);
            i += 1;
            if key == "resize" {
                ensure!(
                    resize.is_some_and(|at| (i + 2..body.len() + 2).contains(&at)),
                    "缺少请求后的系统尺寸事件"
                );
            }
        }
    }
    ensure!(
        body.len() == i && *done == result && *end == us,
        "退出记录不匹配"
    );
    let elapsed = number(result, "elapsed_ms")?;
    ensure!((body[i - 1].0 / 1000..=us / 1000).contains(&elapsed));
    ensure!(
        result
            == &json!({"desktop":desktop,"profile":PROFILE,"passed":true,
            "controller":"Exited","presented":count,"elapsed_ms":elapsed,"readbacks":SHOTS,
            "system_input":false,"scanout_verified":false,"scale_percent":100,
            "connected":false,"local_running":false}),
        "菜单最终报告错误"
    );
    Ok(
        json!({"gpu":gpu,"os_events":os,"shots":shots,"virtual":inputs,
        "saved_present":saved,"exit_present":count,"elapsed_ms":elapsed}),
    )
}
