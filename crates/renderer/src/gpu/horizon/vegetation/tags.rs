//! Compare shader inputs from resident GPU buffers to a fresh traversal of the same world.
use super::*;
use crate::gpu::pipeline::TERRAIN;
use exa_client_session::presentation::near::terrain_surfaces;
use wgpu as w;

const SIDE: u32 = 2048;
const FORMAT: w::TextureFormat = w::TextureFormat::Rg32Uint;

pub(super) struct Audit {
    pipeline: w::RenderPipeline,
    target: w::Texture,
    tags: BTreeMap<u8, usize>,
    far: usize,
}

impl Audit {
    pub fn new(r: &Renderer) -> Self {
        let device = &r.device;
        let module = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("terrain field probe"),
            source: w::ShaderSource::Wgsl(include_str!("tags.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("terrain field probe"),
            layout: None,
            vertex: w::VertexState {
                module: &module,
                entry_point: Some("point"),
                compilation_options: Default::default(),
                buffers: &TERRAIN,
            },
            primitive: w::PrimitiveState {
                topology: w::PrimitiveTopology::PointList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(w::FragmentState {
                module: &module,
                entry_point: Some("fields"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let target = device.create_texture(&w::TextureDescriptor {
            label: Some("terrain pattern and flags"),
            size: w::Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: FORMAT,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self {
            pipeline,
            target,
            tags: BTreeMap::new(),
            far: 0,
        }
    }

    pub fn record(&mut self, t: &mut Trial, site: &str) -> Result<()> {
        t.renderer.faults.check()?;
        let mut far = false;
        let surfaces: Vec<_> = t
            .renderer
            .terrain()
            .surfaces()
            .filter(|s| match s.ticket {
                Ticket::Near { .. } => true,
                Ticket::Far { .. } => !std::mem::replace(&mut far, true),
            })
            .collect();
        let count: u32 = surfaces.iter().map(|s| s.water.end).sum();
        ensure!(count > 0 && count <= SIDE * SIDE);
        let rows = count.div_ceil(SIDE);
        let pixels = t.reader.read(u64::from(rows * SIDE * 8), |encoder, buf| {
            let view = self.target.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::TRANSPARENT),
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            let mut offset = 0;
            for s in &surfaces {
                pass.set_vertex_buffer(0, s.buffer.slice(..));
                pass.draw(0..s.water.end, offset..offset + 1);
                offset += s.water.end;
            }
            drop(pass);
            encoder.copy_texture_to_buffer(
                self.target.as_image_copy(),
                w::TexelCopyBufferInfo {
                    buffer: buf,
                    layout: w::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(SIDE * 8),
                        rows_per_image: None,
                    },
                },
                w::Extent3d {
                    width: SIDE,
                    height: rows,
                    depth_or_array_layers: 1,
                },
            );
            Ok(())
        })?;
        let mut samples = pixels.as_chunks::<8>().0.iter().map(|p| {
            let [pattern, flags] = *p.as_chunks::<4>().0.first_chunk::<2>().unwrap();
            [u32::from_le_bytes(pattern), u32::from_le_bytes(flags)]
        });
        let mut solid = 0;
        let mut water = 0;
        let mut distant = 0;
        for s in &surfaces {
            let Ticket::Near { origin, .. } = s.ticket else {
                for _ in 0..s.water.end {
                    ensure!(
                        samples.next().is_some_and(|[_, f]| f as u8 == 255),
                        "Tagged far vertex"
                    );
                    distant += 1;
                }
                continue;
            };
            let (mesh, liquid, _) = terrain_surfaces(t.game.frame().world, origin);
            ensure!(
                mesh.faces.len() * 6 == s.solid.len() && mesh.faces.len() == mesh.tags.len(),
                "Solid count mismatch at {origin:?}"
            );
            ensure!(
                liquid.vertices.len() == s.water.len(),
                "Water count mismatch at {origin:?}"
            );
            for (face, tag) in mesh.faces.iter().zip(mesh.tags) {
                let pattern = face.finish().1;
                if tag == 255 {
                    ensure!(exa_protocol::block_parts(face.block).is_some());
                } else {
                    ensure!(tag & 31 == face.block && matches!(face.block,1..=5|7..=23));
                    let known = match face.block {
                        1 | 2 => 3,
                        3 => 2,
                        9 => 7,
                        14 => 11,
                        15 => 8,
                        20 => 13,
                        _ => pattern,
                    };
                    ensure!(pattern == known);
                    *self.tags.entry(tag).or_default() += 1;
                }
                let flags = u32::from_le_bytes([tag, face.face_occlusion, face.bevel_mask, 0]);
                for _ in 0..6 {
                    let got = samples.next().context("Missing solid vertex")?;
                    ensure!(
                        got == [pattern, flags],
                        "Field mismatch at {:?} expected {pattern}/{flags}, got {got:?}",
                        face.cell
                    );
                }
                solid += 1;
            }
            for v in liquid.vertices {
                let flags = u32::from_le_bytes([255, v.face_occlusion, v.bevel_mask, 0]);
                ensure!(
                    samples.next() == Some([v.pattern, flags]),
                    "Water mismatch at {origin:?}"
                );
                water += 1;
            }
        }
        ensure!(solid > 0 && (site != "bank" || water > 0));
        ensure!(samples.all(|pixel| pixel == [0, 0]));
        self.far += distant;
        eprintln!(
            "GPU tags {site}: {solid} solid faces, {water} water and {distant} distant vertices"
        );
        Ok(())
    }

    pub fn finish(self) -> Result<()> {
        eprintln!(
            "GPU material histogram {:?}, distant vertices {}",
            self.tags, self.far
        );
        ensure!(self.far > 0);
        for id in [1, 2, 9, 14, 15, 20] {
            ensure!(
                self.tags.keys().any(|tag| tag & 31 == id),
                "Missing block {id}"
            );
        }
        for bit in [32, 64, 128] {
            ensure!(
                self.tags.keys().any(|tag| tag & bit != 0),
                "Missing adjacency bit {bit}"
            );
        }
        Ok(())
    }
}
