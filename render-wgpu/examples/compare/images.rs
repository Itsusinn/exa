use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::Cursor,
    path::Path,
};

const SKY: [u8; 3] = [151, 185, 208];
const DELTA: u8 = 2;
const MAX_RATIO: f64 = 0.001;
const MAX_MAE: f64 = 0.5;
const MAX_CLUSTER: usize = 32;
const WINDOW: usize = 16;

pub fn thresholds() -> Value {
    json!({"channel":DELTA,"fraction":MAX_RATIO,"mae":MAX_MAE,"component8":MAX_CLUSTER,
        "window_side":WINDOW,"window_count":MAX_CLUSTER,"background":SKY})
}

type Pixel = [u8; 3];

pub fn decode(bytes: &[u8], size: [u32; 2], wgpu: bool) -> Result<Vec<Pixel>> {
    let mut input = Cursor::new(bytes);
    let mut reader = png::Decoder::new(&mut input).read_info()?;
    let info = reader.info();
    ensure!(
        [info.width, info.height] == size
            && info.bit_depth == png::BitDepth::Eight
            && info.color_type
                == if wgpu {
                    png::ColorType::Rgba
                } else {
                    png::ColorType::Rgb
                }
            && info.animation_control.is_none()
            && info.trns.is_none(),
        "expected opaque RGB(A)8 {size:?}"
    );
    ensure!(info.srgb.is_some(), "missing sRGB tag");
    let mut data = vec![0; reader.output_buffer_size().context("PNG size")?];
    let out = reader.next_frame(&mut data)?;
    reader.finish()?;
    drop(reader);
    ensure!(input.position() == bytes.len() as u64, "trailing PNG bytes");
    let mut pixels = Vec::new();
    for p in data[..out.buffer_size()].chunks_exact(out.color_type.samples()) {
        ensure!(p.len() == 3 || p[3] == 255, "transparent capture");
        pixels.push([p[0], p[1], p[2]]);
    }
    ensure!(pixels.iter().any(|p| *p != pixels[0]), "uniform capture");
    Ok(pixels)
}

fn neighbors(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    (y.saturating_sub(1)..=(y + 1).min(h - 1))
        .flat_map(move |r| (x.saturating_sub(1)..=(x + 1).min(w - 1)).map(move |c| r * w + c))
        .filter(move |&k| k != i)
}

// Remove only the four-connected background touching the image boundary.
fn enclosed(p: &[Pixel], w: usize) -> Vec<bool> {
    let n = p.len();
    let mut mask: Vec<_> = p.iter().map(|&v| v == SKY).collect();
    let mut stack: Vec<_> = (0..n)
        .filter(|&i| i < w || i >= n - w || i % w == 0 || i % w == w - 1)
        .collect();
    while let Some(i) = stack.pop() {
        if std::mem::take(&mut mask[i]) {
            if i >= w {
                stack.push(i - w);
            }
            if i + w < n {
                stack.push(i + w);
            }
            if i % w > 0 {
                stack.push(i - 1);
            }
            if i % w < w - 1 {
                stack.push(i + 1);
            }
        }
    }
    mask
}

fn islands(a: &[Pixel], b: &[Pixel], w: usize) -> Value {
    let left = enclosed(a, w);
    let right = enclosed(b, w);
    let mut common = 0;
    let mut examples = Vec::new();
    for i in 0..a.len() {
        if left[i] && right[i] {
            common += 1;
            if examples.len() < 8 {
                let ring = |p: &[Pixel]| {
                    neighbors(i, w, p.len() / w)
                        .map(|j| p[j])
                        .collect::<Vec<_>>()
                };
                examples.push(
                    json!({"xy":[i%w,i/w],"godot_neighbors":ring(a),"wgpu_neighbors":ring(b)}),
                );
            }
        }
    }
    json!({"godot":left.iter().filter(|x|**x).count(),"wgpu":right.iter().filter(|x|**x).count(),
        "common":common,"examples":examples})
}

fn cluster(mut mask: Vec<bool>, w: usize) -> (usize, usize) {
    let h = mask.len() / w;
    let mut peak = (0, 0);
    let mut stack = Vec::new();
    for i in 0..mask.len() {
        if !std::mem::take(&mut mask[i]) {
            continue;
        }
        stack.push(i);
        let mut size = 0;
        while let Some(j) = stack.pop() {
            size += 1;
            for k in neighbors(j, w, h) {
                if std::mem::take(&mut mask[k]) {
                    stack.push(k);
                }
            }
        }
        if size > peak.0 {
            peak = (size, i);
        }
    }
    peak
}

// Sliding box, including anomalies that straddle an aligned tile boundary.
fn local_peak(mask: &[bool], w: usize) -> (usize, usize) {
    let mut columns = vec![0usize; w];
    let mut peak = (0, 0);
    for y in 0..mask.len() / w {
        let mut count = 0;
        for x in 0..w {
            let i = y * w + x;
            columns[x] += usize::from(mask[i]);
            if y >= WINDOW {
                columns[x] -= usize::from(mask[i - WINDOW * w]);
            }
            count += columns[x];
            if x >= WINDOW {
                count -= columns[x - WINDOW];
            }
            if count > peak.0 {
                peak = (count, i);
            }
        }
    }
    peak
}

fn measure(a: &[Pixel], b: &[Pixel], w: usize) -> (Value, Vec<u8>) {
    let mut sum = 0u64;
    let mut maximum = (0, 0, 0);
    let mut xor = 0;
    let mut over = 0;
    let mut diff = Vec::with_capacity(a.len() * 3);
    let mut mask = Vec::with_capacity(a.len());
    for (i, (p, q)) in a.iter().zip(b).enumerate() {
        let mut worst = 0;
        for c in 0..3 {
            let d = p[c].abs_diff(q[c]);
            sum += u64::from(d);
            if d > maximum.0 {
                maximum = (d, i, c);
            }
            worst = worst.max(d);
        }
        let change = (*p == SKY) != (*q == SKY);
        xor += usize::from(change);
        let bad = worst > DELTA;
        mask.push(bad);
        over += usize::from(bad);
        diff.extend(if change {
            [0, 255, 255]
        } else if bad {
            [255, worst, 0]
        } else {
            [worst * 24; 3]
        });
    }
    let (peak, corner) = local_peak(&mask, w);
    let (largest, first) = cluster(mask, w);
    let (max, i, channel) = maximum;
    let xy = |k: usize| [k % w, k / w];
    let ratio = over as f64 / a.len() as f64;
    let mae = sum as f64 / (3 * a.len()) as f64;
    let passed =
        ratio <= MAX_RATIO && mae <= MAX_MAE && largest <= MAX_CLUSTER && peak <= MAX_CLUSTER;
    (
        json!({"passed":passed,"mae":mae,"max":max,"xy":xy(i),"channel":channel,
        "godot":a[i],"wgpu":b[i],"over":over,"ratio":ratio,"background_xor":xor,
        "component8":largest,"component_first":xy(first),"window_count":peak,"window_bottom_right":xy(corner)}),
        diff,
    )
}

pub fn compare(
    godot: &Path,
    wgpu: &Path,
    out: &Path,
    name: &str,
    size: [u32; 2],
    full: bool,
    probe: bool,
) -> Result<Value> {
    let a = decode(&fs::read(godot.join(name))?, size, false).context("Godot PNG")?;
    let b = decode(&fs::read(wgpu.join(name))?, size, true).context("wgpu PNG")?;
    if probe {
        let raw = fs::read(wgpu.join(name.replace(".png", ".bin")))?;
        ensure!(
            raw.len() == b.len() * 12
                && raw
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .take(b.len())
                    .zip(&b)
                    .all(|(q, p)| q[..3] == *p && q[3] == 255),
            "probe RGBA disagrees with PNG"
        );
    }
    let [width, height] = size;
    let (mut report, diff) = measure(&a, &b, width as usize);
    if full {
        report["enclosed_background"] = islands(&a, &b, width as usize);
    }
    let file = format!("diff-{name}");
    let mut encoder = png::Encoder::new(File::create_new(out.join(&file))?, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&diff)?;
    writer.finish()?;
    report["diff"] = json!(file);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_format_dimensions_and_truncation() {
        let encode = |pixels: &[u8]| {
            let mut bytes = Vec::new();
            let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(pixels).unwrap();
            writer.finish().unwrap();
            bytes
        };
        let ok = encode(&[0, 1, 2, 255, 3, 4, 5, 255]);
        assert_eq!(decode(&ok, [2, 1], true).unwrap(), [[0, 1, 2], [3, 4, 5]]);
        assert!(decode(&ok, [1, 2], true).is_err());
        assert!(decode(&ok, [2, 1], false).is_err());
        assert!(decode(&ok[..ok.len() - 4], [2, 1], true).is_err());
        for bad in [[0, 1, 2, 255, 0, 1, 2, 255], [0, 1, 2, 255, 3, 4, 5, 0]] {
            assert!(decode(&encode(&bad), [2, 1], true).is_err());
        }
    }

    #[test]
    fn shared_forest_clear_is_not_color_error() {
        let w = 200;
        let mut a = vec![[64, 101, 52]; w * 230];
        a[221 * w + 159] = SKY;
        a[0] = SKY;
        let r = islands(&a, &a, w);
        assert_eq!(r["common"], 1);
        assert_eq!(r["examples"][0]["xy"], json!([159, 221]));
        assert_eq!(measure(&a, &a, w).0["over"], 0);
    }

    #[test]
    fn thresholds_and_local_structure() {
        let a = vec![[0; 3]; 100_000];
        let mut b = a.clone();
        b[0] = [2; 3];
        b[1] = [3, 0, 0];
        let r = measure(&a, &b, 400).0;
        assert_eq!(r["over"], 1);
        assert_eq!(r["passed"], true);
        b[2..34].fill([3, 0, 0]);
        assert_eq!(measure(&a, &b, 400).0["passed"], false);
        b.fill([0; 3]);
        for y in 0..6 {
            for x in 0..6 {
                b[(10 + y * 2) * 400 + 10 + x * 2] = [4, 0, 0];
            }
        }
        let r = measure(&a, &b, 400).0;
        assert_eq!(r["component8"], 1);
        assert_eq!(r["passed"], false);
        b.fill([1; 3]);
        assert_eq!(measure(&a, &b, 400).0["passed"], false);
        b.fill([0; 3]);
        for i in (0..a.len()).step_by(400 * 2 + 12) {
            b[i] = [3; 3];
        }
        assert_eq!(measure(&a, &b, 400).0["passed"], false);
    }
}
