//! 批次必须匹配审核路线指定的操作。点击使用前一帧实际移动到的位置。
use super::*;

#[derive(Default)]
pub(super) enum Command {
    #[default]
    Before,
    Slash,
    Typed,
    Sent,
}

impl Command {
    pub fn advance(&mut self, event: &Value) -> Result<()> {
        let key = event["key"].as_str();
        let text = event["virtual"] == "text";
        *self = match (&*self, key, text) {
            (Self::Before, Some("Slash"), false) => Self::Slash,
            (Self::Slash, None, true) if event["text"] == "industry kit" => Self::Typed,
            (Self::Typed, Some("Enter"), false) => Self::Sent,
            (_, Some("Slash" | "Enter"), _) | (_, _, true) => anyhow::bail!("命令输入异常"),
            (Self::Before | Self::Sent, _, _) => return Ok(()),
            _ => anyhow::bail!("命令中途出现其他输入"),
        };
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Pointer {
    hover: Option<(&'static str, [f64; 2])>,
    held: Option<&'static str>,
}

fn center(layout: &Value, target: &str) -> Result<[f64; 2]> {
    let boxes = &layout["boxes"];
    if target == "视角" {
        ensure!(layout["panel"] == "None" && layout["consumes"] == false);
        rect(&boxes["free"])?;
        return Ok([640., 400.]);
    }
    ensure!(layout["consumes"] == true && layout["panel"] != "None");
    let [x, y, u, v] = rect(&boxes[target])?;
    Ok([(x + u) * 0.5, (y + v) * 0.5])
}

impl Pointer {
    pub fn hover(&mut self, layout: &Value, target: &'static str) -> Result<Value> {
        ensure!(self.held.is_none() && self.hover.is_none());
        let point = center(layout, target)?;
        self.hover = Some((target, point));
        Ok(json!({"virtual":"hover","target":target,"pixel":point}))
    }

    pub fn down(&mut self, layout: &Value, target: &'static str) -> Result<Value> {
        let (name, point) = self.hover.take().context("未移动到目标")?;
        ensure!(name == target && self.held.is_none());
        let current = center(layout, target)?;
        ensure!(close(point, current), "按下前目标发生位移");
        self.held = Some(target);
        let used = target != "视角";
        Ok(json!({"virtual":"left-down","pixel":point,"target":target,
            "ui_consumed":used,"handled":used}))
    }

    pub fn up(&mut self, target: &str) -> Result<Value> {
        ensure!(self.held.take() == Some(target), "释放与按下不配对");
        Ok(json!({"virtual":"left-up","target":target}))
    }
}

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    // 布局和物理坐标来自 f32，容差只覆盖中心求和的舍入。
    a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 0.0002)
}

pub(super) fn pixel(expected: &mut Value, actual: &Value) -> Result<()> {
    if let Some(point) = expected.get_mut("pixel") {
        let recorded = &actual["pixel"];
        ensure!(close(
            serde_json::from_value(point.clone())?,
            serde_json::from_value(recorded.clone())?
        ));
        *point = recorded.clone();
    }
    Ok(())
}

pub(super) fn motion(last: &mut Option<[f64; 2]>, point: [f32; 3], row: &Value) -> Result<Value> {
    ensure!(serde_json::from_value::<[f32; 3]>(row["point"].clone())? == point);
    let eye = serde_json::from_value::<[f32; 3]>(row["eye"].clone())?;
    ensure!(eye.into_iter().chain(point).all(f32::is_finite));
    let az = row["yaw"].as_f64().context("相机方位")?;
    let el = row["pitch"].as_f64().context("相机俯仰")?;
    let tau = std::f64::consts::TAU;
    ensure!((0.0..tau).contains(&az) && el.abs() <= 1.450001);
    if let Some([a, b]) = *last {
        let delta = (az - a).rem_euclid(tau);
        ensure!(delta.min(tau - delta) < 1e-5 && (el - b).abs() < 1e-5);
    }
    let [x, y, z] = std::array::from_fn(|i| f64::from(point[i] - eye[i]));
    ensure!(x.hypot(z).hypot(y) > 0.);
    let yaw = x.atan2(-z);
    let pitch = y.atan2(x.hypot(z));
    let dx = row["dx"].as_f64().context("水平转向")?;
    let dy = row["dy"].as_f64().context("垂直转向")?;
    ensure!((az + dx * 0.0025 - yaw).abs() < 1e-5);
    ensure!((el - dy * 0.0025 - pitch).abs() < 1e-5);
    *last = Some([yaw.rem_euclid(tau), pitch.clamp(-1.45, 1.45)]);
    Ok(
        json!({"virtual":"motion","dx":row["dx"],"dy":row["dy"],"point":row["point"],
        "eye":row["eye"],"yaw":row["yaw"],"pitch":row["pitch"]}),
    )
}

/// 关页时的阻挡可以延续到新的布局帧。首个可输入帧必须立即进入悬停。
pub(super) fn available(f: &Value, blocked: bool) -> Result<bool> {
    let l = &f["layout"];
    ensure!(l["panel"] == "None" && l["consumes"] == blocked);
    ensure!(f["capture"] == "Free" && f["after_capture"] == "Free");
    ensure!(f["after_panel"] == "None" && f["readback"] == false);
    if blocked {
        return Ok(false);
    }
    ensure!(f["after_consumes"] == false);
    center(l, "视角")?;
    Ok(true)
}
