use anyhow::{ensure, Context, Result};
use exa_render_scene::{Frame, Key, Material, Package, Resource};
use serde_json::{json, Value};
use std::{
    sync::{mpsc, Arc},
    time::Duration,
};
use wgpu::{self as w, BufferUsages as B};

pub const COLOR: w::TextureFormat = w::TextureFormat::Rgba8UnormSrgb;
pub const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;

pub struct Gpu {
    pub device: w::Device,
    pub queue: w::Queue,
    pub info: Value,
    errors: mpsc::Receiver<String>,
}

impl Gpu {
    pub async fn open() -> Result<Self> {
        let instance = w::Instance::new(w::InstanceDescriptor {
            backends: w::Backends::VULKAN,
            ..w::InstanceDescriptor::new_without_display_handle()
        });
        let adapters = instance.enumerate_adapters(w::Backends::VULKAN).await;
        let adapter = adapters
            .iter()
            .find(|a| {
                let i = a.get_info();
                i.backend == w::Backend::Vulkan
                    && i.device_type == w::DeviceType::DiscreteGpu
                    && i.vendor == 0x1002
                    && i.name.contains("RX 7900 XTX")
            })
            .context("required Vulkan RX 7900 XTX unavailable, no fallback")?;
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
        let info = json!({"adapter":i.name, "backend":format!("{:?}",i.backend),
            "driver":i.driver,"driver_info":i.driver_info,"pci":i.device_pci_bus_id,
            "adapter_limits":format!("{:?}",adapter.limits()),"device_limits":format!("{:?}",device.limits()),
            "color":format!("{COLOR:?}"),"depth":format!("{DEPTH:?}"),"reverse_z":true,
            "samples":1,"scale":1,"vsync":null,"max_fps":null,"presentation":false});
        Ok(Self {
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

    fn buffer(&self, data: &[u8], usage: B) -> Result<w::Buffer> {
        let size = data.len() as u64;
        let buffer = self.device.create_buffer(&w::BufferDescriptor {
            label: None,
            size,
            usage: usage | B::COPY_DST,
            mapped_at_creation: false,
        });
        ensure!(size > 0 && buffer.size() == size && buffer.usage().contains(usage));
        self.queue.write_buffer(&buffer, 0, data);
        Ok(buffer)
    }
}

struct Surface {
    vertices: Vec<w::Buffer>,
    indices: w::Buffer,
}

impl Surface {
    fn count(&self) -> u32 {
        (self.indices.size() / 4) as u32
    }
}

pub struct Mesh<'a> {
    pub id: usize,
    pub resource: &'a Resource,
    surfaces: Vec<Surface>,
    pub instances: usize,
}

impl<'a> Mesh<'a> {
    pub fn upload(gpu: &Gpu, package: &'a Package, id: usize) -> Result<Self> {
        let manifest = package.manifest();
        let resource = &manifest.resources[id];
        let mut surfaces = Vec::new();
        let mut instances = 0;
        for &sid in &resource.surfaces {
            let p = package.planes(sid).context("missing geometry")?;
            let s = &manifest.surfaces[sid];
            let mut vertices = vec![
                gpu.buffer(p.positions, B::VERTEX)?,
                gpu.buffer(p.normals, B::VERTEX)?,
                gpu.buffer(p.uv, B::VERTEX)?,
            ];
            if let (Key::Gallery { translations, .. }, Material::Industrial { albedo_linear, .. }) =
                (&resource.key, &s.material)
            {
                let data = translations.map(|[x, y, z]| {
                    let [r, g, b, a] = *albedo_linear;
                    [x, y, z, r, g, b, a]
                });
                let buffer = gpu.buffer(bytemuck::cast_slice(&data), B::VERTEX)?;
                instances = buffer.size() as usize / 28;
                ensure!(instances == translations.len());
                vertices.push(buffer);
            } else {
                vertices.push(gpu.buffer(p.colors, B::VERTEX)?);
                vertices.push(gpu.buffer(p.uv2, B::VERTEX)?);
                instances = 1;
            }
            let indices = gpu.buffer(p.indices, B::INDEX)?;
            ensure!(
                indices.size() == (s.indices * 4) as u64
                    && vertices[0].size() == (s.vertices * 12) as u64
            );
            surfaces.push(Surface { vertices, indices });
        }
        gpu.check()?;
        let mesh = Self {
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
            count += s.vertices.len() + 1;
            bytes += s.indices.size() + s.vertices.iter().map(w::Buffer::size).sum::<u64>();
        }
        (count, bytes)
    }
}

pub struct Renderer {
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
            entry_point: Some("shade"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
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
    pub fn new(gpu: &Gpu, format: w::TextureFormat) -> Result<Self> {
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
        let layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&camera_layout)],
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
        let terrain = pipeline(device, &layout, &shader, false, format);
        let gallery = pipeline(device, &layout, &shader, true, format);
        gpu.check()?;
        Ok(Self {
            terrain,
            gallery,
            uniform,
            camera,
        })
    }

    pub fn publish_camera(&self, gpu: &Gpu, package: &Package, f: &Frame) {
        let m = package.manifest();
        let matrix =
            exa_render_wgpu::camera(f.eye, f.yaw, f.pitch, f.fov_y_deg, m.clip, m.viewport);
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
        selected: &[&Mesh<'_>],
    ) -> Draws {
        let linear = |c: f64| ((c / 255. + 0.055) / 1.055).powf(2.4);
        let background = w::Color {
            r: linear(151.),
            g: linear(185.),
            b: linear(208.),
            a: 1.,
        };
        let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
            color_attachments: &[Some(w::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(background),
                    store: w::StoreOp::Store,
                },
            })],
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
            draws.ids.push(mesh.id);
            draws.objects += mesh.instances;
            for s in &mesh.surfaces {
                for (i, buffer) in s.vertices.iter().enumerate() {
                    pass.set_vertex_buffer(i as u32, buffer.slice(..));
                }
                pass.set_index_buffer(s.indices.slice(..), w::IndexFormat::Uint32);
                pass.draw_indexed(0..s.count(), 0, 0..mesh.instances as u32);
                draws.calls += 1;
                draws.primitives += s.count() as usize / 3 * mesh.instances;
            }
        }
        draws
    }
}
