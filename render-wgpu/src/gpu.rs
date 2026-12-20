use crate::bench::UploadMeter;
use anyhow::{ensure, Context, Result};
use exa_render_scene::{Frame, Key, Material, Package, Resource};
use exa_render_wgpu::TerrainLayout;
use serde_json::{json, Value};
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};
use wgpu::{self as w, BufferUsages as B};

pub const TAG: w::TextureFormat = w::TextureFormat::R32Uint;
pub const COLOR: w::TextureFormat = w::TextureFormat::Rgba8UnormSrgb;
pub const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;

pub struct Gpu {
    pub layout: TerrainLayout,
    max_buffer_size: u64,
    #[cfg(all(windows, feature = "window"))]
    pub instance: w::Instance,
    #[cfg(all(windows, feature = "window"))]
    pub adapter: w::Adapter,
    pub device: w::Device,
    pub queue: w::Queue,
    pub info: Value,
    errors: mpsc::Receiver<String>,
}

impl Gpu {
    pub async fn open(layout: TerrainLayout) -> Result<Self> {
        let instance = w::Instance::new(w::InstanceDescriptor {
            backends: w::Backends::VULKAN,
            ..w::InstanceDescriptor::new_without_display_handle()
        });
        let adapters = instance.enumerate_adapters(w::Backends::VULKAN).await;
        let expected = std::env::var_os("EXA_R10_ADAPTER")
            .map(|s| s.into_string().ok().context("invalid EXA_R10_ADAPTER"))
            .transpose()?;
        let adapter = adapters
            .iter()
            .find(|a| {
                let i = a.get_info();
                i.backend == w::Backend::Vulkan
                    && matches!(
                        i.device_type,
                        w::DeviceType::DiscreteGpu | w::DeviceType::IntegratedGpu
                    )
                    && expected.as_ref().is_none_or(|name| i.name == *name)
            })
            .with_context(|| {
                format!("GPU unverified: Vulkan hardware {expected:?} unavailable, no fallback")
            })?;
        let i = adapter.get_info();
        eprintln!("{i:?}");
        let (device, queue) = adapter
            .request_device(&w::DeviceDescriptor::default())
            .await?;
        let (tx, errors) = mpsc::channel();
        let lost = tx.clone();
        device.set_device_lost_callback(move |reason, message| {
            if reason == w::DeviceLostReason::Unknown {
                let _ = lost.send(format!("device lost: {message}"));
            }
        });
        device.on_uncaptured_error(Arc::new(move |error: w::Error| {
            let _ = tx.send(format!("wgpu error: {error}"));
        }));
        let info = json!({"adapter":i.name,"expected":expected,"device_type":format!("{:?}",i.device_type), "backend":format!("{:?}",i.backend),
            "driver":i.driver,"driver_info":i.driver_info,"pci":i.device_pci_bus_id,
            "adapter_limits":format!("{:?}",adapter.limits()),"device_limits":format!("{:?}",device.limits()),
            "color":format!("{COLOR:?}"),"depth":format!("{DEPTH:?}"),"reverse_z":true,
            "samples":1,"scale":1,"vsync":null,"max_fps":null,"presentation":false});
        Ok(Self {
            layout,
            max_buffer_size: device.limits().max_buffer_size,
            #[cfg(all(windows, feature = "window"))]
            adapter: adapter.clone(),
            #[cfg(all(windows, feature = "window"))]
            instance,
            device,
            queue,
            info,
            errors,
        })
    }

    pub fn check(&self) -> Result<()> {
        if let Ok(error) = self.errors.try_recv() {
            anyhow::bail!(error);
        }
        Ok(())
    }

    pub fn drain(&self) -> Result<()> {
        self.device.poll(w::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(60)),
        })?;
        self.check()
    }

    fn buffer(&self, data: &[u8], usage: B, meter: &mut UploadMeter) -> Result<w::Buffer> {
        let size = data.len() as u64;
        ensure!(
            size > 0
                && size.is_multiple_of(w::COPY_BUFFER_ALIGNMENT)
                && size <= self.max_buffer_size,
            "invalid buffer size"
        );
        let buffer = self.device.create_buffer(&w::BufferDescriptor {
            label: None,
            size,
            usage: usage | B::COPY_DST,
            mapped_at_creation: false,
        });
        ensure!(buffer.size() == size && buffer.usage() == (usage | B::COPY_DST));
        meter.write(size, || self.queue.write_buffer(&buffer, 0, data));
        Ok(buffer)
    }
}

enum Surface {
    Split {
        vertices: Vec<w::Buffer>,
        indices: w::Buffer,
    },
    Packed {
        buffer: w::Buffer,
        offsets: [u64; 7],
    },
}

// All five vertex planes and the local Uint32 indices share one owned buffer.
// Store byte boundaries, never borrowed BufferSlices or aliases to other meshes.
fn boundaries(lengths: [usize; 6], size: usize) -> Result<[u64; 7]> {
    let mut offsets = [0u64; 7];
    for (i, len) in lengths.into_iter().enumerate() {
        ensure!(len > 0 && len.is_multiple_of(4), "invalid terrain plane");
        offsets[i + 1] = offsets[i]
            .checked_add(len as u64)
            .context("plane overflow")?;
    }
    ensure!(offsets[6] == size as u64, "surface length mismatch");
    Ok(offsets)
}

impl Surface {
    fn count(&self) -> u32 {
        let bytes = match self {
            Self::Split { indices, .. } => indices.size(),
            Self::Packed { offsets, .. } => offsets[6] - offsets[5],
        };
        (bytes / 4) as u32
    }
}

#[cfg(test)]
#[test]
fn checked_terrain_offsets() {
    let lengths = [36, 36, 24, 48, 24, 12];
    assert_eq!(
        boundaries(lengths, 180).unwrap(),
        [0, 36, 72, 96, 144, 168, 180]
    );
    for n in [179, 181] {
        assert!(boundaries(lengths, n).is_err());
    }
    for len in [0, 35, usize::MAX - 3] {
        let mut invalid = lengths;
        invalid[1] = len;
        assert!(boundaries(invalid, 180).is_err());
    }
}

pub struct Mesh<'a> {
    pub id: usize,
    pub resource: &'a Resource,
    surfaces: Vec<Surface>,
    tag: Option<w::BindGroup>,
    pub instances: usize,
}

impl<'a> Mesh<'a> {
    pub fn upload(
        gpu: &Gpu,
        renderer: &Renderer,
        package: &'a Package,
        id: usize,
        meter: &mut UploadMeter,
    ) -> Result<Self> {
        let manifest = package.manifest();
        let resource = &manifest.resources[id];
        let mut surfaces = Vec::new();
        let mut instances = 0;
        for &sid in &resource.surfaces {
            let p = package.planes(sid).context("missing geometry")?;
            let s = &manifest.surfaces[sid];
            if gpu.layout == TerrainLayout::Packed
                && matches!(s.material, Material::Solid | Material::Water)
            {
                let data = package.surface_bytes(sid).context("missing terrain")?;
                let offsets = boundaries(
                    [p.positions, p.normals, p.uv, p.colors, p.uv2, p.indices].map(<[u8]>::len),
                    data.len(),
                )?;
                ensure!(p.positions.len() == s.vertices * 12 && p.indices.len() == s.indices * 4);
                let buffer = gpu.buffer(data, B::VERTEX | B::INDEX, meter)?;
                surfaces.push(Surface::Packed { buffer, offsets });
                instances = 1;
                continue;
            }
            let mut vertices = vec![
                gpu.buffer(p.positions, B::VERTEX, meter)?,
                gpu.buffer(p.normals, B::VERTEX, meter)?,
                gpu.buffer(p.uv, B::VERTEX, meter)?,
            ];
            if let (Key::Gallery { translations, .. }, Material::Industrial { albedo_linear, .. }) =
                (&resource.key, &s.material)
            {
                let data = translations.map(|[x, y, z]| {
                    let [r, g, b, a] = *albedo_linear;
                    [x, y, z, r, g, b, a]
                });
                let buffer = gpu.buffer(bytemuck::cast_slice(&data), B::VERTEX, meter)?;
                instances = buffer.size() as usize / 28;
                ensure!(instances == translations.len());
                vertices.push(buffer);
            } else {
                vertices.push(gpu.buffer(p.colors, B::VERTEX, meter)?);
                vertices.push(gpu.buffer(p.uv2, B::VERTEX, meter)?);
                instances = 1;
            }
            let indices = gpu.buffer(p.indices, B::INDEX, meter)?;
            ensure!(
                indices.size() == (s.indices * 4) as u64
                    && vertices[0].size() == (s.vertices * 12) as u64
            );
            surfaces.push(Surface::Split { vertices, indices });
        }
        gpu.check()?;
        let tag = renderer
            .tags
            .as_ref()
            .filter(|_| instances > 0)
            .map(|layout| {
                let first = u32::try_from(id * 4 + 1)?;
                let buffer = gpu.buffer(
                    &first.to_le_bytes(),
                    B::UNIFORM,
                    &mut UploadMeter::default(),
                )?;
                Ok::<_, anyhow::Error>(gpu.device.create_bind_group(&w::BindGroupDescriptor {
                    label: Some("probe resource"),
                    layout,
                    entries: &[w::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    }],
                }))
            })
            .transpose()?;
        let mesh = Self {
            tag,
            id,
            resource,
            surfaces,
            instances,
        };
        ensure!(Some(mesh.triangles()) == manifest.triangles(id));
        Ok(mesh)
    }

    pub fn triangles(&self) -> usize {
        self.surfaces.iter().map(|s| s.count() as usize / 3).sum()
    }

    pub fn buffers(&self) -> (usize, u64) {
        let mut count = 0;
        let mut bytes = 0;
        for s in &self.surfaces {
            match s {
                Surface::Split { vertices, indices } => {
                    count += vertices.len() + 1;
                    bytes += indices.size() + vertices.iter().map(w::Buffer::size).sum::<u64>();
                }
                Surface::Packed { buffer, .. } => {
                    count += 1;
                    bytes += buffer.size();
                }
            }
        }
        (count, bytes)
    }
}

pub struct Renderer {
    tags: Option<w::BindGroupLayout>,
    terrain: w::RenderPipeline,
    gallery: w::RenderPipeline,
    uniform: w::Buffer,
    camera: w::BindGroup,
}

fn pipeline(
    device: &w::Device,
    layout: &w::PipelineLayout,
    shader: &w::ShaderModule,
    gallery: bool,
    probe: bool,
    format: w::TextureFormat,
) -> w::RenderPipeline {
    let plane = |array_stride, attributes| {
        Some(w::VertexBufferLayout {
            array_stride,
            step_mode: w::VertexStepMode::Vertex,
            attributes,
        })
    };
    let instance_attrs = w::vertex_attr_array![3=>Float32x3,4=>Float32x4];
    let mut buffers = vec![
        plane(12, &w::vertex_attr_array![0=>Float32x3]),
        plane(12, &w::vertex_attr_array![1=>Float32x3]),
        plane(8, &w::vertex_attr_array![2=>Float32x2]),
    ];
    if gallery {
        buffers.push(Some(w::VertexBufferLayout {
            array_stride: 28,
            step_mode: w::VertexStepMode::Instance,
            attributes: &instance_attrs,
        }));
    } else {
        buffers.extend([
            plane(16, &w::vertex_attr_array![3=>Float32x4]),
            plane(8, &w::vertex_attr_array![4=>Float32x2]),
        ]);
    }
    let entry_point = Some(if gallery { "gallery" } else { "terrain" });
    let mut targets = vec![Some(format.into())];
    if probe {
        targets.push(Some(TAG.into()));
    }
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: entry_point,
        layout: Some(layout),
        vertex: w::VertexState {
            module: shader,
            entry_point,
            compilation_options: Default::default(),
            buffers: &buffers,
        },
        fragment: Some(w::FragmentState {
            module: shader,
            entry_point: Some(if probe { "probe" } else { "shade" }),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        primitive: w::PrimitiveState {
            topology: w::PrimitiveTopology::TriangleList,
            front_face: w::FrontFace::Cw,
            cull_mode: Some(w::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(w::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(w::CompareFunction::GreaterEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[derive(Default)]
pub struct Draws {
    pub ids: Vec<usize>,
    pub calls: usize,
    pub primitives: usize,
    pub objects: usize,
}

impl Renderer {
    pub fn new(gpu: &Gpu, format: w::TextureFormat, probe: bool) -> Result<Self> {
        let device = &gpu.device;
        let shader = device.create_shader_module(w::include_wgsl!("replay.wgsl"));
        let camera_layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: None,
            entries: &[w::BindGroupLayoutEntry {
                binding: 0,
                visibility: w::ShaderStages::VERTEX,
                ty: w::BindingType::Buffer {
                    ty: w::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tags = probe.then(|| {
            device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
                label: Some("probe"),
                entries: &[w::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Buffer {
                        ty: w::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            })
        });
        let mut groups = vec![Some(&camera_layout)];
        groups.extend(tags.as_ref().map(Some));
        let layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &groups,
            ..Default::default()
        });
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("camera"),
            size: 64,
            usage: B::UNIFORM | B::COPY_DST,
            mapped_at_creation: false,
        });
        let camera = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &camera_layout,
            entries: &[w::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let terrain = pipeline(device, &layout, &shader, false, probe, format);
        let gallery = pipeline(device, &layout, &shader, true, probe, format);
        gpu.check()?;
        Ok(Self {
            tags,
            terrain,
            gallery,
            uniform,
            camera,
        })
    }

    pub fn publish_camera(&self, gpu: &Gpu, package: &Package, f: &Frame) {
        self.set_camera(gpu, f, package.manifest().clip, package.manifest().viewport);
    }

    pub fn set_camera(&self, gpu: &Gpu, f: &Frame, clip: [f32; 2], size: [u32; 2]) {
        let matrix = exa_render_wgpu::camera(f.eye, f.yaw, f.pitch, f.fov_y_deg, clip, size);
        gpu.queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::cast_slice(&matrix.to_cols_array()),
        );
    }

    pub fn draw(
        &self,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        depth: &w::TextureView,
        tag: Option<&w::TextureView>,
        selected: &[&Mesh<'_>],
    ) -> Draws {
        let linear = |c: f64| ((c / 255. + 0.055) / 1.055).powf(2.4);
        let background = w::Color {
            r: linear(151.),
            g: linear(185.),
            b: linear(208.),
            a: 1.,
        };
        let attachment = |view, clear| {
            Some(w::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(clear),
                    store: w::StoreOp::Store,
                },
            })
        };
        let colors = [
            attachment(color, background),
            tag.and_then(|v| attachment(v, w::Color::TRANSPARENT)),
        ];
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &colors[..1 + usize::from(tag.is_some())],
            depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(w::Operations {
                    load: w::LoadOp::Clear(0.),
                    store: w::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let mut draws = Draws::default();
        pass.set_bind_group(0, &self.camera, &[]);
        for mesh in selected {
            if mesh.surfaces.is_empty() {
                continue;
            }
            pass.set_pipeline(if mesh.instances > 1 {
                &self.gallery
            } else {
                &self.terrain
            });
            if let Some(group) = &mesh.tag {
                pass.set_bind_group(1, group, &[]);
            }
            draws.ids.push(mesh.id);
            draws.objects += mesh.instances;
            for s in &mesh.surfaces {
                let indices = match s {
                    Surface::Split { vertices, indices } => {
                        for (i, buffer) in vertices.iter().enumerate() {
                            pass.set_vertex_buffer(i as u32, buffer.slice(..));
                        }
                        indices.slice(..)
                    }
                    Surface::Packed { buffer, offsets } => {
                        for i in 0..5 {
                            pass.set_vertex_buffer(
                                i as u32,
                                buffer.slice(offsets[i]..offsets[i + 1]),
                            );
                        }
                        buffer.slice(offsets[5]..offsets[6])
                    }
                };
                pass.set_index_buffer(indices, w::IndexFormat::Uint32);
                pass.draw_indexed(0..s.count(), 0, 0..mesh.instances as u32);
                draws.calls += 1;
                draws.primitives += s.count() as usize / 3 * mesh.instances;
            }
        }
        draws
    }
}
