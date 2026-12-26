use super::{schema::*, Component, Library, Material, Part, Vertex, FINISHES, NODES};
use anyhow::{ensure, Context, Result};
use glam::Vec3;
use gltf::{
    accessor::{util::ItemIter, Item},
    binary::Glb,
};

pub(super) fn read(input: &[u8]) -> Result<Library> {
    // Check before Glb::from_slice subtracts the header size from the declared length.
    ensure!(
        (28..=1024 * 1024).contains(&input.len())
            && input[8..12] == (input.len() as u32).to_le_bytes(),
        "expected a complete GLB 2 industrial model"
    );
    let glb = Glb::from_slice(input)?;
    let bin = glb
        .bin
        .as_deref()
        .context("missing industrial model buffer")?;
    // Exactly two aligned chunks, including their headers and the GLB header.
    ensure!(
        glb.json.len() <= 32768
            && glb.json.len().is_multiple_of(4)
            && bin.len().is_multiple_of(4)
            && 28 + glb.json.len() + bin.len() == input.len()
    );
    let doc: Document =
        serde_json::from_slice(&glb.json).context("unsupported industrial model layout")?;
    ensure!(
        doc.asset.version == "2.0"
            && !doc.asset.generator.is_empty()
            && doc.extensions_used == ["KHR_materials_clearcoat"]
    );
    ensure!(
        doc.scene == 0
            && doc.scenes[0].name == "Chemical Equipment Library"
            && doc.scenes[0].nodes.iter().copied().eq(0..NODES.len())
    );
    ensure!(
        doc.buffers[0].byte_length == bin.len()
            && doc.buffer_views.len() == 129
            && doc.accessors.len() == 129
    );
    ensure!(
        doc.materials.len() == FINISHES.len()
            && doc.nodes.len() == NODES.len()
            && doc.meshes.len() == NODES.len()
    );
    let mut materials = Vec::with_capacity(FINISHES.len());
    for (finish, name) in doc.materials.into_iter().zip(FINISHES) {
        let p = finish.pbr_metallic_roughness;
        let coat = finish.extensions.coat;
        let metallic = p.metallic_factor.unwrap_or(1.);
        ensure!(finish.name == name && finish.double_sided && p.base_color_factor[3] == 1.);
        for value in p.base_color_factor.into_iter().chain([
            metallic,
            p.roughness_factor,
            coat.clearcoat_factor.unwrap_or(0.),
            coat.clearcoat_roughness_factor,
        ]) {
            ensure!(
                (0.0..=1.0).contains(&value),
                "material {name} parameters out of range"
            );
        }
        materials.push(Material {
            name: finish.name,
            base_color: p.base_color_factor,
            metallic,
            roughness: p.roughness_factor,
        });
    }
    let mut streams = Streams {
        views: &doc.buffer_views,
        accessors: &doc.accessors,
        bin,
        next: 0,
        offset: 0,
    };
    let mut components = Vec::with_capacity(NODES.len());
    for (i, (node, mesh)) in doc.nodes.into_iter().zip(doc.meshes).enumerate() {
        let (name, slots) = NODES[i];
        ensure!(
            node.mesh == i
                && node.name == name
                && !mesh.name.is_empty()
                && mesh.primitives.len() == slots.len()
        );
        let uv = !matches!(name, "dished_head" | "open_shell" | "shell_band");
        let mut parts = Vec::with_capacity(slots.len());
        for (primitive, &material) in mesh.primitives.into_iter().zip(slots) {
            ensure!(
                primitive.material == material && primitive.attributes.texcoord_0.is_some() == uv
            );
            parts.push(
                streams
                    .part(primitive)
                    .with_context(|| format!("part {name} material {material}"))?,
            );
        }
        components.push(Component {
            name: node.name,
            parts,
        });
    }
    ensure!(streams.next == streams.views.len() && streams.offset == bin.len());
    Ok(Library {
        materials,
        components,
    })
}

// Primitives are tightly packed in order. Validate each slice before allocating output and read it once.
struct Streams<'a> {
    views: &'a [View],
    accessors: &'a [Accessor],
    bin: &'a [u8],
    next: usize,
    offset: usize,
}

impl<'a> Streams<'a> {
    fn take<T: Item>(&mut self, id: usize, kind: &str) -> Result<ItemIter<'a, T>> {
        let width = size_of::<T>();
        let a = self.accessors.get(id).context("accessor out of bounds")?;
        let v = self.views.get(id).context("buffer view out of bounds")?;
        let (ty, target) = if kind == "SCALAR" {
            (5123, 34963)
        } else {
            (5126, 34962)
        };
        ensure!(
            id == self.next
                && a.buffer_view == id
                && a.kind == kind
                && a.component_type == ty
                && a.count > 0
        );
        ensure!(
            v.buffer == 0
                && v.target == target
                && v.byte_offset == self.offset
                && v.byte_offset.is_multiple_of(4)
        );
        ensure!(a.count.checked_mul(width) == Some(v.byte_length));
        let end = self
            .offset
            .checked_add(v.byte_length)
            .context("buffer length overflow")?;
        let data = self.bin.get(self.offset..end).context("truncated buffer")?;
        self.offset = end;
        self.next += 1;
        Ok(ItemIter::new(data, width))
    }

    fn part(&mut self, p: Primitive) -> Result<Part> {
        let a = p.attributes;
        let positions = self.take::<[f32; 3]>(a.position, "VEC3")?;
        let normals = self.take::<[f32; 3]>(a.normal, "VEC3")?;
        let mut coords = a
            .texcoord_0
            .map(|id| self.take::<[f32; 2]>(id, "VEC2"))
            .transpose()?;
        let triangles = self.take::<u16>(p.indices, "SCALAR")?;
        let count = positions.len();
        ensure!(
            normals.len() == count
                && coords.as_ref().is_none_or(|data| data.len() == count)
                && triangles.len().is_multiple_of(3)
        );
        let mut vertices = Vec::with_capacity(count);
        let mut min = Vec3::INFINITY;
        let mut max = Vec3::NEG_INFINITY;
        for (position, normal) in positions.zip(normals) {
            let uv = coords.as_mut().and_then(Iterator::next).unwrap_or_default();
            let point = Vec3::from_array(position);
            ensure!(
                point.is_finite()
                    && Vec3::from_array(normal).is_normalized()
                    && uv.iter().all(|v| v.is_finite())
            );
            min = min.min(point);
            max = max.max(point);
            vertices.push(Vertex {
                position,
                normal,
                uv,
            });
        }
        let bounds = &self.accessors[a.position];
        ensure!(
            bounds.min == Some(min.to_array()) && bounds.max == Some(max.to_array()),
            "position bounds mismatch"
        );
        let mut indices = Vec::with_capacity(triangles.len());
        for index in triangles {
            ensure!(usize::from(index) < count, "triangle index out of bounds");
            indices.push(u32::from(index));
        }
        Ok(Part {
            material: p.material,
            vertices,
            indices,
        })
    }
}
