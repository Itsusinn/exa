mod capture;
mod catalog;

use super::Painter;
use crate::{theme, Menu};
use anyhow::{ensure, Context as _, Result};
pub(crate) use capture::Probe;
use egui::{
    pos2, vec2, Align2, Color32, ColorImage, Context, FontId, LayerId, RawInput, Rect, Shape,
    TextureId, TextureOptions,
};
use exa_client_runtime::{
    settings::{Settings, Startup},
    Host,
};
use wgpu::TextureFormat::{Bgra8UnormSrgb, Rgba8UnormSrgb};

fn input([w, h]: [u32; 2], scale: f32) -> RawInput {
    let mut raw = RawInput {
        screen_rect: Some(Rect::from_min_size(
            Default::default(),
            vec2(w as f32, h as f32) / scale,
        )),
        ..Default::default()
    };
    raw.viewports
        .get_mut(&raw.viewport_id)
        .unwrap()
        .native_pixels_per_point = Some(scale);
    raw
}

#[test]
#[ignore = "requires RX 7900 XTX Vulkan with driver and event checks"]
fn vulkan_overlay() -> Result<()> {
    let mut probe = pollster::block_on(Probe::open("m5b"))?;
    let ctx = Context::default();
    theme::fonts::install_for_test(&ctx)?;
    swatches(&mut probe, &ctx)?;
    menu(&mut probe, &ctx)
}

fn swatches(probe: &mut Probe, ctx: &Context) -> Result<()> {
    let mut handle = ctx.load_texture(
        "two colours",
        ColorImage::filled([2, 1], Color32::GREEN),
        TextureOptions::NEAREST,
    );
    let id = handle.id();
    let size = [257, 160];
    let mut previous = Vec::new();
    for (i, label) in ["单人", "多人"].into_iter().enumerate() {
        if i == 1 {
            handle.set_partial(
                [1, 0],
                ColorImage::filled([1, 1], Color32::RED),
                TextureOptions::NEAREST,
            );
        }
        let mut frame = ctx.run_pass(input(size, 1.), |ctx| {
            let painter = ctx.layer_painter(LayerId::background());
            painter
                .with_clip_rect(Rect::from_min_max(pos2(12., 8.), pos2(56., 32.)))
                .rect_filled(
                    Rect::from_min_max(pos2(2., 2.), pos2(76., 44.)),
                    0,
                    Color32::from_rgba_premultiplied(128, 64, 0, 128),
                );
            painter.image(
                id,
                Rect::from_min_max(pos2(80., 8.), pos2(144., 40.)),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            painter.text(
                pos2(12., 60.),
                Align2::LEFT_TOP,
                label,
                FontId::proportional(32.),
                Color32::WHITE,
            );
            // Emit platform commands only. Tests never access the system clipboard.
            ctx.copy_text(label.into());
        });
        let font_patches = frame
            .textures_delta
            .set
            .get(&TextureId::Managed(0))
            .map_or(0, |v| v.iter().filter(|d| d.pos.is_some()).count());
        let bytes = probe.capture(
            ctx,
            &mut frame,
            &format!("glyph-{i}"),
            size,
            if i == 0 {
                Rgba8UnormSrgb
            } else {
                Bgra8UnormSrgb
            },
        )?;
        ensure!(!frame.platform_output.commands.is_empty());
        ensure!(ctx.fonts_mut(|f| f.has_glyphs(&FontId::proportional(32.), label)));
        let pixel = |x: usize, y: usize| {
            let start = (y * size[0] as usize + x) * 4;
            &bytes[start..start + 4]
        };
        let base = [0, 0, 255, 255];
        let blend = pixel(12, 8);
        eprintln!(
            "{label} blend={blend:?} base={:?} patches={font_patches}",
            pixel(11, 8)
        );
        // Linear RGB after blending is (128/255, srgb_decode(0.5)*128/255, 127/255).
        for y in 0..48 {
            for x in 0..78 {
                let expected = if (12..56).contains(&x) && (8..32).contains(&y) {
                    [188, 93, 187, 255]
                } else {
                    base
                };
                ensure!(
                    pixel(x, y)
                        .iter()
                        .zip(expected)
                        .all(|(&a, b)| a.abs_diff(b) <= 1),
                    "blend or clipping error ({x}, {y}) {:?}",
                    pixel(x, y)
                );
            }
        }
        ensure!(pixel(96, 20) == Color32::GREEN.to_array());
        let right = if i == 0 { Color32::GREEN } else { Color32::RED };
        ensure!(pixel(128, 20) == right.to_array());
        let mask: Vec<_> = bytes
            .chunks_exact(size[0] as usize * 4)
            .skip(50)
            .flat_map(|row| row.as_chunks::<4>().0.iter().map(|p| p[0] > 120))
            .collect();
        let ink = mask.iter().filter(|&&lit| lit).count();
        let changed = mask.iter().zip(&previous).filter(|(a, b)| a != b).count();
        eprintln!(
            "{label} ink={ink} changed={changed} texture={:?}",
            pixel(128, 20)
        );
        ensure!(ink > 100);
        if i != 0 {
            ensure!(changed > 50 && font_patches > 0);
        }
        previous = mask;
    }
    drop(handle);
    let mut last = ctx.run_pass(input(size, 1.), |ctx| {
        ctx.layer_painter(LayerId::background()).image(
            id,
            Rect::from_min_max(pos2(0., 0.), pos2(64., 32.)),
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    });
    let pixels = probe.capture(ctx, &mut last, "last-use", size, Rgba8UnormSrgb)?;
    ensure!(pixels[48 * 4..49 * 4] == Color32::RED.to_array());
    ensure!(!probe.painter.textures.contains_key(&id));
    let mut empty = ctx.run_pass(input(size, 1.), |_| {});
    let pixels = probe.capture(ctx, &mut empty, "empty", size, Rgba8UnormSrgb)?;
    let (colors, _) = pixels.as_chunks::<4>();
    ensure!(colors.iter().all(|p| *p == [0, 0, 255, 255]));
    Ok(())
}

fn menu(probe: &mut Probe, ctx: &Context) -> Result<()> {
    let startup = Startup::resolve(Vec::<String>::new(), &probe.out, Some(&probe.out), |_| None)?;
    let mut settings = Settings::default();
    settings.motion = false;
    let mut menu = Menu::new(&startup, &settings);
    let host = Host::default();
    for (size, dpi, format) in [
        ([1280, 800], 1., Rgba8UnormSrgb),
        ([1920, 1200], 1.5, Bgra8UnormSrgb),
    ] {
        let scale = theme::pixels_per_point(settings.scale, size, dpi);
        let mut output = menu.run(ctx, input(size, scale), &host.frame());
        let rect = output.full.shapes.iter().find_map(|clipped| {
            if let Shape::Text(text) = &clipped.shape {
                if text.galley.text() == "单人游戏" {
                    return Some(text.visual_bounding_rect());
                }
            }
            None
        });
        let pixels = probe.capture(
            ctx,
            &mut output.full,
            &format!("menu-{}", size[0]),
            size,
            format,
        )?;
        ensure!(output.action.is_none() && output.full.pixels_per_point == dpi);
        ensure!(
            ctx.fonts_mut(|f| f.has_glyphs(&theme::display(18.), "单人游戏")),
            "Missing glyphs for the single player label"
        );
        let rect = rect.context("single-player label missing")?;
        let mut ink = 0;
        let mut background = 0;
        for y in (rect.top() * scale) as usize..(rect.bottom() * scale) as usize {
            for x in (rect.left() * scale) as usize..(rect.right() * scale) as usize {
                let offset = (y * size[0] as usize + x) * 4;
                let rgb = &pixels[offset..offset + 3];
                ink += usize::from(rgb[0] < 80 && rgb[1] < 80);
                background += usize::from(rgb[0] > 200 && rgb[1] > 150);
            }
        }
        eprintln!("single-player rect={rect:?} dpi={dpi} ink={ink} background={background}");
        ensure!(ink > 50 && background > 100);
    }
    Ok(())
}
