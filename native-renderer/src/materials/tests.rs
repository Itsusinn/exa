use super::*;
use std::time::Instant;

#[test]
fn rejects_corrupt_oversize_wrong_shape_and_gray_color() {
    let src = &LAYERS[0][0];
    assert!(decode(&[0xff, 0xd8, 0xff, 0xd9], false).is_err());
    assert!(decode(&src.bytes[..src.bytes.len() / 2], false).is_err());
    assert!(decode(&vec![0; 2 * 1024 * 1024 + 1], false)
        .unwrap_err()
        .to_string()
        .contains("2 MiB"));
    let mut bytes = src.bytes.to_vec();
    let frame = bytes.windows(2).position(|p| p == [0xff, 0xc0]).unwrap();
    for offset in [5, 7] {
        bytes.copy_from_slice(src.bytes);
        bytes[frame + offset] = 8;
        let err = decode(&bytes, false).unwrap_err();
        assert!(err.to_string().contains("2048"), "{err}");
    }
    let bark = &LAYERS[3][2];
    let err = bark.decode(false).unwrap_err();
    assert!(err.to_string().contains(bark.name));
    assert!(format!("{err:#}").contains("L8"));
}

#[test]
fn color_mips_average_linear_light_and_keep_row_order() {
    let srgb = mip::Srgb::new();
    let mut rgb = Vec::new();
    for y in 0..4 {
        for x in 0..4 {
            rgb.extend_from_slice(&[if x % 2 == 0 { 0 } else { 255 }, y / 2 * 200, x / 2 * 8]);
        }
    }
    let levels = mip::chain(opaque(&rgb), 4, |block| srgb.average(block));
    assert_eq!(levels[0][..4], [0, 0, 0, 255]);
    assert_eq!(
        levels[1],
        [188, 0, 0, 255, 188, 0, 8, 255, 188, 200, 0, 255, 188, 200, 8, 255]
    );
    assert_eq!(levels[2], [188, 146, 4, 255]);
    for c in 0..=255 {
        let p = [c; 4];
        assert_eq!(srgb.average([&p; 4]), [c, c, c, 255]);
    }
}

#[test]
fn normal_and_roughness_share_rows_but_filter_independently() {
    let rgb = [255, 128, 128, 128, 255, 128, 128, 255, 128, 255, 128, 128];
    let packed = pack(&rgb, &[0, 80, 120, 200]);
    assert_eq!(
        packed,
        pack(&rgb, &[0, 1, 1, 80, 2, 2, 120, 3, 3, 200, 4, 4])
    );
    assert_eq!(&packed[8..12], &[128, 255, 128, 120]);
    let levels = mip::chain(packed, 2, mip::surface);
    assert_eq!(levels[1], [218, 218, 128, 100]);
    let a = [0, 127, 127, 255];
    let b = [255, 128, 128, 0];
    assert_eq!(mip::surface([&a, &b, &a, &b]), [128, 128, 255, 128]);
    assert_eq!(mip::normal(0.5, -0.5, 0.5, 32), [128, 128, 255, 32]);
}

#[test]
fn embedded_files_follow_manifest_and_shader_order() {
    let manifest = include_str!("../../../godot/materials/textures/sources.json");
    let mut files = manifest.lines().filter_map(|line| {
        line.trim()
            .strip_prefix("\"file\": \"")?
            .strip_suffix("\",")
    });
    for source in LAYERS.iter().flatten() {
        assert_eq!(files.next(), Some(source.name));
    }
    assert_eq!(files.next(), None);
}

#[test]
#[ignore = "time full decoding of twelve JPEGs and all CPU mip levels separately"]
fn real_maps() -> Result<()> {
    let start = Instant::now();
    let maps = Maps::load()?;
    let elapsed = start.elapsed();
    let mut bytes = 0;
    for layer in maps.color.iter().chain(&maps.surface) {
        assert_eq!(layer.len(), 11);
        bytes += check_chain(layer, SIDE);
    }
    assert_eq!(maps.granular.len(), 10);
    bytes += check_chain(&maps.granular, 512);
    assert_eq!(bytes, 46_137_332);
    for layer in maps.color.iter().chain([&maps.granular]) {
        for level in layer {
            assert!(level.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        }
    }
    for layer in &maps.surface {
        let pixels = layer[0].as_chunks::<4>().0;
        assert!(pixels.iter().any(|p| p[3] != pixels[0][3]));
    }
    for layer in maps.surface.iter().chain([&maps.granular]) {
        for level in layer {
            for p in level.as_chunks::<4>().0 {
                let [x, y, z] = [p[0], p[1], p[2]].map(|v| v as f32 / 127.5 - 1.0);
                assert!((x * x + y * y + z * z - 1.0).abs() < 0.015);
            }
        }
    }
    println!("Maps::load CPU {elapsed:?}, RGBA8 {bytes} bytes");
    Ok(())
}

fn check_chain(levels: &[Vec<u8>], side: usize) -> usize {
    for (i, level) in levels.iter().enumerate() {
        assert_eq!(level.len(), (side >> i).pow(2) * 4);
        assert!(level.as_chunks::<4>().0.iter().any(|p| p[..3] != [0, 0, 0]));
    }
    let base = &levels[0];
    assert!(base.as_chunks::<4>().0.iter().any(|p| p[..3] != base[..3]));
    levels.iter().map(Vec::len).sum()
}
