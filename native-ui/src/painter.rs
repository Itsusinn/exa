//! egui 的单视口叠加绘制。宿主负责窗口、平台事件、场景绘制和提交。

mod geometry;
mod textures;
mod world;

#[cfg(test)]
mod hardware;
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Result};
use egui::{Context, FullOutput};
use wgpu as w;

use geometry::Geometry;
use textures::Textures;

/// 与一个 egui 上下文、一对设备和队列配套使用。跨帧保留字形和网格缓冲。
pub struct Painter {
    device: w::Device,
    queue: w::Queue,
    layout: w::BindGroupLayout,
    rgba: w::RenderPipeline,
    bgra: w::RenderPipeline,
    textures: Textures,
    geometry: Geometry,
    world: world::World,
    vertices: Option<w::Buffer>,
    indices: Option<w::Buffer>,
}

impl Painter {
    pub fn new(device: &w::Device, queue: &w::Queue) -> Self {
        let layout = device.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("egui"),
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Float { filterable: true },
                        view_dimension: w::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&w::PipelineLayoutDescriptor {
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let shader = device.create_shader_module(w::include_wgsl!("painter/overlay.wgsl"));
        Self {
            device: device.clone(),
            queue: queue.clone(),
            layout,
            rgba: pipeline(
                device,
                &pipeline_layout,
                &shader,
                w::TextureFormat::Rgba8UnormSrgb,
            ),
            bgra: pipeline(
                device,
                &pipeline_layout,
                &shader,
                w::TextureFormat::Bgra8UnormSrgb,
            ),
            textures: Textures::default(),
            geometry: Geometry::default(),
            world: world::World::default(),
            vertices: None,
            indices: None,
        }
    }

    /// 将最终一遍布局的图形叠加到场景的单采样 sRGB 默认视图。
    /// 消费 shapes 和 textures_delta，平台和视口输出留给宿主。
    /// 校验失败会丢弃本帧更新，宿主应报告错误并一起重建上下文和绘制器。
    /// 队列写入随下一次提交执行，宿主须先提交本帧再编码下一帧。
    pub fn paint(
        &mut self,
        context: &Context,
        output: &mut FullOutput,
        encoder: &mut w::CommandEncoder,
        view: &w::TextureView,
    ) -> Result<()> {
        self.encode(context, output, encoder, view, None)
            .map(|_| ())
    }

    /// 先按场景的反向深度绘制本帧读数，再叠加 HUD。传入单采样 Depth32Float 默认视图。
    /// 返回实际编码的字形四边形数，不代表已经提交、呈现或通过深度测试。
    /// 上下文、输出、提交和故障恢复规则与 [Self::paint] 相同。
    pub fn paint_with_world(
        &mut self,
        context: &Context,
        output: &mut FullOutput,
        encoder: &mut w::CommandEncoder,
        color: &w::TextureView,
        depth: &w::TextureView,
        mesh: &crate::world_text::Mesh,
    ) -> Result<usize> {
        self.encode(context, output, encoder, color, Some((depth, mesh)))
    }

    fn encode(
        &mut self,
        context: &Context,
        output: &mut FullOutput,
        encoder: &mut w::CommandEncoder,
        view: &w::TextureView,
        world: Option<(&w::TextureView, &crate::world_text::Mesh)>,
    ) -> Result<usize> {
        let result = self.encode_frame(context, output, encoder, view, world);
        // egui 会在调试模式检查未处理的增量。失败帧也要显式丢弃。
        output.textures_delta.clear();
        output.shapes.clear();
        result
    }

    fn encode_frame(
        &mut self,
        context: &Context,
        output: &mut FullOutput,
        encoder: &mut w::CommandEncoder,
        view: &w::TextureView,
        world: Option<(&w::TextureView, &crate::world_text::Mesh)>,
    ) -> Result<usize> {
        let target = view.texture();
        ensure!(
            target.sample_count() == 1
                && target.mip_level_count() == 1
                && target.depth_or_array_layers() == 1
                && target.dimension() == w::TextureDimension::D2
                && target.usage().contains(w::TextureUsages::RENDER_ATTACHMENT),
            "界面需要单层单采样的二维颜色目标"
        );
        let pipeline = match target.format() {
            w::TextureFormat::Rgba8UnormSrgb => &self.rgba,
            w::TextureFormat::Bgra8UnormSrgb => &self.bgra,
            other => bail!("不支持的界面目标格式 {other:?}"),
        };
        let limits = self.device.limits();
        let delta = &mut output.textures_delta;
        textures::validate(delta, limits.max_texture_dimension_2d as usize, |id| {
            self.textures.get(&id).map(textures::Texture::size)
        })?;
        if let Some((depth, mesh)) = world {
            mesh.check(target, depth, &self.textures, delta, limits.max_buffer_size)?;
        }
        let scale = output.pixels_per_point;
        ensure!(scale.is_finite() && scale > 0.0, "界面缩放无效");
        let primitives = if output.shapes.is_empty() {
            Vec::new()
        } else {
            context.tessellate(std::mem::take(&mut output.shapes), scale)
        };
        self.geometry.prepare(
            primitives,
            [target.width(), target.height()],
            scale,
            limits.max_buffer_size,
            |id| self.textures.contains_key(&id) || delta.set.contains_key(&id),
        )?;
        textures::upload(
            &self.device,
            &self.queue,
            &self.layout,
            &mut self.textures,
            delta,
        );
        let glyphs = world.map_or(0, |(depth, mesh)| {
            self.world.draw(
                world::Resources {
                    device: &self.device,
                    queue: &self.queue,
                    layout: &self.layout,
                    textures: &self.textures,
                },
                encoder,
                view,
                depth,
                mesh,
            )
        });
        if !self.geometry.draws.is_empty() {
            let vertices = write_buffer(
                &self.device,
                &self.queue,
                &mut self.vertices,
                w::BufferUsages::VERTEX,
                bytemuck::cast_slice(&self.geometry.vertices),
            );
            let indices = write_buffer(
                &self.device,
                &self.queue,
                &mut self.indices,
                w::BufferUsages::INDEX,
                bytemuck::cast_slice(&self.geometry.indices),
            );
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Load,
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), w::IndexFormat::Uint32);
            for draw in &self.geometry.draws {
                let [x, y, width, height] = draw.clip;
                pass.set_scissor_rect(x, y, width, height);
                pass.set_bind_group(0, &self.textures[&draw.texture].group, &[]);
                pass.draw_indexed(draw.indices.clone(), draw.base, 0..1);
            }
        }
        // 此时编码器已持有所需资源，即使最后一次绘制与释放发生在同一帧也安全。
        for id in &delta.free {
            self.textures.remove(id);
        }
        Ok(glyphs)
    }
}

fn write_buffer<'a>(
    device: &w::Device,
    queue: &w::Queue,
    slot: &'a mut Option<w::Buffer>,
    usage: w::BufferUsages,
    bytes: &[u8],
) -> &'a w::Buffer {
    let len = bytes.len() as u64;
    if slot.as_ref().is_none_or(|buffer| buffer.size() < len) {
        *slot = Some(device.create_buffer(&w::BufferDescriptor {
            label: Some("egui"),
            size: len.next_power_of_two().min(device.limits().max_buffer_size),
            usage: usage | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
    }
    let buffer = slot.as_ref().expect("已分配界面缓冲");
    queue.write_buffer(buffer, 0, bytes);
    buffer
}

fn pipeline(
    device: &w::Device,
    layout: &w::PipelineLayout,
    shader: &w::ShaderModule,
    format: w::TextureFormat,
) -> w::RenderPipeline {
    device.create_render_pipeline(&w::RenderPipelineDescriptor {
        label: Some("egui"),
        layout: Some(layout),
        vertex: w::VertexState {
            module: shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[Some(w::VertexBufferLayout {
                array_stride: size_of::<egui::epaint::Vertex>() as u64,
                step_mode: w::VertexStepMode::Vertex,
                attributes: &w::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4],
            })],
        },
        fragment: Some(w::FragmentState {
            module: shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(w::ColorTargetState {
                format,
                blend: Some(w::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: w::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
