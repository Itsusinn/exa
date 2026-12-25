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

use exa_render_wgpu::TerrainLayout;

// Historical wgpu evidence always used separate buffers. Preserve the distinction
// between missing and explicit split markers when joining files in one run.
pub fn layout(record: &Value) -> Result<Option<TerrainLayout>> {
    record
        .get("terrain_layout")
        .map(|v| match v.as_str() {
            Some("split") => Ok(TerrainLayout::Split),
            Some("packed") => Ok(TerrainLayout::Packed),
            _ => anyhow::bail!("unknown terrain layout"),
        })
        .transpose()
}

pub fn check_layout(record: &Value, expected: Option<TerrainLayout>) -> Result<()> {
    ensure!(layout(record)? == expected, "terrain layout mismatch");
    Ok(())
}

pub fn geometry(
    m: &exa_render_scene::Manifest,
    id: usize,
    layout: TerrainLayout,
) -> Result<(usize, usize)> {
    let resource = &m.resources[id];
    let (buffers, instance_bytes) = match &resource.key {
        exa_render_scene::Key::Gallery { translations, .. } => (5, translations.len() * 28),
        _ if layout == TerrainLayout::Packed => (1, 0),
        _ => (6, 0),
    };
    let mut bytes = 0;
    for &sid in &resource.surfaces {
        bytes += m.surfaces[sid].byte_len().context("surface length")? + instance_bytes;
    }
    Ok((resource.surfaces.len() * buffers, bytes))
}

pub fn upload(m: &exa_render_scene::Manifest, ids: &[usize], row: &Value) -> Result<usize> {
    let layout = layout(row)?;
    let (mut calls, mut bytes) = (0, 0);
    for &id in ids {
        let (n, b) = geometry(m, id, layout.unwrap_or_default())?;
        calls += n;
        bytes += b;
    }
    if layout.is_some() {
        fields(row, &json!({"upload_api_calls":calls,"upload_bytes":bytes}))?;
    } else {
        ensure!(
            row.get("upload_bytes").is_none()
                && (row.get("pass").is_some() || row.get("upload_api_calls").is_none()),
            "unexpected legacy upload fields"
        );
    }
    Ok(calls)
}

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
fn adapter_log(w: &Value, log: &str, batches: usize, kind: &str) -> Result<()> {
    let mut lines = log.lines();
    let adapter = lines.next().context("missing AdapterInfo")?;
    let prefix = format!("AdapterInfo {{ name: {}, vendor: ", w["adapter"]);
    let rest = adapter.strip_prefix(&prefix).context("wgpu adapter name")?;
    let (vendor, rest) = rest.split_once(", device: ").context("wgpu vendor")?;
    let (device, rest) = rest.split_once(", device_type: ").context("wgpu device")?;
    vendor.parse::<u32>()?;
    device.parse::<u32>()?;
    let details = format!(
        "{kind}, device_pci_bus_id: {}, driver: {}, driver_info: {}, backend: Vulkan, ",
        w["pci"], w["driver"], w["driver_info"]
    );
    ensure!(
        rest.starts_with(&details) && rest.ends_with(" }"),
        "wgpu hardware or driver mismatch"
    );
    ensure!(
        lines.next()
            == Some(format!("completed {batches} batches, {batches} GPU callbacks").as_str())
            && lines.next().is_none(),
        "wgpu completion log"
    );
    Ok(())
}

fn legacy_adapter(w: &Value, log: &str, batches: usize) -> Result<()> {
    ensure!(
        w.get("expected").is_none() && w.get("device_type").is_none(),
        "expected original B4 schema"
    );
    adapter_log(w, log, batches, "DiscreteGpu")
}

pub const BENCH_VERSION: &str = "r10-d1b-v1";

pub const PROFILE: &str = "r6-daylight-v1";

pub fn version(quality: bool) -> &'static str {
    if quality {
        "r10-d2b-v1"
    } else {
        BENCH_VERSION
    }
}

pub fn quality_mode(mode: &str) -> Result<&'static str> {
    match mode {
        "capture" => Ok("quality-capture"),
        "no-readback" => Ok("quality-no-readback"),
        _ => anyhow::bail!("single Godot capture or no-readback required"),
    }
}

pub fn profile(row: &Value, quality: bool) -> Result<()> {
    ensure!(
        if quality {
            row["profile"] == PROFILE
        } else {
            row.get("profile").is_none()
        },
        "wrong replay profile"
    );
    Ok(())
}

pub fn viewport(row: &Value, visible: u64, gate: bool, quality: bool) -> Result<()> {
    profile(row, quality)?;
    let calls = number(row, "draw_calls")?;
    let primitives = number(row, "primitives")?;
    ensure!(
        (calls == 0) == (primitives == 0)
            && calls <= primitives
            && primitives <= visible
            && (!gate || calls > 0),
        "invalid viewport draw"
    );
    if quality {
        fields(row, &json!({"msaa":2,"sdfgi":true}))?;
        let shadows = number(row, "shadow_calls")?;
        let triangles = number(row, "shadow_primitives")?;
        ensure!(
            (shadows == 0) == (triangles == 0)
                && shadows <= triangles
                && triangles <= visible.saturating_mul(4),
            "shadow counters"
        );
    }
    Ok(())
}

fn launch_record(record: &Value, result: &Value, command: &str, godot: bool) -> Result<()> {
    fields(
        record,
        &json!({"exit":0,"window_exit":0,"passed":true,"timeout":false,
        "mode":result["mode"],"adapter":result["graphics"]["adapter"]}),
    )?;
    let desktop = record["desktop"].as_str().context("launch desktop")?;
    ensure!(
        desktop.starts_with("exa-r10-")
            && command.split_whitespace().next() == Some(desktop)
            && (godot || result["window"]["desktop"] == desktop),
        "launch desktop mismatch"
    );
    let pid = number(record, "pid")?;
    let gui = number(record, "window_pid")?;
    ensure!(
        pid > 0 && gui > 0 && (godot || pid == gui),
        "invalid host PID"
    );
    let args = record["command"].as_array().context("launch arguments")?;
    let quality = result.get("profile").is_some();
    profile(record, quality)?;
    let args = if let Some(version) = result.get("benchmark") {
        ensure!(
            version == self::version(quality)
                && record.get("benchmark") == Some(version)
                && args.last().is_some_and(|v| v == "--bench-v1"),
            "missing or incompatible benchmark launch"
        );
        fields(
            record,
            &json!({"host":if godot {"godot"} else {"wgpu"},"window_pid":result["pid"]}),
        )?;
        &args[..args.len() - 1]
    } else {
        ensure!(
            record.get("benchmark").is_none(),
            "unexpected benchmark launch"
        );
        args.as_slice()
    };
    let marker = layout(result)?;
    ensure!(!godot || marker.is_none(), "unexpected Godot layout");
    check_layout(record, marker)?;
    let args = if marker == Some(TerrainLayout::Packed) {
        ensure!(
            args.last().is_some_and(|v| v == TerrainLayout::FLAG),
            "missing packed flag"
        );
        &args[..args.len() - 1]
    } else {
        args
    };
    ensure!(
        !args.iter().any(|v| v == TerrainLayout::FLAG),
        "unexpected packed flag"
    );
    let args = if quality {
        profile(result, true)?;
        let parts = record["command"]
            .as_array()
            .context("command")?
            .iter()
            .map(|v| v.as_str().context("argument"))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            command.trim_end() == format!("{desktop} \"{}\"", parts.join("\" \"")),
            "quality launch log mismatch"
        );
        ensure!(
            godot
                && pid != gui
                && result["pid"] == gui
                && result["desktop"] == desktop
                && record["host"] == "godot"
                && args.last().is_some_and(|v| v == "--godot-quality"),
            "quality launch identity"
        );
        &args[..args.len() - 1]
    } else {
        args
    };
    ensure!(
        !args.iter().any(|v| v == "--godot-quality"),
        "unexpected quality flag"
    );
    ensure!(
        args.len() >= 5
            && args[args.len() - 3] == result["fingerprint"]
            && args.last() == Some(&result["mode"]),
        "unexpected replay command"
    );
    Ok(())
}

pub fn process(dir: &Path, result: &Value, godot: bool) -> Result<()> {
    let parent = dir.parent().context("missing launch directory")?;
    let exit = fs::read_to_string(parent.join("exit.txt"))?;
    ensure!(exit.trim() == "0", "abnormal host exit {exit}");
    let batches = number(result, "batches")? as usize;
    let graphics = &result["graphics"];
    let log = fs::read_to_string(parent.join("stdout.log"))?;
    // Original B3/C2a and the in-flight single-host audit predate launch.json.
    let manifest = parent.join("launch.json");
    if manifest.try_exists()? {
        launch_record(
            &parse(&fs::read_to_string(manifest)?)?,
            result,
            &fs::read_to_string(parent.join("launch.log"))?,
            godot,
        )?;
    }
    if godot {
        let engine = fs::read_to_string(parent.join("engine.log"))?;
        let suffix = if result.get("profile").is_some() {
            format!(" {PROFILE}")
        } else {
            String::new()
        };
        for (s, console) in [(&engine, false), (&log, true)] {
            let lower = s.to_ascii_lowercase();
            ensure!(
                ![
                    "error",
                    "warning",
                    "leak",
                    "crash",
                    "failed",
                    "device lost",
                    "panic",
                    "exception",
                    "unverified"
                ]
                .iter()
                .any(|k| lower.contains(k)),
                "abnormal Godot log"
            );
            let mut lines = s.lines().filter(|l| !l.is_empty());
            if console {
                ensure!(
                    lines
                        .next()
                        .is_some_and(|l| l.starts_with("Initialize godot-rust ")),
                    "missing extension"
                );
            }
            ensure!(
                lines.next().is_some_and(|l| l.starts_with("Godot Engine "))
                    && lines.next().is_some_and(|l| l.starts_with(&format!(
                        "Vulkan {} - Forward+ - Using Device #",
                        graphics["api"].as_str().unwrap_or_default()
                    )) && l.ends_with(&format!(
                        " - {}",
                        graphics["adapter"].as_str().unwrap_or_default()
                    )))
                    && lines.next()
                        == Some(
                            format!("R10_GODOT_REPLAY PASS batches={batches}{suffix}").as_str()
                        )
                    && lines.next().is_none(),
                "Godot launch/adapter/completion log"
            );
        }
    } else {
        adapter_log(
            graphics,
            &log,
            batches,
            graphics["device_type"].as_str().context("device type")?,
        )?;
        let launch = fs::read_to_string(parent.join("launch.log"))?;
        let marker = layout(result)?;
        if marker.is_some() {
            let suffix = if result.get("benchmark").is_some() {
                " \"--bench-v1\""
            } else {
                ""
            };
            let flag = if marker == Some(TerrainLayout::Packed) {
                " \"--packed-terrain\""
            } else {
                ""
            };
            ensure!(
                launch
                    .trim_end()
                    .ends_with(&format!(" {}{flag}{suffix}", result["mode"])),
                "wrong terrain launch flags"
            );
            let run = parent.join("../run.json");
            if run.try_exists()? {
                check_layout(&parse(&fs::read_to_string(run)?)?, marker)?;
            }
        }
        ensure!(
            if result["mode"] == "capture" {
                launch.starts_with("exa-r10-")
            } else {
                launch.split_whitespace().next() == result["window"]["desktop"].as_str()
            },
            "desktop differs from launch"
        );
    }
    Ok(())
}

fn view(settings: &Value, m: &exa_render_scene::Manifest) -> Result<()> {
    fields(settings, &json!({"viewport":m.viewport,"scale":1}))?;
    float(settings, "fov", m.frames[0].fov_y_deg)?;
    float(settings, "near", m.clip[0])?;
    float(settings, "far", m.clip[1])
}

pub fn godot(result: &Value, m: &exa_render_scene::Manifest, quality: bool) -> Result<()> {
    profile(result, quality)?;
    let g = &result["graphics"];
    if quality {
        daylight(&g["daylight"])?;
        let (mut solid, mut water, mut industrial) = (0, 0, 0);
        for sid in m.resources.iter().flat_map(|r| &r.surfaces) {
            use exa_render_scene::Material;
            match m.surfaces[*sid].material {
                Material::Solid => solid += 1,
                Material::Water => water += 1,
                Material::Industrial { .. } => industrial += 1,
            }
        }
        let passes = if result.get("benchmark").is_some() {
            4
        } else {
            1
        };
        ensure!(
            result["material_uploads"]
                == json!(vec![
                    json!({"solid":solid,"water":water,"industrial":industrial});
                    passes
                ]),
            "surface uploads"
        );
    } else {
        ensure!(
            g.get("daylight").is_none() && result.get("material_uploads").is_none(),
            "unexpected quality fields"
        );
    }
    view(g, m)?;
    for key in ["adapter", "version", "api"] {
        ensure!(
            g[key].as_str().is_some_and(|s| !s.trim().is_empty()),
            "missing Godot {key}"
        );
    }
    fields(
        g,
        &json!({"method":"forward_plus","driver":"vulkan","display":"Windows",
        "msaa":if quality {2} else {0},"aa":0,"taa":false,"vsync":0,"max_fps":0}),
    )
}

fn daylight(d: &Value) -> Result<()> {
    fields(
        d,
        &json!({
            "solid":"res://materials/voxel.gdshader","water":"res://materials/water.gdshader",
            "textures":13,"v4":true,"vegetation":true,"sky":"res://src/daylight_sky.gdshader",
            "sky_background":true,"ambient_sky":true,"reflected_sky":true,
            "aces":true,"exposure":1,"white":1,"sun":"fff0da","shadows":true,
            "atlas":4096,"filter":2,"distance":100,"blend":true,"four_splits":true,
            "sdfgi":true,"cascades":4,"occlusion":true,"read_sky":true,"gi_energy":1,
            "ssao":true,"ssr":true,"steps":48,"depth_fog":true,"begin":52,"end":1950,
            "vertical":true,"perspective":true,"debanding":false
        }),
    )?;
    for (k, expected) in [
        ("elevation", -38.),
        ("azimuth", -35.),
        ("energy", 1.02),
        ("angle", 1.35),
        ("split1", 0.1),
        ("split2", 0.25),
        ("split3", 0.5),
        ("bias", 0.03),
        ("normal_bias", 0.5),
        ("cell", 0.35),
        ("bounce", 0.4),
        ("radius", 0.45),
        ("intensity", 0.38),
        ("tolerance", 0.2),
        ("curve", 0.58),
        ("density", 0.68),
        ("aerial", 0.74),
    ] {
        ensure!(
            d[k].as_f64()
                .is_some_and(|v| (v - expected).abs() < 0.00001),
            "daylight {k}: {}",
            d[k]
        );
    }
    Ok(())
}

pub fn graphics(
    w: &Value,
    m: &exa_render_scene::Manifest,
    b4_log: Option<&Path>,
    window: bool,
) -> Result<()> {
    view(w, m)?;
    for (obj, key) in [
        (w, "adapter"),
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
        w,
        &json!({"backend":"Vulkan","depth":"Depth32Float","samples":1,"reverse_z":true,"presentation":window}),
    )?;
    if window {
        fields(
            w,
            &json!({"max_fps":0,"vsync":false,"expected":w["adapter"]}),
        )?;
        ensure!(b4_log.is_none());
    } else {
        fields(
            w,
            &json!({"color":"Rgba8UnormSrgb","max_fps":null,"vsync":null}),
        )?;
        ensure!(w.get("surface").is_none());
    }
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
    pub frame: u64,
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
    fn terrain_identity_and_geometry_must_agree() {
        use TerrainLayout::{Packed, Split};
        let m:exa_render_scene::Manifest=serde_json::from_value(json!({
            "version":1,"capture":"","gallery_sha256":"","viewport":[1,1],"clip":[0,1],"hz":30,
            "front":"cw","geometry_bytes":288,"geometry_sha256":"","frames":[],"close":[],
            "surfaces":[
                {"offset":0,"vertices":3,"indices":3,"material":{"kind":"water"}},
                {"offset":180,"vertices":3,"indices":3,"material":{"kind":"industrial","name":"x","albedo_linear":[1,1,1,1],"metallic":0,"roughness":0}}
            ],
            "resources":[
                {"session":1,"network_epoch":1,"key":{"kind":"near","origin":[0,0,0],"serial":"1"},"surfaces":[0]},
                {"session":1,"network_epoch":1,"key":{"kind":"gallery","device":1,"translations":[[0,0,0],[1,0,0],[2,0,0],[3,0,0]]},"surfaces":[1]},
                {"session":1,"network_epoch":1,"key":{"kind":"near","origin":[1,0,0],"serial":"2"},"surfaces":[]}
            ]
        })).unwrap();
        let ids = [0, 1, 2];
        for (kind, calls) in [(Split, 11), (Packed, 6)] {
            let row = json!({"terrain_layout":kind,"upload_api_calls":calls,"upload_bytes":400});
            check_layout(&row, Some(kind)).unwrap();
            assert_eq!(upload(&m, &ids, &row).unwrap(), calls);
            for (field, value) in [
                ("upload_bytes", json!(399)),
                ("upload_api_calls", json!(7)),
                ("terrain_layout", json!("other")),
                ("terrain_layout", Value::Null),
            ] {
                let mut bad = row.clone();
                bad[field] = value;
                assert!(upload(&m, &ids, &bad).is_err());
            }
        }
        assert!(check_layout(&json!({}), Some(Packed)).is_err());
        assert!(check_layout(&json!({"terrain_layout":"split"}), Some(Packed)).is_err());
        assert_eq!(upload(&m, &ids, &json!({})).unwrap(), 11);
    }

    #[test]
    fn packed_launch_requires_matching_flag_and_marker() {
        let r = json!({"mode":"window","terrain_layout":"packed","fingerprint":"sha","window":{"desktop":"exa-r10-a"},"graphics":{"adapter":"gpu"}});
        let mut a = json!({"pid":2,"window_pid":2,"exit":0,"window_exit":0,"passed":true,"timeout":false,
            "desktop":"exa-r10-a","mode":"window","adapter":"gpu","terrain_layout":"packed",
            "command":["wgpu","pkg","sha","out","window","--packed-terrain"]});
        let verify = |v: &Value| launch_record(v, &r, "exa-r10-a cmd", false);
        verify(&a).unwrap();
        a["terrain_layout"] = json!("split");
        assert!(verify(&a).is_err());
        a["terrain_layout"] = json!("packed");
        a["command"].as_array_mut().unwrap().pop();
        assert!(verify(&a).is_err());
    }

    #[test]
    fn quality_rows_reject_downgrades_and_cross_use() {
        let row = json!({"profile":PROFILE,"draw_calls":1,"primitives":8,"msaa":2,
            "sdfgi":true,"shadow_calls":2,"shadow_primitives":15});
        viewport(&row, 8, true, true).unwrap();
        assert!(viewport(&row, 8, true, false).is_err());
        for (key, value) in [
            ("profile", json!("common")),
            ("msaa", json!(0)),
            ("sdfgi", json!(false)),
            ("shadow_primitives", json!(33)),
            ("shadow_calls", json!(0)),
        ] {
            let mut bad = row.clone();
            bad[key] = value;
            assert!(viewport(&bad, 8, true, true).is_err());
        }
        assert!(quality_mode("window").is_err());
    }

    #[test]
    fn wrapper_and_window_must_both_succeed() {
        let r = json!({"mode":"no-readback","fingerprint":"sha","graphics":{"adapter":"gpu"}});
        let a = json!({"pid":2,"window_pid":3,"exit":0,"window_exit":0,"passed":true,"timeout":false,
            "desktop":"exa-r10-a","mode":"no-readback","adapter":"gpu","command":["godot","pkg","sha","out","no-readback"]});
        let verify = |v: &Value| launch_record(v, &r, "exa-r10-a cmd", true);
        verify(&a).unwrap();
        for (k, v) in [
            ("exit", json!(1)),
            ("window_exit", json!(1)),
            ("timeout", json!(true)),
            ("desktop", json!("Default")),
            ("adapter", json!("other")),
        ] {
            let mut bad = a.clone();
            bad[k] = v;
            assert!(verify(&bad).is_err());
        }
    }

    #[test]
    fn persisted_benchmark_requires_its_own_launch() {
        let r = json!({"benchmark":BENCH_VERSION,"pid":3,"mode":"no-readback","fingerprint":"sha","graphics":{"adapter":"gpu"}});
        let a = json!({"benchmark":BENCH_VERSION,"pid":2,"window_pid":3,"exit":0,"window_exit":0,
            "passed":true,"timeout":false,"host":"godot","desktop":"exa-r10-a","mode":"no-readback",
            "adapter":"gpu","command":["godot","pkg","sha","out","no-readback","--bench-v1"]});
        let verify = |v: &Value| launch_record(v, &r, "exa-r10-a cmd", true);
        verify(&a).unwrap();
        for (k, v) in [
            ("benchmark", json!("old")),
            ("host", json!("wgpu")),
            ("window_pid", json!(4)),
            (
                "command",
                json!(["godot", "pkg", "sha", "out", "no-readback"]),
            ),
            (
                "command",
                json!(["godot", "pkg", "wrong", "out", "no-readback", "--bench-v1"]),
            ),
        ] {
            let mut bad = a.clone();
            bad[k] = v;
            assert!(verify(&bad).is_err());
        }
    }

    #[test]
    fn truncated_and_trailing_batch_logs_fail() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!(
                "bench-log-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("rows"), "{\"batch\":1}\n{\"batch\":0}\n").unwrap();
        let mut log = Log::open(&dir, "rows").unwrap();
        assert!(fields(&log.next().unwrap(), &json!({"batch":0})).is_err());
        assert!(log.finish().is_err());
        let mut log = Log::open(&dir, "rows").unwrap();
        log.next().unwrap();
        log.next().unwrap();
        assert!(log.next().is_err());
    }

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
