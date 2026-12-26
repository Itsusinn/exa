mod probe;

use super::{w, Mesh, DEPTH, FONT};
use crate::{painter::Probe, theme, world_text::Label};
use anyhow::{ensure, Result};
use egui::{pos2, vec2, Color32, Context, LayerId, RawInput, Rect};

const WIDTH: u32 = 512;
const HEIGHT: u32 = 192;
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
#[ignore = "requires RX 7900 XTX Vulkan with driver and event checks"]
fn vulkan_world_text() -> Result<()> {
    let mut probe = pollster::block_on(Probe::open("m8g7b"))?;
    let mut mesh = Mesh::default();
    let mut reference = Vec::new();
    for format in [
        w::TextureFormat::Rgba8UnormSrgb,
        w::TextureFormat::Bgra8UnormSrgb,
    ] {
        let ctx = Context::default();
        theme::fonts::install_for_test(&ctx)?;
        let mut capture = |name: &str, wall: f32, scale: f32, text: &str| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Default::default(),
                    vec2(WIDTH as f32, HEIGHT as f32) / scale,
                )),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&input.viewport_id)
                .unwrap()
                .native_pixels_per_point = Some(scale);
            mesh.clear();
            let mut frame = ctx.run_pass(input, |ctx| {
                // The sloped surface is nearer on the left and farther on the right. Projection splits it at screen centre.
                let label = Label {
                    center: [0., 0., -2.],
                    basis: [[0.8, 0., -0.6], [0., 1., 0.], [0.6, 0., 0.8]],
                    color: [1., 0.25, 0., 1.],
                    height: 0.48,
                    max_width: 2.6,
                    text,
                };
                let clip = [
                    [1., 0., 0., 0.],
                    [0., WIDTH as f32 / HEIGHT as f32, 0., 0.],
                    [0., 0., 0., -1.],
                    [0., 0., 1., 0.],
                ];
                if name.starts_with("bag-") {
                    mesh.rebuild_with_remains(ctx, clip, [], [[0., -0.62, -1.25]]);
                    assert_eq!(mesh.labels(), 1);
                    assert_eq!(mesh.indices().len(), 5 * 9 * 6);
                } else if !text.is_empty() {
                    mesh.rebuild(ctx, clip, [label]);
                }
                if name == "hud" {
                    ctx.layer_painter(LayerId::background()).rect_filled(
                        Rect::from_min_max(pos2(0., 0.), pos2(256., HEIGHT as f32)),
                        0,
                        Color32::GREEN,
                    );
                }
            });
            if name == "patch" {
                ensure!(frame.textures_delta.set[&FONT]
                    .iter()
                    .any(|d| d.pos.is_some()));
            }
            if name == "release" {
                frame.textures_delta.free.insert(FONT);
            }
            probe.capture_world(
                &ctx,
                &mut frame,
                &mesh,
                &format!("{format:?}-{name}"),
                format,
                wall,
            )
        };
        let text = "压力123.4kPa";
        let visible = capture("visible", 0.1, 1., text)?;
        if !reference.is_empty() {
            ensure!(reference == visible);
        }
        let hidden = capture("hidden", 0.95, 1., text)?;
        let partial = capture("partial", 0.5, 1., text)?;
        let hud = capture("hud", 0.1, 1., text)?;
        let empty = capture("empty", 0.1, 1., "")?;
        let mut hits = [0; 2];
        let mut edges = 0;
        for (i, pixel) in visible.as_chunks::<4>().0.iter().enumerate() {
            let range = i * 4..i * 4 + 4;
            let left = i % (WIDTH as usize) < WIDTH as usize / 2;
            ensure!(hidden[range.clone()] == BLUE && empty[range.clone()] == BLUE);
            if left {
                ensure!(&partial[range.clone()] == pixel);
                ensure!(hud[range] == [0, 255, 0, 255]);
            } else {
                ensure!(partial[range.clone()] == BLUE);
                ensure!(&hud[range] == pixel);
            }
            hits[usize::from(left)] += usize::from(*pixel != BLUE);
            edges += usize::from(pixel[0] > 0 && pixel[0] < 255 && pixel[2] > 0);
        }
        ensure!(hits.iter().all(|&pixels| pixels > 150) && edges > 100);
        ensure!(visible
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] == 255 && p[1].abs_diff(137) <= 1 && p[2] == 0));
        // Identical glyphs project taller on the left. Compare total covered column heights on each side.
        let repeated = capture("perspective", 0.1, 1., "88888888")?;
        let mut heights = [0; 2];
        for x in 0..WIDTH as usize {
            let rows = (0..HEIGHT as usize).filter(|y| {
                let i = (y * WIDTH as usize + x) * 4;
                repeated[i] > 32
            });
            let side = usize::from(x >= WIDTH as usize / 2);
            heights[side] = heights[side].max(rows.count());
        }
        ensure!(heights[0] > heights[1] + 3);
        let bag = capture("bag-visible", 0.1, 1., "")?;
        let masked = capture("bag-hidden", 0.95, 1., "")?;
        ensure!(masked == empty);
        let mut face = 0;
        let mut outline = 0;
        for pixel in bag.as_chunks::<4>().0 {
            face += usize::from(pixel[0] > 200 && pixel[1] > 200 && pixel[2] > 190);
            outline += usize::from(pixel[..3].iter().all(|&c| c < 48));
        }
        ensure!(
            face > 60 && outline > 60,
            "Insufficient bag caption coverage: {face} face, {outline} outline"
        );
        let update = "温度98.7℃";
        let patch = capture("patch", 0.1, 1., update)?;
        let scaled = capture("scaled", 0.1, 1.5, update)?;
        ensure!(patch != visible && patch != empty && scaled != empty);
        ensure!(capture("release", 0.1, 1.5, update)? == scaled);
        reference = visible;
    }
    Ok(())
}
