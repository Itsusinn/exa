//! Shared D1b checks. C coverage audits and resource alignment are separate.
use crate::comparison::{
    inventory,
    records::{self, fields, number, Log, Timeline},
    window::{no_readback, Surface},
};
use anyhow::{ensure, Context, Result};
use exa_render_scene::{Frame, Key, Manifest, Package};
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path};

pub use records::BENCH_VERSION as VERSION;
const PASSES: usize = 4;

fn anchor(t: &mut Timeline, r: &Value, key: &str) -> Result<()> {
    let a = &r[key];
    let before = number(a, "before_us")?;
    let after = number(a, "after_us")?;
    let unix = number(a, "unix_us")?;
    // UTC jumps must stay visible for the separate alignment step.
    ensure!(
        t.end <= before && before <= after && (1..1 << 53).contains(&unix),
        "invalid {key} anchor"
    );
    t.end = after;
    Ok(())
}

fn header(r: &Value, launch: &Value, godot: bool, batches: usize, quality: bool) -> Result<()> {
    ensure!(!quality || godot);
    records::profile(r, quality)?;
    records::profile(launch, quality)?;
    let version = if quality {
        records::version(true)
    } else {
        VERSION
    };
    let mode = if godot { "no-readback" } else { "window" };
    let pid = number(launch, "window_pid")?;
    let wrapper = number(launch, "pid")?;
    ensure!(
        pid > 0 && wrapper > 0 && (pid != wrapper) == godot,
        "unexpected PID"
    );
    fields(
        launch,
        &json!({"benchmark":version,"mode":mode,"exit":0,"window_exit":0,"timeout":false}),
    )?;
    fields(
        r,
        &json!({"benchmark":version,"mode":mode,"batches":batches,"pid":pid,"captures":0,"passed":true}),
    )?;
    ensure!(r.get("probes").is_none() && r.get("diagnostics").is_none());
    no_readback(r)
}

fn upload_api(row: &Value, calls: usize) -> Result<()> {
    let us = number(row, "upload_api_us")?;
    let ready = number(row, "ready_us")?;
    ensure!(
        number(row, "upload_api_calls")? == calls as u64
            && (calls > 0 || us == 0)
            && number(row, "start_us")?
                .checked_add(us)
                .is_some_and(|end| end <= ready),
        "upload API count or duration"
    );
    Ok(())
}

fn work(
    m: &Manifest,
    f: &Frame,
    i: usize,
    pass: usize,
    row: &Value,
    godot: bool,
    quality: bool,
) -> Result<()> {
    let b = &f.batches[i];
    let calls = if godot {
        b.upload
            .iter()
            .map(|&id| m.resources[id].surfaces.len())
            .sum()
    } else {
        records::upload(m, &b.upload, row)?
    };
    upload_api(row, calls)?;
    let mut objects = 0;
    let mut gallery = 0;
    for &id in &b.visible {
        let r = &m.resources[id];
        if let Key::Gallery { translations, .. } = &r.key {
            objects += translations.len();
            gallery += translations.len();
        } else {
            objects += usize::from(!r.surfaces.is_empty());
        }
    }
    let empty = b
        .upload
        .iter()
        .filter(|&&id| m.resources[id].surfaces.is_empty())
        .count();
    fields(
        row,
        &json!({"pass":pass,"session":f.session,"tick":f.tick,"batch":i,
        "upload":b.upload,"empty":empty,"release":b.release,"visible":b.visible,
        "upload_triangles":b.upload_triangles,"visible_triangles":b.visible_triangles,
        "visible_objects":objects,"gallery_instances":gallery}),
    )?;
    if quality {
        fields(
            row,
            &json!({"last":i+1==f.batches.len(),"name":f.name,"cut":f.cut,
            "center":f.center,"epoch":f.replay_epoch,"network_epoch":f.network_epoch,
            "sim_tick":f.sim_tick,"logical_ms":f.logical_ms,"gate":f.gate,"edit":f.edit}),
        )?;
    }
    records::pose(row, f)?;
    no_readback(row)?;
    ensure!(row.get("presentation").is_none() == godot);
    ensure!(
        (number(row, "ready_us")?..=number(row, "published_us")?)
            .contains(&number(row, "switched_us")?),
        "switch order"
    );
    if godot {
        records::viewport(
            row,
            b.visible_triangles as u64,
            i + 1 == f.batches.len() && f.gate.is_some(),
            quality,
        )?;
        ensure!(row.get("gpu_done_us").is_none() && row.get("submitted").is_none());
    } else {
        records::profile(row, false)?;
        let ids = b
            .visible
            .iter()
            .copied()
            .filter(|&id| !m.resources[id].surfaces.is_empty())
            .collect::<Vec<_>>();
        let calls: usize = ids.iter().map(|&id| m.resources[id].surfaces.len()).sum();
        fields(
            row,
            &json!({"submitted":ids,"draw_calls":calls,"primitives":b.visible_triangles}),
        )?;
    }
    Ok(())
}

pub fn verify(
    p: &Package,
    out: &Path,
    r: &Value,
    launch: &Value,
    godot: bool,
    quality: bool,
) -> Result<()> {
    verify_with(p, out, r, launch, godot, quality, |_, _, _| Ok(()))
}

pub fn verify_with(
    p: &Package,
    out: &Path,
    r: &Value,
    launch: &Value,
    godot: bool,
    quality: bool,
    mut observe: impl FnMut(&Frame, usize, &Value) -> Result<()>,
) -> Result<()> {
    let m = p.manifest();
    let batches: usize = m.frames.iter().map(|f| f.batches.len()).sum();
    header(r, launch, godot, PASSES * batches, quality)?;
    let layout = records::layout(r)?;
    ensure!(!godot || layout.is_none(), "unexpected Godot layout");
    records::check_layout(launch, layout)?;
    fields(
        r,
        &json!({"fingerprint":p.fingerprint(),"geometry_sha256":m.geometry_sha256}),
    )?;
    inventory(
        out,
        &BTreeSet::from(["result.json".into(), "batches.jsonl".into()]),
    )?;
    records::process(out, r, godot)?;
    let mut surface = if godot {
        records::godot(r, m, quality)?;
        ensure!(r["error"] == "" && r.get("window").is_none());
        None
    } else {
        records::graphics(&r["graphics"], m, None, true)?;
        fields(r, &json!({"gpu_completed":PASSES*batches}))?;
        Some(Surface::new(r, m.viewport, false)?)
    };
    let mut t = Timeline::default();
    for key in ["startup", "load_begin", "load_end", "initialized"] {
        anchor(&mut t, r, key)?;
    }
    ensure!(
        (1..=number(&r["load_end"], "before_us")? - number(&r["load_begin"], "after_us")?)
            .contains(&number(r, "load_us")?),
        "load duration"
    );
    let mut log = Log::open(out, "batches.jsonl")?;
    let passes = r["passes"].as_array().context("passes")?;
    ensure!(passes.len() == PASSES, "need four passes");
    for (n, record) in passes.iter().enumerate() {
        let pass = n + 1;
        anchor(&mut t, record, "begin")?;
        let (mut empty, mut gallery, mut triangles, mut released) = (0, 0, 0, 0);
        let mut shadows = false;
        for f in &m.frames {
            for i in 0..f.batches.len() {
                let row = log.next()?;
                records::check_layout(&row, layout)?;
                work(m, f, i, pass, &row, godot, quality)
                    .with_context(|| format!("pass {pass} {}.{i}", f.tick))?;
                shadows |= quality && number(&row, "shadow_calls")? > 0;
                if let Some(s) = &mut surface {
                    ensure!(number(&row["presentation"], "begin_us")? >= t.end);
                    s.batch(&row)?;
                }
                t.check(&row, !godot, false)?;
                observe(f, i, &row).with_context(|| format!("pass {pass} {}.{i}", f.tick))?;
                empty += number(&row, "empty")?;
                gallery += number(&row, "gallery_instances")?;
                triangles += number(&row, "upload_triangles")?;
                released += f.batches[i].release.len();
            }
        }
        fields(
            record,
            &json!({"pass":pass,"steps":m.frames.len(),"batches":batches,"close":m.close,
            "remaining_ids":0,"remaining_objects":0,"uploads":m.resources.len(),"released":released,
            "gallery_instances":gallery,"empty":empty,"upload_triangles":triangles}),
        )?;
        for key in ["end", "closed", "reset"] {
            anchor(&mut t, record, key)?;
        }
        if godot {
            if quality {
                ensure!(
                    shadows && record["blank_sdfgi"] == false,
                    "missing shadow draws or GI reset"
                );
            }
            let blank = number(record, "blank_draw_frame")?;
            ensure!(
                t.frame.checked_add(1) == Some(blank),
                "missing empty redraw"
            );
            t.frame = blank;
        }
    }
    log.finish()?;
    if let Some(s) = surface {
        anchor(&mut t, r, "drain_begin")?;
        let drain = number(r, "drain_start_us")?;
        let drained = number(r, "drained_us")?;
        ensure!(
            t.end <= drain && drain <= drained && t.done <= drained,
            "drain order"
        );
        t.end = drained;
        s.finish(p, out)?;
    }
    anchor(&mut t, r, "finished")?;
    if !godot {
        anchor(&mut t, r, "write_begin")?;
        anchor(&mut t, r, "write_end")?;
        let exit = &r["window"]["exit"];
        ensure!(t.end <= number(exit, "close_us")?);
        t.end = number(exit, "destroyed_us")?;
    }
    anchor(&mut t, r, "cleaned")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_and_nonempty_upload_intervals() {
        let mut r = json!({"start_us":2,"ready_us":5,"upload_api_us":3,"upload_api_calls":2});
        upload_api(&r, 2).unwrap();
        assert!(upload_api(&r, 1).is_err());
        r["ready_us"] = json!(4);
        assert!(upload_api(&r, 2).is_err());
        r["upload_api_calls"] = json!(0);
        assert!(upload_api(&r, 0).is_err());
        r["upload_api_us"] = json!(0);
        upload_api(&r, 0).unwrap();
    }

    #[test]
    fn reject_legacy_wrong_pid_captures_and_short_run() {
        let launch = json!({"benchmark":VERSION,"mode":"window","pid":7,"window_pid":7,"exit":0,"window_exit":0,"timeout":false});
        let r = json!({"benchmark":VERSION,"mode":"window","pid":7,"batches":12,"captures":0,"passed":true});
        header(&r, &launch, false, 12, false).unwrap();
        for (k, v) in [
            ("benchmark", Value::Null),
            ("pid", json!(6)),
            ("captures", json!(1)),
            ("batches", json!(11)),
            ("passed", json!(false)),
            ("png", json!("file")),
        ] {
            let mut bad = r.clone();
            bad[k] = v;
            assert!(header(&bad, &launch, false, 12, false).is_err());
        }
        assert!(header(&r, &launch, true, 12, false).is_err());
    }
    #[test]
    fn benchmark_profiles_are_not_interchangeable() {
        let launch = json!({"profile":records::PROFILE,"benchmark":records::version(true),
            "mode":"no-readback","pid":7,"window_pid":8,"exit":0,"window_exit":0,"timeout":false});
        let mut r = json!({"profile":records::PROFILE,"benchmark":records::version(true),
            "mode":"no-readback","pid":8,"batches":12,"captures":0,"passed":true});
        header(&r, &launch, true, 12, true).unwrap();
        assert!(header(&r, &launch, true, 12, false).is_err());
        assert!(header(&r, &launch, false, 12, true).is_err());
        r["benchmark"] = json!(VERSION);
        assert!(header(&r, &launch, true, 12, true).is_err());
    }
    #[test]
    fn bracket_must_follow_previous_stage_and_fit_json() {
        let r = json!({"stage":{"before_us":11,"after_us":12,"unix_us":1800000000000123u64}});
        let mut t = Timeline::default();
        anchor(&mut t, &r, "stage").unwrap();
        assert!(anchor(&mut t, &r, "stage").is_err());
        for (k, v) in [("before_us", 13), ("unix_us", 1u64 << 53)] {
            let mut bad = r.clone();
            bad["stage"][k] = json!(v);
            assert!(anchor(&mut Timeline::default(), &bad, "stage").is_err());
        }
    }
}
