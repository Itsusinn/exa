//! R7 工业部件。只解码随程序内嵌的 Blender 原件，不接受外部路径。
mod decode;
mod schema;
#[cfg(test)]
mod tests;

const SOURCE: &[u8] = include_bytes!("../../godot/assets/industry/chemical_equipment.glb");

// 节点顺序、各表面材质及缺少 UV 的车削件均属于原件约定。
const NODES: [(&str, &[usize]); 15] = [
    ("condenser", &[0, 1, 2]),
    ("dished_head", &[0]),
    ("gauge", &[2, 3, 4]),
    ("heat_exchanger", &[0, 2, 5, 4, 1]),
    ("ladder_metre", &[2, 0]),
    ("open_shell", &[0]),
    ("pipe_joint", &[0]),
    ("pipe_rack", &[2, 0, 6]),
    ("pipe_shaft", &[0]),
    ("plinth", &[2]),
    ("port_flange", &[0, 2]),
    ("pump", &[5, 0, 2]),
    ("reboiler", &[0, 4, 2]),
    ("shell_band", &[2]),
    ("valve", &[6, 0, 4]),
];
const FINISHES: [&str; 7] = [
    "Brushed stainless",
    "Cool process",
    "Cast graphite",
    "Gauge porcelain",
    "Warm process",
    "Marine enamel",
    "Safety brass",
];

#[derive(Debug)]
pub struct Library {
    pub components: Vec<Component>,
    pub materials: Vec<Material>,
}

impl Library {
    /// 宿主加载一次，工作线程可共享 Arc<Library>。
    pub fn load() -> anyhow::Result<Self> {
        decode::read(SOURCE)
    }

    pub fn get(&self, name: &str) -> Option<&Component> {
        self.components.iter().find(|item| item.name == name)
    }

    pub fn materials(&self) -> &[Material] {
        &self.materials
    }
}

#[derive(Debug)]
pub struct Component {
    pub name: String,
    pub parts: Vec<Part>,
}

#[derive(Debug)]
pub struct Part {
    pub material: usize,
    pub vertices: Vec<Vertex>,
    /// glTF 原始逆时针三角形，索引相对于本表面。
    pub indices: Vec<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Debug)]
pub struct Material {
    pub name: String,
    /// 线性 RGBA。
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
}
