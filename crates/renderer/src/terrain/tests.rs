use super::*;
use exa_client_runtime::terrain::Network;
use exa_client_session::{mesh::Mesh, presentation::near::terrain_surfaces, session::Model};
use exa_protocol::{AIR, STONE, WATER};

#[cfg(feature = "gpu")]
impl Terrain<wgpu::Buffer> {
    pub(crate) fn install_test_section(
        &mut self,
        device: &wgpu::Device,
        origin: [i32; 3],
        data: &Geometry,
    ) -> Result<()> {
        use wgpu::util::DeviceExt;
        let packet = Packet::upload(data, |v| {
            Ok(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("isolated terrain fixture"),
                    contents: bytemuck::cast_slice(v),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
            )
        })?;
        let key = Ticket::Near {
            origin,
            network: Network {
                session: 1,
                epoch: 1,
            },
            serial: self.resident.len() as u64 + 1,
        };
        self.resident.insert(key, packet);
        self.visible.push((key, false));
        Ok(())
    }
}

fn ticket(serial: u64) -> Ticket {
    Ticket::Near {
        origin: [-16, 0, -16],
        network: Network {
            session: 1,
            epoch: 2,
        },
        serial,
    }
}

fn geometry() -> Geometry {
    let mut m = Model::default();
    let origin = [-16, 0, -16];
    assert!(m.terrain.apply_chunk(origin, &[AIR; 4096]));
    m.terrain.set([-2, 4, -2], WATER);
    m.terrain.set([-2, 3, -2], STONE);
    let (solid, water, _) = terrain_surfaces(&m, origin);
    Geometry::Near {
        solid,
        water,
        anchors: vec![("grass", vec![[-2., 4., -2.]])],
    }
}

#[test]
fn one_write_preserves_real_faces_tags_and_water() {
    let mut g = geometry();
    let Geometry::Near { solid, .. } = &mut g else {
        unreachable!()
    };
    solid.faces[0].face_occlusion = 0b11_10_01_00;
    let mut reference = Mesh::default();
    solid.faces[0].append_to(&mut reference);
    let mut calls = 0;
    let packet = Packet::upload(&g, |data| {
        calls += 1;
        Ok(data.to_vec())
    })
    .unwrap();
    assert_eq!((calls, packet.split, packet.count), (1, 36, 66));
    assert_eq!(packet.bounds.min.to_array(), [-2., 3., -2.]);
    assert_eq!(packet.bounds.max.to_array(), [-1., 5., -1.]);
    let data = packet.buffer.unwrap();
    for (v, p) in reference.vertices.iter().zip(&data) {
        assert_eq!(p[..3], v.position.map(f32::to_bits));
        assert_eq!(p[3..6], v.normal.map(f32::to_bits));
        assert_eq!(p[6..9], v.color.map(f32::to_bits));
        assert_eq!(p[9..11], v.uv.map(f32::to_bits));
        assert_eq!(p[11], v.occlusion.to_bits());
        assert_eq!(p[12], 2);
        assert_eq!(p[13].to_le_bytes(), [STONE, 228, v.bevel_mask, 0]);
    }
    assert!(data[36..].iter().all(|p| p[13] as u8 == 255));
}

#[test]
fn far_material_survives_recoloring_and_pattern_changes_without_rescaling() {
    let Geometry::Near { mut water, .. } = geometry() else {
        unreachable!()
    };
    let old = water.vertices[0].color;
    let water_color = [0.7_f32, 0.2, 0.1];
    for v in &mut water.vertices {
        v.position[0] -= 4094.;
        v.color = water_color;
        v.pattern = 9;
    }
    let mut solid = Mesh::default();
    solid.block_face([-4096., 0., 0.], [32.; 3], 3, old, 0);
    solid.block_face([-4096., 0., 0.], [32.; 3], 0, [0.5; 3], 2);
    let g = Geometry::Far {
        mesh: exa_client_session::mesh::TerrainMesh { solid, water },
        effective_stride: 32,
    };
    let p = Packet::upload(&g, |data| Ok(data.to_vec())).unwrap();
    assert_eq!(p.bounds.min.x, -4096.);
    assert_eq!(p.bounds.max.x, -4064.);
    assert_eq!((p.split, p.count), (12, 42));
    let vertices = p.buffer.unwrap();
    assert!(vertices[..6]
        .iter()
        .all(|v| v[12] == 0 && v[6..9] == old.map(f32::to_bits)));
    assert!(vertices[6..12].iter().all(|v| v[12] == 2));
    assert!(vertices[12..]
        .iter()
        .all(|v| v[12] == 9 && v[6..9] == water_color.map(f32::to_bits)));
}

#[test]
fn hidden_fallback_and_anchor_refresh_do_not_reupload() -> Result<()> {
    let mut cache = Terrain::default();
    let t = ticket(1);
    let mut batch = BTreeMap::new();
    let anchor = Geometry::Anchors(vec![("fern", vec![[-1., 5., -1.]])]);
    assert!(cache.prepare(t, &anchor, &mut batch, |_| panic!()).is_err());
    cache.prepare(t, &geometry(), &mut batch, |_| Ok(42))?;
    let mut changes = Changes::default();
    changes.installed.push(t);
    cache.publish(&changes, batch, [])?;
    assert_eq!(cache.residents(), 1);
    assert_eq!(cache.surfaces().count(), 0);
    assert_eq!(cache.anchors().count(), 0);

    let mut batch = BTreeMap::new();
    cache.prepare(t, &anchor, &mut batch, |_| panic!())?;
    cache.publish(&Changes::default(), batch, [(t, 66, true)])?;
    assert_eq!(cache.anchors().next().unwrap().1[0].0, "fern");
    assert_eq!(cache.anchor_sources().next().unwrap().1, 1);
    cache.prepare(t, &anchor, &mut BTreeMap::new(), |_| panic!())?;
    assert_eq!(cache.anchor_sources().next().unwrap().1, 1);
    let mut changes = Changes::default();
    changes.unloaded.insert(t);
    cache.publish(&changes, BTreeMap::new(), [(t, 66, false)])?;
    assert_eq!(cache.anchors().count(), 0);
    assert_eq!(*cache.surfaces().next().unwrap().buffer, 42);
    changes.released.insert(t);
    cache.publish(&changes, BTreeMap::new(), [])?;
    assert_eq!(cache.residents(), 0);
    Ok(())
}

#[test]
fn edit_failure_retag_and_empty_replacement() -> Result<()> {
    let mut cache = Terrain::default();
    let [old, edit, stale, new] = [1, 2, 3, 4].map(ticket);
    let mut batch = BTreeMap::new();
    let mut changes = Changes::default();
    cache.prepare(old, &geometry(), &mut batch, |_| Ok(1))?;
    changes.installed.push(old);
    cache.publish(&changes, batch, [(old, 66, true)])?;

    let mut batch = BTreeMap::new();
    let failed = cache.prepare(edit, &geometry(), &mut batch, |_| {
        anyhow::bail!("upload failed")
    });
    assert!(failed.is_err() && batch.is_empty());
    cache.prepare(stale, &geometry(), &mut batch, |_| Ok(2))?;
    let mut changes = Changes::default();
    changes.cancelled.insert(edit);
    changes.retagged.insert(stale, new);
    cache.publish(&changes, batch, [(old, 66, false)])?;
    assert_eq!(cache.residents(), 1);
    assert_eq!(*cache.surfaces().next().unwrap().buffer, 1);
    assert!(!cache.resident.contains_key(&new));

    let mut batch = BTreeMap::new();
    let empty = Geometry::Near {
        solid: Default::default(),
        water: Mesh::default(),
        anchors: Vec::new(),
    };
    cache.prepare(new, &empty, &mut batch, |_| panic!())?;
    let mut changes = Changes::default();
    changes.installed.push(new);
    changes.released.insert(old);
    cache.publish(&changes, batch, [(new, 0, true)])?;
    assert_eq!(cache.residents(), 1);
    assert!(cache.resident.contains_key(&new));
    assert_eq!(cache.surfaces().count(), 0);
    assert_eq!(cache.anchors().count(), 0);
    assert!(cache.publish(&changes, BTreeMap::new(), []).is_err());
    Ok(())
}
