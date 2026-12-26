use super::*;
use serde_json::json;
use std::time::Instant;

#[test]
fn r7_library() {
    fn shared<T: Send + Sync>() {}
    shared::<Library>();
    let start = Instant::now();
    let lib = Library::load().unwrap();
    let elapsed = start.elapsed();
    assert!(lib.get("unknown").is_none());
    assert_eq!(lib.components.len(), 15);
    assert_eq!(lib.materials().len(), 7);
    let mut bytes = size_of::<Library>()
        + lib.components.capacity() * size_of::<Component>()
        + lib.materials.capacity() * size_of::<Material>();
    for (m, (rgb, metal, rough)) in lib.materials().iter().zip([
        ([0.47, 0.55, 0.59], 1., 0.34),
        ([0.045, 0.29, 0.57], 0., 0.38),
        ([0.075, 0.105, 0.12], 0., 0.56),
        ([0.8, 0.83, 0.79], 0., 0.26),
        ([0.68, 0.245, 0.055], 0., 0.38),
        ([0.055, 0.23, 0.24], 0., 0.38),
        ([0.7, 0.49, 0.13], 1., 0.30),
    ]) {
        assert_eq!(
            (&m.base_color[..3], m.metallic, m.roughness),
            (&rgb[..], metal, rough)
        );
        bytes += m.name.capacity();
    }
    // Read R7 view offsets independently and fold each material, length, vertex channel and triangle.
    let expected = [
        2265124814, 2078732867, 3226696512, 1552457676, 1604975855, 3561799562, 3221774603,
        2629610586, 2032739775, 2346554709, 1417196741, 3842968687, 227937428, 1329357105,
        208098278,
    ];
    let mut totals = (0, 0, 0);
    for ((name, _), hash) in NODES.into_iter().zip(expected) {
        let component = lib.get(name).unwrap();
        bytes += component.name.capacity() + component.parts.capacity() * size_of::<Part>();
        let mut h = 2166136261u32;
        let mut add = |x: u32| h = (h ^ x).wrapping_mul(16777619);
        for part in &component.parts {
            totals.0 += 1;
            totals.1 += part.vertices.len();
            totals.2 += part.indices.len();
            bytes += part.vertices.capacity() * size_of::<Vertex>()
                + part.indices.capacity() * size_of::<u32>();
            add(part.material as u32);
            add(part.vertices.len() as u32);
            add(part.indices.len() as u32);
            for v in &part.vertices {
                for x in v.position.into_iter().chain(v.normal).chain(v.uv) {
                    add(x.to_bits());
                }
            }
            for &index in &part.indices {
                add(index);
            }
        }
        assert_eq!(h, hash, "{name}");
    }
    println!("decode={elapsed:?} retained={bytes} bytes parts/vertices/indices={totals:?}");
}

#[test]
fn rejects_truncated_or_corrupt_data() {
    for n in [0, 4, 11, 19, 100, SOURCE.len() - 1] {
        assert!(decode::read(&SOURCE[..n]).is_err());
    }
    let bin = 28 + u32::from_le_bytes(SOURCE[12..16].try_into().unwrap()) as usize;
    for (offset, value) in [
        (0, 0),
        (4, 1),
        (8, 0),
        (8, SOURCE.len() as u32 - 4),
        (12, u32::MAX),
        (16, 0),
        (bin - 8, 8),
        (bin - 4, 0),
        (bin, f32::NAN.to_bits()),
        (bin + 7452, 0),
        (bin + 14904, f32::INFINITY.to_bits()),
        (bin + 19872, u32::MAX),
    ] {
        let mut data = SOURCE.to_vec();
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(decode::read(&data).is_err(), "{offset}");
    }
}

#[test]
fn rejects_unsupported_or_inconsistent_layout() {
    let end = 20 + u32::from_le_bytes(SOURCE[12..16].try_into().unwrap()) as usize;
    let original: serde_json::Value = serde_json::from_slice(&SOURCE[20..end]).unwrap();
    for (path, value) in [
        ("", original.clone()),
        (
            "/nodes/0",
            json!({"name":"condenser","mesh":0,"scale":[2,1,1]}),
        ),
        ("/nodes/0/name", json!("pump")),
        ("/materials/0/name", json!("Safety brass")),
        (
            "/materials/0/pbrMetallicRoughness/roughnessFactor",
            json!(1.5),
        ),
        ("/meshes/0/primitives/0/material", json!(7)),
        ("/meshes/0/primitives/0/attributes/POSITION", json!(129)),
        (
            "/bufferViews/0",
            json!({"byteStride":16,"buffer":0,"byteLength":7452,"byteOffset":0,"target":34962}),
        ),
        ("/bufferViews/1/byteOffset", json!(usize::MAX)),
        ("/accessors/0/count", json!(usize::MAX)),
        ("/accessors/0/min/0", json!(-1)),
        ("/accessors/3/componentType", json!(5125)),
        ("/accessors/2/type", json!("VEC3")),
    ] {
        let mut doc = original.clone();
        *doc.pointer_mut(path).unwrap() = value;
        let mut data = SOURCE[..20].to_vec();
        serde_json::to_writer(&mut data, &doc).unwrap();
        data.resize(data.len().next_multiple_of(4), b' ');
        let len = data.len() as u32 - 20;
        data[12..16].copy_from_slice(&len.to_le_bytes());
        data.extend_from_slice(&SOURCE[end..]);
        let total = data.len() as u32;
        data[8..12].copy_from_slice(&total.to_le_bytes());
        assert_eq!(decode::read(&data).is_ok(), path.is_empty(), "{path}");
    }
}
