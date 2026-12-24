//! Borrow only devices and ground bags encoded this frame. Reuse only text mesh capacity across frames.
use anyhow::Result;
use exa_native_client::controller::Camera;
use exa_native_renderer::{fittings, gpu::Renderer, ground::Ground, Projection};
use exa_native_ui::{
    egui::Context,
    world_text::{DepthSampling, Label, Mesh},
};

#[cfg(test)]
pub(crate) mod tests;

pub(crate) struct Source<'a> {
    renderer: Option<&'a Renderer>,
    ground: &'a Ground,
    projection: Projection,
    sampling: DepthSampling,
}

pub(crate) struct Frame<'a> {
    pub depth: Option<&'a wgpu::TextureView>,
    pub source: Option<Source<'a>>,
    pub mesh: &'a mut Mesh,
}

/// Call before menu or world layout so a skipped callback cannot draw stale readings.
pub(crate) fn begin<'a>(
    mesh: &'a mut Mesh,
    source: Option<&'a Source<'a>>,
) -> impl FnMut(&Context) + 'a {
    mesh.clear();
    move |ctx| {
        if let Some(source) = source {
            source.rebuild(ctx, mesh);
        }
    }
}

impl<'a> Source<'a> {
    pub fn new(
        renderer: Option<&'a Renderer>,
        ground: &'a Ground,
        camera: Camera,
        size: [u32; 2],
        sampling: DepthSampling,
    ) -> Result<Self> {
        Ok(Self {
            renderer,
            ground,
            sampling,
            projection: Projection::new(camera, size)?,
        })
    }

    fn rebuild(&self, ctx: &Context, mesh: &mut Mesh) {
        let devices = self
            .renderer
            .into_iter()
            .flat_map(Renderer::equipment_labels)
            .map(|(_, origin, rows)| (origin.to_array(), rows));
        let bags = self.ground.remains().iter().map(|bag| bag.position);
        rebuild(ctx, mesh, &self.projection, devices, bags, self.sampling);
    }
}

fn rebuild<'a>(
    ctx: &Context,
    mesh: &mut Mesh,
    projection: &Projection,
    devices: impl IntoIterator<Item = ([f32; 3], &'a [fittings::Label])>,
    bags: impl IntoIterator<Item = [f32; 3]>,
    sampling: DepthSampling,
) {
    let rows = devices.into_iter().flat_map(|(origin, rows)| {
        let relative = std::array::from_fn(|i| origin[i] - projection.eye[i]);
        rows.iter().map(move |row| convert(relative, row))
    });
    let relative = bags
        .into_iter()
        .map(|pos| std::array::from_fn(|i| pos[i] - projection.eye[i]));
    mesh.rebuild_sampled(
        ctx,
        projection.clip_from_relative.to_cols_array_2d(),
        rows,
        relative,
        sampling,
    );
}

fn convert(relative: [f32; 3], row: &fittings::Label) -> Label<'_> {
    Label {
        center: std::array::from_fn(|i| relative[i] + row.offset[i]),
        basis: row.basis.to_cols_array_2d(),
        height: row.height,
        max_width: row.max_width,
        color: row.color,
        text: &row.text,
    }
}
