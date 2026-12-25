use super::*;

fn fixture() -> (Value, Vec<Value>, Value) {
    let report = json!({"pid":17,"window_pid":17,"exit":0,"window_exit":0,
        "timeout":false,"desktop":"desk"});
    let result = json!({"controller":"Exited","desktop":"desk","passed":true,
        "presented":4,"elapsed_ms":990,"readbacks":["before.png","after.png"],
        "system_input":false,"scanout_verified":false});
    let frame = |present: u32, x: u32, capture: &str| {
        json!({"present":present,"capture":capture,"body":[x,0,0],"eye":[x,1.58,0],
            "yaw":x,"pitch":x,"dpi":1.25,"readback":matches!(present, 1 | 4),
            "size":if present == 4 { RESIZED } else { [1280,800] },
            "near":128,"columns":16,"solid":1,"pending":0})
    };
    let rows = [
        json!({"desktop":"desk","pid":17,"input":"virtual"}),
        json!({"adapter":ADAPTER,"kind":"DiscreteGpu","backend":"Vulkan"}),
        frame(1, 0, "Free"),
        json!({"virtual":"focus-left-motion-W","first_click_dispatch":false,
            "from":[0,0,0],"yaw":1,"pitch":1}),
        frame(2, 1, "Captured"),
        json!({"virtual":"blur-focus-left","restored_free":true,"at":[1,0,0]}),
        frame(3, 1, "Captured"),
        json!({"stationary_ms":200,"request_size":RESIZED}),
        json!({"os_size":RESIZED}),
        frame(4, 1, "Free"),
        result.clone(),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, data)| json!({"us":i * 100_000,"data":data}))
    .collect();
    (report, rows, result)
}

#[test]
fn refuses_false_receipts_even_with_success_summary() {
    let (report, rows, result) = fixture();
    timeline(&rows, &result, &report).unwrap();
    for (i, key, value) in [
        (0, "pid", json!(18)),
        (0, "input", json!("native")),
        (0, "desktop", json!("Default")),
        (1, "kind", json!("Cpu")),
        (1, "backend", json!("Dx12")),
        (1, "adapter", json!("other")),
        (2, "near", json!(127)),
        (2, "solid", json!(0)),
        (3, "first_click_dispatch", json!(true)),
        (3, "yaw", json!(0)),
        (4, "capture", json!("Free")),
        (4, "body", json!([0, 0, 0])),
        (5, "restored_free", json!(false)),
        (6, "body", json!([2, 0, 0])),
        (6, "present", json!(2)),
        (7, "stationary_ms", json!(179)),
        (9, "size", json!([1280, 800])),
        (9, "readback", json!(false)),
        (9, "eye", json!([0, 1.58, 0])),
        (10, "controller", json!("Home")),
        (10, "system_input", json!(true)),
        (10, "presented", json!(3)),
    ] {
        let mut bad = rows.clone();
        bad[i]["data"][key] = value;
        assert!(timeline(&bad, &bad[10]["data"], &report).is_err(), "{key}");
    }
    for key in ["window_pid", "exit", "window_exit", "timeout"] {
        let mut bad = report.clone();
        bad[key] = json!(1);
        assert!(timeline(&rows, &result, &bad).is_err(), "{key}");
    }
    assert!(timeline(&rows[..10], &result, &report).is_err());
}

fn png(data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(data).unwrap();
    writer.finish().unwrap();
    bytes
}

#[test]
fn checks_decoded_pixels_instead_of_file_or_dimension_changes() {
    let data = png(&[255, 0, 0, 255, 0, 0, 255, 255]);
    let a = pixels(&data, [2, 1]).unwrap();
    assert!(pixels(&png(&[255; 8]), [2, 1]).is_err());
    assert!(pixels(&data, [1, 2]).is_err());
    assert!(pixels(&data[..data.len() - 6], [2, 1]).is_err());
    let mut scaled = [&a[..4], &a[..4], &a[4..], &a[4..]].concat();
    assert!(changes(&a, &scaled, [2, 1], [4, 1]).is_err());
    scaled.rotate_left(8);
    scaled[1] = 128;
    assert!(changes(&a, &scaled, [2, 1], [4, 1]).is_ok());
}
