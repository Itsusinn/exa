use super::*;
use crate::gpu::Faults;
use std::{env, fs, path::Path, sync::mpsc, time::Duration};

#[test]
fn camera_keeps_tower_clear_of_menu_and_preserves_scale() {
    for size in [[1280, 800], [913, 511], [600, 800]] {
        let still = camera(size, 20., false).unwrap();
        assert_eq!(still, camera(size, 0., true).unwrap());
        let moving = camera(size, 20., true).unwrap();
        assert_eq!(still[..35], moving[..35]);
        assert_eq!(moving[35], 20.);
        let m = Mat4::from_cols_array(&still[..16].try_into().unwrap());
        let project = |p| m.project_point3(p);
        let center = project(vec3(5.5, 6.5, -3.5));
        assert!((0.25..0.55).contains(&center.x));
        for p in [
            vec3(5.5, 11.6, -3.5),
            vec3(1.13, 1.5, -2.),
            vec3(10.37, 6.5, -2.),
        ] {
            let clip = project(p);
            assert!(clip.x.abs() < 1. && clip.y.abs() < 1. && (0.0..1.).contains(&clip.z));
        }
        let aspect = size[0] as f32 / size[1] as f32;
        assert!((m.x_axis.x * aspect - m.row(1).truncate().length()).abs() < 1e-5);
    }
    assert!(camera([0, 1], 0., true).is_err());
    assert!(camera([1, 0], 0., true).is_err());
    assert!(camera([2, 3], f32::NAN, true).is_err());
}

#[test]
fn batches_are_repeatable_with_fixed_roots_and_no_degenerate_faces() {
    let s = scene();
    assert_eq!(s.mesh.0, scene().mesh.0);
    assert!(s.mesh.0.len() < 600_000);
    assert!(s.starts.windows(2).all(|r| r[0] < r[1]));
    let (triangles, tail) = s.mesh.0.as_chunks::<3>();
    assert!(tail.is_empty());
    for tri in triangles {
        let [a, b, c] = [0, 1, 2].map(|i| Vec3::from_slice(&tri[i]));
        assert!((b - a).cross(c - a).length() > 0.);
        for v in tri {
            assert!(v.iter().all(|n| n.is_finite()));
            assert!((Vec3::from_slice(&v[3..]).length() - 1.).abs() < 1e-4);
            assert!(v[10] >= 0. && v[10] < 0.08);
        }
        if tri[2][10] > 0. {
            assert_eq!(tri[0][10], 0.);
            assert_eq!(tri[2][9], 4.);
        }
    }
    assert!(s.mesh.0.iter().any(|v| v[10] > 0.05));
    assert!(s.mesh.0[s.solid as usize..s.sky as usize]
        .iter()
        .all(|v| v[9] == 9.));
    assert!(s.mesh.0[s.sky as usize..]
        .iter()
        .all(|v| v[9] == 8. && v[1] <= 0.));
}

fn capture(
    river: &mut Landscape,
    faults: &Faults,
    [width, height]: [u32; 2],
    seconds: f32,
    motion: bool,
) -> Result<Vec<u8>> {
    let device = river.device.clone();
    let size = w::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&w::TextureDescriptor {
        label: Some("offscreen menu valley validation"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: river.format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    river.encode(
        &mut encoder,
        &target.create_view(&Default::default()),
        [width, height],
        seconds,
        motion,
    )?;
    faults.check()?;
    let stride = (width * 4).next_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&w::BufferDescriptor {
        label: Some("valley readback"),
        size: stride as u64 * height as u64,
        usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        w::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        size,
    );
    let submission = river.queue.submit([encoder.finish()]);
    faults.check()?;
    ensure!(submission.is_some(), "valley submission rejected");
    let (tx, rx) = mpsc::channel();
    buffer.slice(..).map_async(w::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let status = device.poll(w::PollType::Wait {
        submission_index: submission,
        timeout: Some(Duration::from_secs(30)),
    });
    faults.check()?;
    status?;
    rx.try_recv()??;
    let mapped = buffer.slice(..).get_mapped_range()?;
    let mut rgba = Vec::new();
    for row in mapped.chunks_exact(stride as usize) {
        rgba.extend_from_slice(&row[..width as usize * 4]);
    }
    drop(mapped);
    buffer.unmap();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        ensure!(pixel[3] == 255);
        if river.format == w::TextureFormat::Bgra8UnormSrgb {
            pixel.swap(0, 2);
        }
    }
    Ok(rgba)
}

fn save(dir: &Path, name: &str, [width, height]: [u32; 2], rgba: &[u8]) -> Result<()> {
    let file = fs::File::create_new(dir.join(format!("{name}.png")))?;
    let mut png = png::Encoder::new(file, width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = png.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(())
}

const FULL: [u32; 2] = [1280, 800];

fn changed(a: &[u8], b: &[u8], [x, y, right, bottom]: [usize; 4]) -> usize {
    assert_eq!(a.len(), b.len());
    (y..bottom)
        .map(|row| {
            let start = (row * FULL[0] as usize + x) * 4;
            let region = start..start + (right - x) * 4;
            a[region.clone()]
                .as_chunks::<4>()
                .0
                .iter()
                .zip(b[region].as_chunks::<4>().0)
                .filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > 3))
                .count()
        })
        .sum()
}

#[test]
#[ignore = "requires exclusive Vulkan hardware offscreen validation"]
fn daylight() -> Result<()> {
    use std::io::Write;
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()?;
    let root = Path::new(&env::var("EXA_M5D_DIR")?).canonicalize()?;
    ensure!(root.starts_with(&target) && root != target);
    let out = root.join("river");
    fs::create_dir(&out)?;
    let mut stats = fs::File::create_new(out.join("stats.txt"))?;
    let expected = env::var("EXA_R10_ADAPTER")?;
    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::VULKAN,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let adapters = pollster::block_on(instance.enumerate_adapters(w::Backends::VULKAN));
    let adapter = adapters
        .iter()
        .find(|adapter| {
            let i = adapter.get_info();
            i.name == expected
                && i.backend == w::Backend::Vulkan
                && matches!(
                    i.device_type,
                    w::DeviceType::DiscreteGpu | w::DeviceType::IntegratedGpu
                )
        })
        .ok_or_else(|| anyhow::anyhow!("requested Vulkan hardware {expected} unavailable"))?;
    writeln!(stats, "{:#?}", adapter.get_info())?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let faults = Faults::watch(&device);
    ensure!(Landscape::new(&device, &queue, w::TextureFormat::Rgba8Unorm).is_err());
    let mut river = Landscape::new(&device, &queue, w::TextureFormat::Rgba8UnormSrgb)?;
    faults.check()?;
    writeln!(stats, "vertices={:?}", river.counts)?;
    let still = capture(&mut river, &faults, FULL, 90., false)?;
    save(&out, "still", FULL, &still)?;
    // On the right tank, the tower shadow should be darker and cooler than the sunlit area directly above.
    let panel = |y: usize| {
        let mut rgb = [0_u32; 3];
        for row in y..y + 10 {
            for x in 1020..1030 {
                let offset = (row * FULL[0] as usize + x) * 4;
                for i in 0..3 {
                    rgb[i] += u32::from(still[offset + i]);
                }
            }
        }
        rgb.map(|c| c / 100)
    };
    let sun = panel(420);
    let shadow = panel(472);
    writeln!(stats, "right_tank sun={sun:?} shadow={shadow:?}")?;
    ensure!(sun[0] > sun[2] && shadow[0] < shadow[2] && sun[1] > shadow[1] + 30);
    for (name, size) in [("wide", [913, 511]), ("portrait", [600, 800])] {
        let pixels = capture(&mut river, &faults, size, 0., true)?;
        save(&out, name, size, &pixels)?;
        ensure!(pixels.len() == (size[0] * size[1] * 4) as usize);
        writeln!(stats, "{name} {size:?} bytes={}", pixels.len())?;
    }
    ensure!(still == capture(&mut river, &faults, FULL, 2., false)?);
    ensure!(still == capture(&mut river, &faults, FULL, 0., true)?);
    writeln!(
        stats,
        "frozen_after_resize=identical motion_at_zero=identical"
    )?;
    for (name, seconds) in [("frame", 1. / 60.), ("gust", 1.45)] {
        let moving = capture(&mut river, &faults, FULL, seconds, true)?;
        save(&out, name, FULL, &moving)?;
        let total = changed(&still, &moving, [0, 0, 1280, 800]);
        let water = changed(&still, &moving, [450, 640, 650, 708]);
        let plants = changed(&still, &moving, [900, 730, 1280, 800]);
        writeln!(
            stats,
            "{name} seconds={seconds} changed={total} river={water} plants={plants}"
        )?;
        ensure!((100..350_000).contains(&total) && water > 10 && plants > 10);
        ensure!(changed(&still, &moving, [800, 0, 975, 320]) == 0);
    }
    // Zero each selected batch's reflectance without changing geometry, depth, wind or projection.
    let mut s = scene();
    let [shore, tower, left, right, end] = s.starts;
    for (name, range, rect) in [
        ("shore", shore..tower, [320, 552, 660, 608]),
        ("tower", tower..left, [785, 45, 980, 550]),
        ("left", left..right, [680, 300, 840, 560]),
        ("right", right..end, [990, 300, 1160, 560]),
        ("river", s.sky..s.mesh.0.len() as u32, [260, 560, 1050, 800]),
    ] {
        let region = range.start as usize..range.end as usize;
        let saved = s.mesh.0[region.clone()].to_vec();
        for v in &mut s.mesh.0[region.clone()] {
            v[6..9].fill(0.);
        }
        river.vertices = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("visibility reference"),
            contents: bytemuck::cast_slice(&s.mesh.0),
            usage: w::BufferUsages::VERTEX,
        });
        s.mesh.0[region].copy_from_slice(&saved);
        let check = capture(&mut river, &faults, FULL, 0., false)?;
        let count = changed(&still, &check, rect);
        writeln!(stats, "{name} rect={rect:?} pixels={count}")?;
        ensure!(count > 10_000, "insufficient visible area for {name}");
        if name == "left" {
            let reflection = changed(&still, &check, [695, 700, 790, 755]);
            writeln!(stats, "left_tank_reflected={reflection}")?;
            ensure!(reflection > 500, "missing left tank reflection");
        }
    }
    drop(river);
    let mut bgra = Landscape::new(&device, &queue, w::TextureFormat::Bgra8UnormSrgb)?;
    faults.check()?;
    let pixels = capture(&mut bgra, &faults, FULL, 0., false)?;
    save(&out, "bgra", FULL, &pixels)?;
    let diff = changed(&still, &pixels, [0, 0, 1280, 800]);
    writeln!(stats, "bgra_changed={diff}")?;
    ensure!(diff < 1000);
    faults.check()
}
