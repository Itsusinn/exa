//! Accept only the fields in the bundled Blender export. All nodes are roots with identity transforms.
//! Reject TRS, children, interleaved strides, sparse attributes and textures to prevent misrendering.
use serde::Deserialize;

macro_rules! records {
    ($($name:ident { $($key:ident: $ty:ty),* $(,)? })*) => {$(
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields, rename_all="camelCase")]
        pub(super) struct $name { $(pub $key: $ty),* }
    )*}
}
records! {
    Document {
        asset: Asset, extensions_used: [String;1], scene: usize, scenes: [Scene;1],
        nodes: Vec<Node>, materials: Vec<Finish>, meshes: Vec<Mesh>,
        accessors: Vec<Accessor>, buffer_views: Vec<View>, buffers: [Buffer;1],
    }
    Asset { generator: String, version: String }
    Scene { name: String, nodes: Vec<usize> }
    Node { mesh: usize, name: String }
    Mesh { name: String, primitives: Vec<Primitive> }
    Primitive { attributes: Attributes, indices: usize, material: usize }
    Buffer { byte_length: usize }
    View { buffer: usize, byte_length: usize, byte_offset: usize, target: usize }
    Finish { double_sided: bool, extensions: Extensions, name: String, pbr_metallic_roughness: Pbr }
    Pbr { base_color_factor: [f32;4], metallic_factor: Option<f32>, roughness_factor: f32 }
    Coat { clearcoat_factor: Option<f32>, clearcoat_roughness_factor: f32 }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Extensions {
    #[serde(rename = "KHR_materials_clearcoat")]
    pub coat: Coat,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "UPPERCASE")]
pub(super) struct Attributes {
    pub position: usize,
    pub normal: usize,
    pub texcoord_0: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Accessor {
    pub buffer_view: usize,
    pub component_type: usize,
    pub count: usize,
    #[serde(rename = "type")]
    pub kind: String,
    pub min: Option<[f32; 3]>,
    pub max: Option<[f32; 3]>,
}
