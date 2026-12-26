//! Render the same cells as the inventory and check the pixels within each primitive's clip.
use super::{input, Probe};
use crate::{icons::Cell, theme};
use anyhow::{ensure, Result};
use egui::{pos2, vec2, Context, FontId, LayerId, Rect, Shape};
use exa_client_runtime::inventory::Stack;
use exa_client_session::session::Session;
use exa_protocol::{InventoryEntry, ItemInstance};
use std::collections::HashSet;
use wgpu::TextureFormat::{Bgra8UnormSrgb, Rgba8UnormSrgb};

#[test]
#[ignore = "requires isolated Vulkan hardware and a system CJK font"]
fn inventory_sheet() -> Result<()> {
    let mut probe = pollster::block_on(Probe::isolated("catalog"))?;
    let ctx = Context::default();
    theme::fonts::install_windows(&ctx)?;
    let mut session = Session::default();
    session.load_demo();
    let model = &session.model;
    let mut rows: Vec<_> = model
        .item_registry
        .as_ref()
        .unwrap()
        .iter()
        .map(|d| InventoryEntry {
            item_id: d.id.clone(),
            quantity: if d.durability_max.is_some() { 1 } else { 2 },
            instance: d.durability_max.map(|n| ItemInstance {
                uuid: [1; 16],
                durability: n / 5,
            }),
        })
        .collect();
    rows.push(InventoryEntry {
        item_id: "legacy:轮轴".into(),
        quantity: 999,
        instance: None,
    });
    ensure!(rows.len() == 64);
    for (i, scale) in [0.8, 1., 1.1, 1.25, 1.5, 2.].into_iter().enumerate() {
        let size = [640., 480.].map(|n| (n * scale) as u32);
        let mut frame = ctx.run_pass(input(size, scale), |ctx| {
            let p = ctx.layer_painter(LayerId::background());
            p.rect_filled(ctx.content_rect(), 0, theme::INK);
            for (j, entry) in rows.iter().enumerate() {
                let cell = Rect::from_min_size(
                    pos2((j % 8) as f32 * 80. + 2., (j / 8) as f32 * 60. + 1.),
                    vec2(76., 57.),
                );
                Cell {
                    key: &format!("{:02}", j + 1),
                    selected: false,
                    dim: false,
                    held: None,
                }
                .paint(&p, cell, Some(&Stack::from_entry(model, entry)));
            }
        });
        ensure!(frame.pixels_per_point == scale);
        let mut clips = Vec::new();
        let mut texts = Vec::new();
        for s in &frame.shapes {
            match &s.shape {
                Shape::Mesh(_) => clips.push(s.clip_rect),
                Shape::Text(t) => {
                    ensure!(ctx.fonts_mut(|f| f.has_glyphs(&FontId::proportional(14.), t.galley.text())), "Missing glyphs at scale {scale}");
                    ensure!(
                        !t.galley.elided,
                        "Elided cell text at scale {scale}, index {}",
                        texts.len()
                    );
                    texts.push((s.clip_rect, t.galley.text().to_owned()));
                }
                _ => {}
            }
        }
        ensure!(clips.len() == 64 && texts.len() == 192);
        let rgba = probe.capture(
            &ctx,
            &mut frame,
            &format!("cells-{i}"),
            size,
            if i % 2 == 0 {
                Rgba8UnormSrgb
            } else {
                Bgra8UnormSrgb
            },
        )?;
        let crop = |r: Rect| {
            let mut pixels = Vec::new();
            for y in (r.top() * scale).ceil() as usize..(r.bottom() * scale).floor() as usize {
                for x in (r.left() * scale).ceil() as usize..(r.right() * scale).floor() as usize {
                    let offset = (y * size[0] as usize + x) * 4;
                    pixels.push([rgba[offset], rgba[offset + 1], rgba[offset + 2]]);
                }
            }
            pixels
        };
        let ink = |p: &[[u8; 3]]| p.iter().filter(|rgb| rgb.iter().any(|&c| c > 65)).count();
        let mut distinct = HashSet::new();
        let mut min_ink = [usize::MAX; 4];
        for (j, (icon, fields)) in clips.into_iter().zip(texts.as_chunks::<3>().0).enumerate() {
            let pixels = crop(icon);
            let count = ink(&pixels);
            ensure!(
                count > pixels.len() / 12 && distinct.insert(pixels),
                "Missing or repeated icon {j} at {scale}, coverage {count}"
            );
            min_ink[0] = min_ink[0].min(count);
            let s = Stack::from_entry(model, &rows[j]);
            ensure!(fields[2].1 == s.name);
            for (k, (rect, _)) in fields.iter().enumerate() {
                let count = ink(&crop(*rect));
                ensure!(count >= 5, "Empty slot {j} field {k} at {scale}");
                min_ink[k + 1] = min_ink[k + 1].min(count);
            }
        }
        eprintln!(
            "scale={scale} icons={} texts={} min_ink={min_ink:?}",
            distinct.len(),
            texts.len()
        );
    }
    Ok(())
}
