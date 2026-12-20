use anyhow::{ensure, Context, Result};
use serde::{
    de::{self, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use std::{
    fmt,
    fs::{self, File},
    io::{BufRead, BufReader, Lines},
    path::Path,
};

// Value alone silently accepts duplicate keys. Reject them even inside plan and edit.
struct Record(Value);
impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Unique).map(Record)
    }
}
struct Unique;
impl<'de> Visitor<'de> for Unique {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON with unique fields")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut obj = serde_json::Map::new();
        while let Some((k, v)) = map.next_entry::<String, Record>()? {
            if obj.contains_key(&k) {
                return Err(de::Error::custom(format!("duplicate field {k}")));
            }
            obj.insert(k, v.0);
        }
        Ok(Value::Object(obj))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut a = Vec::new();
        while let Some(v) = seq.next_element::<Record>()? {
            a.push(v.0);
        }
        Ok(Value::Array(a))
    }
    fn visit_str<E>(self, s: &str) -> Result<Value, E> {
        Ok(s.into())
    }
    fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
        Ok(b.into())
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
        Ok(n.into())
    }
    fn visit_f64<E>(self, n: f64) -> Result<Value, E> {
        // B3 encodes manifest numbers as doubles, including IDs and signed centers.
        Ok(if n.fract() == 0. && n.abs() < (1u64 << 53) as f64 {
            (n as i64).into()
        } else {
            n.into()
        })
    }
}

pub fn parse(s: &str) -> Result<Value> {
    Ok(serde_json::from_str::<Record>(s)?.0)
}

pub struct Log(Lines<BufReader<File>>);
impl Log {
    pub fn open(dir: &Path, name: &str) -> Result<Self> {
        Ok(Self(BufReader::new(File::open(dir.join(name))?).lines()))
    }
    pub fn next(&mut self) -> Result<Value> {
        parse(&self.0.next().context("truncated batch log")??)
    }
    pub fn finish(mut self) -> Result<()> {
        ensure!(self.0.next().is_none(), "unexpected trailing record");
        Ok(())
    }
}

pub fn fields(row: &Value, expected: &Value) -> Result<()> {
    for (k, v) in expected.as_object().context("expected object")? {
        let actual = row.get(k).with_context(|| format!("missing {k}"))?;
        if actual != v {
            if let (Some(a), Some(b)) = (actual.as_array(), v.as_array()) {
                let pos = a
                    .iter()
                    .zip(b)
                    .position(|(x, y)| x != y)
                    .unwrap_or(a.len().min(b.len()));
                anyhow::bail!("{k}[{pos}] expected {:?}, got {:?}", b.get(pos), a.get(pos));
            }
            anyhow::bail!("{k} expected {v}, got {actual}");
        }
    }
    Ok(())
}

pub fn number(row: &Value, k: &str) -> Result<u64> {
    row[k]
        .as_u64()
        .with_context(|| format!("missing or invalid unsigned integer {k}"))
}
pub fn float(row: &Value, k: &str, expected: f32) -> Result<()> {
    ensure!(
        row[k].as_f64().map(|n| n as f32) == Some(expected),
        "{k} expected {expected}, got {}",
        row[k]
    );
    Ok(())
}

pub fn pose(row: &Value, f: &exa_render_scene::Frame) -> Result<()> {
    float(row, "yaw", f.yaw)?;
    float(row, "pitch", f.pitch)?;
    ensure!(
        serde_json::from_value::<[f32; 3]>(row["eye"].clone())? == f.eye,
        "eye differs"
    );
    Ok(())
}

pub fn result(dir: &Path) -> Result<Value> {
    parse(&fs::read_to_string(dir.join("result.json"))?)
}

// The original B4 JSON predates adapter selection. Require the actual launch log
// for that schema, including the callback totals independently of the JSON.
fn legacy_adapter(w: &Value, log: &str, batches: usize) -> Result<()> {
    ensure!(
        w.get("expected").is_none() && w.get("device_type").is_none(),
        "expected original B4 schema"
    );
    let mut lines = log.lines();
    let adapter = lines.next().context("missing AdapterInfo")?;
    let prefix = format!("AdapterInfo {{ name: {}, vendor: ", w["adapter"]);
    let rest = adapter.strip_prefix(&prefix).context("B4 adapter name")?;
    let (vendor, rest) = rest.split_once(", device: ").context("B4 vendor")?;
    let (device, rest) = rest.split_once(", device_type: ").context("B4 device")?;
    vendor.parse::<u32>()?;
    device.parse::<u32>()?;
    let details = format!(
        "DiscreteGpu, device_pci_bus_id: {}, driver: {}, driver_info: {}, backend: Vulkan, ",
        w["pci"], w["driver"], w["driver_info"]
    );
    ensure!(
        rest.starts_with(&details) && rest.ends_with(" }"),
        "B4 hardware or driver mismatch"
    );
    ensure!(
        lines.next()
            == Some(format!("completed {batches} batches, {batches} GPU callbacks").as_str())
            && lines.next().is_none(),
        "B4 completion log"
    );
    Ok(())
}

pub fn graphics(
    g: &Value,
    w: &Value,
    m: &exa_render_scene::Manifest,
    b4_log: Option<&Path>,
) -> Result<()> {
    for settings in [g, w] {
        fields(settings, &json!({"viewport":m.viewport,"scale":1}))?;
        float(settings, "fov", m.frames[0].fov_y_deg)?;
        float(settings, "near", m.clip[0])?;
        float(settings, "far", m.clip[1])?;
    }
    for (obj, key) in [
        (g, "adapter"),
        (g, "version"),
        (g, "api"),
        (w, "driver"),
        (w, "driver_info"),
        (w, "adapter_limits"),
        (w, "device_limits"),
    ] {
        ensure!(
            obj[key].as_str().is_some_and(|s| !s.trim().is_empty()),
            "missing graphics {key}"
        );
    }
    fields(
        g,
        &json!({"method":"forward_plus","driver":"vulkan","display":"Windows",
        "msaa":0,"aa":0,"taa":false,"vsync":0,"max_fps":0}),
    )?;
    fields(
        w,
        &json!({"adapter":g["adapter"],"backend":"Vulkan","color":"Rgba8UnormSrgb",
        "depth":"Depth32Float","samples":1,"reverse_z":true,"presentation":false,"max_fps":null,"vsync":null}),
    )?;
    ensure!(w["pci"].is_string(), "missing PCI field");
    if let Some(path) = b4_log {
        return legacy_adapter(
            w,
            &fs::read_to_string(path)?,
            m.frames.iter().map(|f| f.batches.len()).sum(),
        );
    }
    let expected = w.get("expected").context("missing adapter selection")?;
    ensure!(
        (expected.is_null() || expected == &w["adapter"])
            && matches!(
                w["device_type"].as_str(),
                Some("IntegratedGpu" | "DiscreteGpu")
            ),
        "invalid wgpu adapter"
    );
    Ok(())
}

#[derive(Default)]
pub struct Timeline {
    frame: u64,
    pub start: u64,
    pub end: u64,
    pub done: u64,
}

impl Timeline {
    pub fn check(&mut self, row: &Value, wgpu: bool, readback: bool) -> Result<()> {
        let frame = number(row, "draw_frame")?;
        if self.frame == 0 {
            self.start = number(row, "start_us")?;
        }
        ensure!(
            frame > 0 && ((!wgpu && self.frame == 0) || self.frame.checked_add(1) == Some(frame)),
            "non-contiguous draw_frame {frame}"
        );
        self.frame = frame;
        for key in [
            "start_us",
            "ready_us",
            "published_us",
            "checked_us",
            "pre_draw_us",
            "encoded_us",
            "submit_us",
            "post_draw_us",
            "end_us",
        ] {
            if !wgpu && matches!(key, "encoded_us" | "submit_us") {
                continue;
            }
            let t = number(row, key)?;
            ensure!(t >= self.end, "out of order {key}");
            self.end = t;
        }
        if wgpu {
            let done = number(row, "gpu_done_us")?;
            ensure!(
                done >= self.done
                    && done >= number(row, "post_draw_us")?
                    && (!readback || done <= self.end),
                "invalid GPU completion"
            );
            self.done = done;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b4_requires_matching_launch_and_completion() {
        let graphics = json!({"adapter":"Example","pci":"","driver":"gpu","driver_info":"1.0"});
        let log = concat!(
            r#"AdapterInfo { name: "Example", vendor: 1, device: 2, device_type: DiscreteGpu, device_pci_bus_id: "", driver: "gpu", driver_info: "1.0", backend: Vulkan, subgroup_min_size: 32 }"#,
            "\ncompleted 7 batches, 7 GPU callbacks\n"
        );
        legacy_adapter(&graphics, log, 7).unwrap();
        assert!(legacy_adapter(&graphics, log, 8).is_err());
        assert!(legacy_adapter(&graphics, &log.replace("Example", "Example 2"), 7).is_err());
        assert!(legacy_adapter(&graphics, &log.replace("DiscreteGpu", "Cpu"), 7).is_err());
    }

    #[test]
    fn frame_order_and_callback_boundaries() {
        let row = json!({"draw_frame":1,"start_us":1,"ready_us":2,"published_us":3,
            "checked_us":4,"pre_draw_us":5,"encoded_us":6,"submit_us":7,
            "post_draw_us":8,"end_us":9,"gpu_done_us":10});
        let mut t = Timeline::default();
        t.check(&row, true, false).unwrap();
        assert!(t.check(&row, true, false).is_err());
        assert!(Timeline::default().check(&row, true, true).is_err());
        for (k, v) in [("gpu_done_us", 7), ("encoded_us", 8), ("draw_frame", 2)] {
            let mut bad = row.clone();
            bad[k] = json!(v);
            assert!(Timeline::default().check(&bad, true, false).is_err());
        }
    }
    #[test]
    fn exact_ids_null_and_unique_fields() {
        let expected = json!({"tick":1,"visible":[1,2],"edit":null});
        let ok = parse(r#"{"tick":1.0,"visible":[1.0,2],"edit":null}"#).unwrap();
        fields(&ok, &expected).unwrap();
        for bad in [
            json!({"tick":2,"visible":[1,2],"edit":null}),
            json!({"tick":1,"visible":[2,1],"edit":null}),
            json!({"tick":1,"visible":[1,1],"edit":null}),
            json!({"tick":1,"visible":[1,2]}),
            json!({"tick":1,"visible":[1,2.01],"edit":null}),
        ] {
            assert!(fields(&bad, &expected).is_err());
        }
        assert!(parse(r#"{"plan":{"level":null,"level":null}}"#).is_err());
        assert!(parse(r#"{"plan":"#).is_err());
        assert!(fields(&json!({}), &json!({"close":[]})).is_err());
    }
}
