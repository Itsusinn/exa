//! Fail closed on retries, fallback vsync, or skipped work in a paired comparison.
use super::{
    images,
    records::{fields, number, pose},
};
use anyhow::{ensure, Context, Result};
use exa_render_scene::Package;
use exa_render_wgpu::reference::View;
use serde_json::{json, Value};
use std::{fs, path::Path};

type Size = [u32; 2];
const SMALL: Size = [960, 640];

fn ordered(times: &[u64]) -> Result<()> {
    ensure!(times.is_sorted(), "out of order timestamps {times:?}");
    Ok(())
}

pub fn no_readback(row: &Value) -> Result<()> {
    for key in [
        "png",
        "readback",
        "mapped",
        "map_us",
        "mapped_us",
        "write_us",
        "raw",
        "copy_us",
        "capture",
        "probe",
    ] {
        ensure!(row.get(key).is_none(), "unexpected {key} in original batch");
    }
    Ok(())
}

fn config(c: &Value, size: Size, reason: &str, after: u64) -> Result<u64> {
    fields(c, &json!({"size":size,"reason":reason}))?;
    let end = number(c, "end_us")?;
    ordered(&[after, number(c, "start_us")?, end])?;
    Ok(end)
}

fn present(
    row: &Value,
    size: Size,
    generation: usize,
    ordinal: usize,
    after: u64,
    diagnostic: bool,
) -> Result<u64> {
    let e = &row["presentation"];
    fields(
        e,
        &json!({"generation":generation,"ordinal":ordinal,"size":size,"suboptimal":false,"retries":[]}),
    )?;
    let submit = number(row, "submit_us")?;
    let post = number(row, "post_draw_us")?;
    let returned = number(e, "returned_us")?;
    let end = number(row, "end_us")?;
    ordered(&[
        after,
        number(e, "begin_us")?,
        number(e, "acquire_us")?,
        number(e, "acquired_us")?,
        if diagnostic {
            submit
        } else {
            number(row, "start_us")?
        },
        submit,
        post,
        number(e, "present_us")?,
        returned,
        end,
    ])?;
    if diagnostic {
        let mapped = number(row, "mapped_us")?;
        ordered(&[
            returned,
            number(row, "map_us")?,
            mapped,
            number(row, "write_us")?,
            end,
        ])?;
        ordered(&[post, number(row, "gpu_done_us")?, mapped])?;
    }
    Ok(end)
}

fn capabilities(g: &Value, check: bool) -> Result<()> {
    let s = &g["surface"];
    let usage = if check {
        "TextureUsages(COPY_SRC | RENDER_ATTACHMENT)"
    } else {
        "TextureUsages(RENDER_ATTACHMENT)"
    };
    fields(
        s,
        &json!({"usage":usage,"color_space":"Auto","alpha":"Opaque","present_mode":"Immediate",
        "desired_maximum_frame_latency":2,"queue_count":1,"immediate_supported":true}),
    )?;
    let caps = s["capabilities"].as_str().context("missing capabilities")?;
    let list = |k: &str| -> Result<Vec<&str>> {
        let (_, rest) = caps
            .split_once(&format!("{k}: ["))
            .context("capability list")?;
        Ok(rest
            .split_once(']')
            .context("incomplete list")?
            .0
            .split(", ")
            .collect())
    };
    let color = list("formats")?
        .into_iter()
        .find(|f| matches!(*f, "Rgba8UnormSrgb" | "Bgra8UnormSrgb"))
        .context("surface format")?;
    let usages = caps
        .split_once("usages: TextureUsages(")
        .and_then(|(_, s)| s.strip_suffix(") }"))
        .context("surface usage")?
        .split(" | ")
        .collect::<Vec<_>>();
    ensure!(
        g["color"] == color
            && caps.contains(&format!(
                "format: {color}, color_spaces: SurfaceColorSpaces(SRGB)"
            ))
            && list("present_modes")?.contains(&"Immediate")
            && list("alpha_modes")?.first() == Some(&"Opaque")
            && usages.contains(&"RENDER_ATTACHMENT")
            && (!check || usages.contains(&"COPY_SRC")),
        "inconsistent capabilities"
    );
    Ok(())
}

fn close(exit: &Value, drained: u64) -> Result<()> {
    fields(
        exit,
        &json!({"wm_close":true,"wm_destroy":true,"wm_quit":true,"is_window":false}),
    )?;
    ordered(&[
        drained,
        number(exit, "close_us")?,
        number(exit, "destroyed_us")?,
    ])
}

fn totals(win: &Value, batches: usize, diagnostics: usize) -> Result<()> {
    let count = batches + diagnostics;
    fields(
        win,
        &json!({"activated":false,"size_events":diagnostics.max(1),"retries":0,"skipped_batches":0,
        "presented":count,"submitted":count,"acquired":count,"scanout":null,"display_drops":null,"diagnostic_frames":diagnostics}),
    )
}

pub struct Surface<'a> {
    result: &'a Value,
    sizes: Vec<Size>,
    viewport: Size,
    batches: usize,
    end: u64,
    done: u64,
    selection: Value,
}

impl<'a> Surface<'a> {
    pub fn new(result: &'a Value, viewport: Size, check: bool) -> Result<Self> {
        capabilities(&result["graphics"], check)?;
        let win = &result["window"];
        let desktop = win["desktop"].as_str().context("desktop")?;
        ensure!(
            desktop.starts_with("exa-r10-")
                && desktop.len() > 8
                && desktop
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-'),
            "unexpected desktop"
        );
        let sizes = if check {
            vec![viewport, SMALL, viewport]
        } else {
            vec![]
        };
        ensure!(
            result.get("diagnostics").is_some() == check,
            "unexpected or missing diagnostics"
        );
        let configs = win["configurations"].as_array().context("configurations")?;
        ensure!(
            configs.len() == sizes.len().max(1),
            "missing or extra reconfiguration"
        );
        let end = config(&configs[0], viewport, "initial", number(result, "load_us")?)?;
        Ok(Self {
            result,
            sizes,
            viewport,
            batches: 0,
            end,
            done: 0,
            selection: Value::Null,
        })
    }
    pub fn batch(&mut self, row: &Value) -> Result<()> {
        self.batches += 1;
        self.end = present(row, self.viewport, 1, self.batches, self.end, false)?;
        self.done = number(row, "gpu_done_us")?;
        self.selection = json!({"submitted":row["submitted"],"draw_calls":row["draw_calls"],"primitives":row["primitives"]});
        Ok(())
    }
    pub fn images(&self) -> Vec<String> {
        self.sizes
            .iter()
            .enumerate()
            .map(|(i, [w, h])| format!("window-{i}-{w}x{h}.png"))
            .collect()
    }
    pub fn finish(mut self, p: &Package, dir: &Path) -> Result<Value> {
        let win = &self.result["window"];
        let count = self.batches + self.sizes.len();
        totals(win, self.batches, self.sizes.len())?;
        let mut verified = vec![];
        if !self.sizes.is_empty() {
            let m = p.manifest();
            let f = m.frames.last().context("last camera")?;
            let b = f.batches.last().context("last selection")?;
            let d = &self.result["diagnostics"];
            fields(
                d,
                &json!({"tick":f.tick,"batch":f.batches.len()-1,"name":f.name,"session":f.session,"restored_equal":true}),
            )?;
            pose(d, f)?;
            let drained = number(d, "drained_us")?;
            ordered(&[self.end, number(d, "wait_us")?, drained])?;
            ensure!(self.done <= drained, "unfinished original submission");
            self.end = drained;
            let frames = d["frames"].as_array().context("diagnostic frames")?;
            ensure!(frames.len() == self.sizes.len(), "diagnostic count");
            let mut first = None;
            for (i, (&size, name)) in self.sizes.iter().zip(self.images()).enumerate() {
                let row = &frames[i];
                fields(row, &self.selection)?;
                fields(row, &json!({"size":size,"png":name,"size_events":i+1}))?;
                let begin = number(row, "begin_us")?;
                ensure!(begin >= self.end, "stale diagnostic");
                let ready = if i == 0 {
                    begin
                } else {
                    config(&win["configurations"][i], size, "WM_SIZE", begin)?
                };
                self.end = present(row, size, i + 1, self.batches + i + 1, ready, true)?;
                let pixels = images::decode(&fs::read(dir.join(&name))?, size, true)?;
                if i == 2 {
                    ensure!(first.as_ref() == Some(&pixels), "restored image differs");
                }
                let reference = View::at_size(m, f, size).raster(
                    p,
                    b,
                    &mut vec![0; m.resources.len() * 4 + 1],
                )?;
                let mut hits = [0usize; 2];
                for (rgb, cpu) in pixels.iter().zip(reference) {
                    if cpu.interior() {
                        let clear = cpu.front.tag == 0;
                        ensure!(
                            clear == (*rgb == [151, 185, 208]),
                            "{name} CPU silhouette mismatch"
                        );
                        hits[usize::from(clear)] += 1;
                    }
                }
                ensure!(!hits.contains(&0), "missing foreground/background");
                let counts = json!({"interior_foreground":hits[0],"interior_background":hits[1],"uncertain":pixels.len()-hits[0]-hits[1]});
                ensure!(row["counts"] == counts, "CPU reference counts");
                verified.push(json!({"png":name,"size":size,"counts":counts,"generation":i+1}));
                if i == 0 {
                    first = Some(pixels);
                }
            }
        }
        ensure!(
            self.end <= number(self.result, "drain_start_us")?,
            "drain before last frame"
        );
        close(&win["exit"], number(self.result, "drained_us")?)?;
        Ok(
            json!({"desktop":win["desktop"],"surface":self.result["graphics"]["surface"],"normal_present_returns":count,
            "original_batches":self.batches,"diagnostics":verified,"scanout":null,"display_drops":null,"exit":win["exit"]}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_miscounted_diagnostic_or_active_window() {
        let win = json!({"activated":false,"size_events":3,"retries":0,"skipped_batches":0,
            "presented":5,"submitted":5,"acquired":5,"scanout":null,"display_drops":null,"diagnostic_frames":3});
        totals(&win, 2, 3).unwrap();
        for (k, v) in [
            ("presented", json!(4)),
            ("activated", json!(true)),
            ("size_events", json!(2)),
            ("retries", json!(1)),
            ("scanout", json!(true)),
            ("skipped_batches", json!(1)),
        ] {
            let mut bad = win.clone();
            bad[k] = v;
            assert!(totals(&bad, 2, 3).is_err());
        }
    }
    #[test]
    fn stale_reordered_missing_or_retried_present() {
        let row = json!({"presentation":{"generation":1,"ordinal":2,"size":[4,3],"suboptimal":false,"retries":[],
            "begin_us":2,"acquire_us":3,"acquired_us":4,"present_us":8,"returned_us":9},
            "start_us":5,"submit_us":6,"post_draw_us":7,"end_us":10});
        let verify = |r: &Value| present(r, [4, 3], 1, 2, 2, false);
        verify(&row).unwrap();
        for (k, v) in [
            ("begin_us", json!(1)),
            ("acquired_us", json!(6)),
            ("ordinal", json!(1)),
            ("generation", json!(2)),
            ("returned_us", json!(7)),
            ("retries", json!(["Lost"])),
        ] {
            let mut bad = row.clone();
            bad["presentation"][k] = v;
            assert!(verify(&bad).is_err());
        }
        assert!(verify(&json!({})).is_err());
        assert!(no_readback(&json!({"mapped":true})).is_err());
    }
    #[test]
    fn resized_before_frame_and_destroyed_after_drain() {
        let c = json!({"reason":"WM_SIZE","size":[960,640],"start_us":10,"end_us":11});
        config(&c, SMALL, "WM_SIZE", 10).unwrap();
        assert!(config(&c, SMALL, "WM_SIZE", 11).is_err());
        assert!(config(&c, [1280, 800], "WM_SIZE", 10).is_err());
        let mut e = json!({"wm_close":true,"wm_destroy":true,"wm_quit":true,"is_window":false,"close_us":4,"destroyed_us":5});
        close(&e, 4).unwrap();
        assert!(close(&e, 5).is_err());
        e["is_window"] = json!(true);
        assert!(close(&e, 4).is_err());
    }
}
