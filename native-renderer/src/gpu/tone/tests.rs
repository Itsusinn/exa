use super::*;
use crate::gpu::probe;
use std::io::Write;

mod contact;
mod reflection;

impl Tone {
    pub(in crate::gpu) fn capture_linear(&self, reader: &probe::Reader) -> Result<Vec<u8>> {
        let target = self.cached.lock().unwrap().clone().expect("Missing scene");
        let [width, height] = target.size;
        let stride = width * 8;
        ensure!(stride.is_multiple_of(w::COPY_BYTES_PER_ROW_ALIGNMENT));
        let texture = target.view.texture();
        reader.read(u64::from(height) * u64::from(stride), |encoder, buffer| {
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                w::TexelCopyBufferInfo {
                    buffer,
                    layout: w::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(stride),
                        rows_per_image: None,
                    },
                },
                texture.size(),
            );
            Ok(())
        })
    }
}

// Double-precision reference evaluated before half-float storage and sRGB quantization.
const TARGETS: [([f64; 3], [u8; 3]); 12] = [
    ([0., 0., 0.], [0, 0, 0]),
    ([0.015625, 0.015625, 0.015625], [20, 20, 20]),
    ([0.0625, 0.0625, 0.0625], [72, 72, 72]),
    ([0.18, 0.18, 0.18], [149, 149, 149]),
    ([0.5, 0.5, 0.5], [224, 224, 224]),
    ([0.75, 0.75, 0.75], [244, 244, 244]),
    ([1., 1., 1.], [255, 255, 255]),
    ([1., 0.25, 0.125], [255, 185, 138]),
    ([0.0625, 0.5, 0.25], [127, 224, 181]),
    ([0.125, 0.25, 1.], [144, 177, 255]),
    ([2., 0.25, 0.125], [255, 201, 150]),
    ([3., 4., 5.], [255, 255, 255]),
];

// Reference for comparisons in linear display space, before sRGB encoding.
pub(in crate::gpu) fn reference([r, g, b]: [f64; 3]) -> [f64; 3] {
    fn fit(x: f64) -> f64 {
        let t = x * 1.8;
        (t * t + 0.0245786 * t - 0.000090537) / (0.983729 * t * t + 0.432951 * t + 0.238081)
    }
    let x = fit(r * 0.59719 + g * 0.35458 + b * 0.04823);
    let y = fit(r * 0.07600 + g * 0.90834 + b * 0.01566);
    let z = fit(r * 0.02840 + g * 0.13383 + b * 0.83777);
    [
        1.60475 * x - 0.53108 * y - 0.07367 * z,
        1.10813 * y - 0.10208 * x - 0.00605 * z,
        1.07602 * z - 0.00327 * x - 0.07276 * y,
    ]
    .map(|c| (c / fit(1.)).clamp(0., 1.))
}

#[test]
fn reference_preserves_swatches() {
    for (input, expected) in TARGETS {
        let bytes = reference(input).map(|c| {
            let encoded = if c <= 0.0031308 {
                12.92 * c
            } else {
                1.055 * c.powf(1. / 2.4) - 0.055
            };
            (255. * encoded).round() as u8
        });
        assert_eq!(bytes, expected);
    }
}

#[test]
#[ignore = "Requires guarded Vulkan and a fresh EXA_M11G_DIR"]
fn fixed_exposure() -> Result<()> {
    use w::TextureFormat::*;
    let (renderer, out) = probe::open("EXA_M11G_DIR", "tone")?;
    let device = &renderer.device;
    let reader = probe::Reader::new(&renderer);
    let mut log = std::fs::File::create_new(out.join("samples.txt"))?;
    for format in [Rgba8UnormSrgb, Rgba8Unorm, Bgra8UnormSrgb] {
        let mut tone = Tone::new(device, format);
        let mut previous = None;
        for width in [64, 128] {
            let size = w::Extent3d {
                width,
                height: 2,
                depth_or_array_layers: 1,
            };
            let color = device.create_texture(&w::TextureDescriptor {
                label: Some("reference swatch"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format,
                usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let screen = color.create_view(&Default::default());
            let target = tone.target(device, &screen, None)?;
            ensure!(target.view.texture().format() == HDR && target.size == [width, 2]);
            ensure!(previous
                .replace(target.view.clone())
                .is_none_or(|v| v != target.view));
            let stride = width * 4;
            let bytes = u64::from(stride) * 2;
            for (input, expected) in TARGETS {
                let [r, g, b] = input;
                let raw = reader.read(bytes, |enc, dst| {
                    ensure!(target.view == tone.target(device, &screen, None)?.view);
                    drop(enc.begin_render_pass(&w::RenderPassDescriptor {
                        label: Some("linear input"),
                        color_attachments: &[Some(w::RenderPassColorAttachment {
                            view: &target.view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: w::Operations {
                                load: w::LoadOp::Clear(w::Color { r, g, b, a: 0.75 }),
                                store: w::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    }));
                    tone.resolve(enc, &target, &screen);
                    enc.copy_texture_to_buffer(
                        color.as_image_copy(),
                        w::TexelCopyBufferInfo {
                            buffer: dst,
                            layout: w::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(stride),
                                rows_per_image: None,
                            },
                        },
                        size,
                    );
                    Ok(())
                })?;
                let [r, g, b] = expected;
                let rgba = if format == Bgra8UnormSrgb {
                    [b, g, r, 191]
                } else {
                    [r, g, b, 191]
                };
                writeln!(log, "{format:?} {width} {input:?} {rgba:?} {:?}", &raw[..4])?;
                ensure!(
                    raw.as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| p.iter().zip(rgba).all(|(a, b)| a.abs_diff(b) <= 1)),
                    "Incorrect tone response for {input:?} on {format:?}: {:?}",
                    &raw[..4]
                );
            }
        }
        tone.clear();
        ensure!(tone.cached.lock().unwrap().is_none());
    }
    renderer.faults.check()
}
