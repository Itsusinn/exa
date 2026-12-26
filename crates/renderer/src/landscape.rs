//! Menu valley. The host supplies a device and single-sample sRGB target and handles faults, submission and presentation.
use anyhow::{ensure, Result};
use glam::camera::rh::{proj::directx, view::look_at_mat4};
use glam::{vec3, Mat4, Vec3};
use mesh::{paint, Mesh};
use pipeline::{attachment, Pass};
use wgpu::{self as w, util::DeviceExt};

mod mesh;
mod pipeline;
mod valley;
mod works;

#[cfg(test)]
mod tests;

const SAMPLES: u32 = 4;
const SHADOW: u32 = 2048;
const DEPTH: w::TextureFormat = w::TextureFormat::Depth32Float;
const EYE: Vec3 = vec3(0., 6.5, 16.);

struct Scene {
    mesh: Mesh,
    solid: u32,
    sky: u32,
    #[cfg(test)]
    starts: [u32; 5],
}

fn scene() -> Scene {
    let mut mesh = Mesh::default();
    valley::hills(&mut mesh);
    #[cfg(test)]
    let shore = mesh.0.len() as u32;
    valley::shores(&mut mesh);
    works::foundation(&mut mesh);
    #[cfg(test)]
    let tower = mesh.0.len() as u32;
    works::vessel(&mut mesh, 5.5, true);
    #[cfg(test)]
    let left = mesh.0.len() as u32;
    works::vessel(&mut mesh, 2.5, false);
    #[cfg(test)]
    let right = mesh.0.len() as u32;
    works::vessel(&mut mesh, 9., false);
    let solid = mesh.0.len() as u32;
    mesh.block(Vec3::ZERO, Vec3::splat(240.), paint(0xffffff, 9));
    let sky = mesh.0.len() as u32;
    mesh.block(vec3(0., -0.1, 0.), vec3(52., 0.2, 36.), paint(0x307987, 8));
    Scene {
        mesh,
        solid,
        sky,
        #[cfg(test)]
        starts: [shore, tower, left, right, solid],
    }
}

fn camera([width, height]: [u32; 2], seconds: f32, motion: bool) -> Result<[f32; 36]> {
    ensure!(
        width > 0 && height > 0 && seconds.is_finite(),
        "invalid valley viewport or clock"
    );
    let aspect = width as f32 / height as f32;
    // For narrow windows, back up and offset the frustum to keep the tower on the right without squeezing tanks.
    let half_height = 25_f32.to_radians().tan() * (1.1 / aspect).max(1.);
    let mut projection = directx::perspective(half_height.atan() * 2., aspect, 0.15, 300.);
    projection.z_axis.x = ((1.6 - aspect) * 0.38).clamp(0., 0.2);
    let view = Mat4::from_rotation_x(6_f32.to_radians()) * Mat4::from_translation(-EYE);
    let center = vec3(2., 3., -1.);
    let sun = vec3(-0.808, 0.438, 0.394).normalize();
    let light = directx::orthographic(-18., 18., -18., 18., 1., 80.)
        * look_at_mat4(center + sun * 40., center, Vec3::Y);
    let mut data = [0.; 36];
    data[..16].copy_from_slice(&(projection * view).to_cols_array());
    data[16..32].copy_from_slice(&light.to_cols_array());
    data[32..35].copy_from_slice(&EYE.to_array());
    data[35] = if motion { seconds } else { 0. };
    Ok(data)
}

struct Targets {
    size: [u32; 2],
    color: w::TextureView,
    depth: w::TextureView,
    mirror: w::TextureView,
    mirror_depth: w::TextureView,
    bindings: w::BindGroup,
}

/// Rebuild with the device or surface format. Encode one valley instant per submission.
pub struct Landscape {
    device: w::Device,
    queue: w::Queue,
    format: w::TextureFormat,
    vertices: w::Buffer,
    counts: [u32; 3],
    uniform: w::Buffer,
    shadow: w::TextureView,
    light: Pass,
    reflection: Pass,
    main: w::RenderPipeline,
    targets: Option<Targets>,
}

impl Landscape {
    pub fn new(device: &w::Device, queue: &w::Queue, format: w::TextureFormat) -> Result<Self> {
        ensure!(
            matches!(
                format,
                w::TextureFormat::Rgba8UnormSrgb | w::TextureFormat::Bgra8UnormSrgb
            ),
            "valley requires an RGBA8 or BGRA8 sRGB target"
        );
        let scene = scene();
        let bytes = bytemuck::cast_slice(&scene.mesh.0);
        ensure!(
            bytes.len() as u64 <= device.limits().max_buffer_size,
            "valley exceeds device buffer limit"
        );
        let vertices = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("static valley mesh"),
            contents: bytes,
            usage: w::BufferUsages::VERTEX,
        });
        let uniform = device.create_buffer(&w::BufferDescriptor {
            label: Some("valley camera and sunlight"),
            size: 144,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(w::include_wgsl!("landscape/river.wgsl"));
        let shadow = attachment(device, [SHADOW; 2], DEPTH, 1, true);
        let light = Pass::new(device, &shader, &uniform, format, None);
        let reflection = Pass::new(device, &shader, &uniform, format, Some(&shadow));
        let main = pipeline::build(device, &shader, format, "camera", Some("lit"), SAMPLES);
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            format,
            vertices,
            counts: [scene.solid, scene.sky, scene.mesh.0.len() as u32],
            uniform,
            shadow,
            light,
            reflection,
            main,
            targets: None,
        })
    }

    fn resize(&self, size: [u32; 2]) -> Targets {
        let d = &self.device;
        let half = size.map(|v| v.div_ceil(2));
        let mirror = attachment(d, half, self.format, 1, true);
        Targets {
            size,
            color: attachment(d, size, self.format, SAMPLES, false),
            depth: attachment(d, size, DEPTH, SAMPLES, false),
            mirror_depth: attachment(d, half, DEPTH, 1, false),
            bindings: pipeline::bindings(
                d,
                &self.main,
                &self.uniform,
                Some(&self.shadow),
                Some(&mirror),
            ),
            mirror,
        }
    }

    /// Resize only attachments and their bindings. Freeze at time zero when animation is off.
    pub fn encode(
        &mut self,
        encoder: &mut w::CommandEncoder,
        view: &w::TextureView,
        size: [u32; 2],
        seconds: f32,
        motion: bool,
    ) -> Result<()> {
        let data = camera(size, seconds, motion)?;
        ensure!(
            size.into_iter().max().unwrap() <= self.device.limits().max_texture_dimension_2d,
            "valley dimensions exceed device limits"
        );
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.targets = Some(self.resize(size));
        }
        let t = self.targets.as_ref().unwrap();
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::cast_slice(&data));
        let [solid, sky, all] = self.counts;
        let mut draw = |pipeline: &w::RenderPipeline,
                        bindings: &w::BindGroup,
                        depth: &w::TextureView,
                        color: Option<&w::TextureView>,
                        resolve: Option<&w::TextureView>,
                        count| {
            let targets = [color.map(|view| w::RenderPassColorAttachment {
                view,
                resolve_target: resolve,
                depth_slice: None,
                ops: w::Operations {
                    load: w::LoadOp::Clear(w::Color::BLACK),
                    store: if resolve.is_some() {
                        w::StoreOp::Discard
                    } else {
                        w::StoreOp::Store
                    },
                },
            })];
            let mut pass = encoder.begin_render_pass(&w::RenderPassDescriptor {
                color_attachments: if color.is_some() { &targets } else { &[] },
                depth_stencil_attachment: Some(w::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(w::Operations {
                        load: w::LoadOp::Clear(1.),
                        store: if color.is_none() {
                            w::StoreOp::Store
                        } else {
                            w::StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.draw(0..count, 0..1);
        };
        draw(
            &self.light.pipeline,
            &self.light.bindings,
            &self.shadow,
            None,
            None,
            solid,
        );
        draw(
            &self.reflection.pipeline,
            &self.reflection.bindings,
            &t.mirror_depth,
            Some(&t.mirror),
            None,
            sky,
        );
        draw(
            &self.main,
            &t.bindings,
            &t.depth,
            Some(&t.color),
            Some(view),
            all,
        );
        Ok(())
    }
}
