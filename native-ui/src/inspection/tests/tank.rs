use super::*;

#[test]
fn tank_details_keep_both_rows_after_paging() {
    let ctx = Context::default();
    if let Err(error) = theme::fonts::install_windows(&ctx) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        eprintln!("cannot verify tank text bounds without a Chinese font");
        return;
    }
    let mut tank = device(Kind::Tank);
    tank.id = 4;
    tank.origin = [32, 110, 30];
    let moles = 0.25 / 0.01801528;
    tank.contents.push(exa_protocol::MaterialAmount {
        material: "icheme:water".into(),
        moles,
    });
    tank.internal_energy_j = 20900.;
    tank.reading = Some(EquipmentReading {
        volume_m3: 0.00025,
        capacity_m3: 12.,
        status: "idle".into(),
        temperature_k: Some(293.15),
        pressure_pa: None,
        flow_m3_s: 0.,
        thermal: None,
    });
    let target = Target {
        id: tank.id,
        revision: tank.revision,
        scope: Scope::default(),
    };
    let button = |label: &str| Row::Button {
        label: label.into(),
        action: Some(()),
    };
    let summary = "排空常压罐 #4 将损失全部原水（约 0.25 L），不会获得饮用水。\n\
                   物质的量约 13.877 mol，内能约 20900 J。";
    let rows = || {
        vec![
            Row::Warning(summary.into()),
            Row::Warning(format!("精确损耗　{moles} mol 原水，内能 20900 J。")),
            button("取消"),
            button("确认排空"),
        ]
    };
    for ppp in [1.25, 1.] {
        let mut page = Inspection {
            target: Some(target),
            details: true,
            ..Default::default()
        };
        let mut tick = 0;
        let mut draw = |page: &mut Inspection| {
            tick += 1;
            let mut raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 640.))),
                time: Some(f64::from(tick) / 60.),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(ppp);
            let mut pass = page.begin_fixture(
                &mut raw,
                Supplement {
                    target,
                    rows: rows(),
                },
            );
            let output = ctx.run_ui(raw, |ui| {
                let mut area = ui.max_rect();
                area.min.y += 38.; // Reserve one HUD health row with four units of padding on each side.
                pass.show_named_fixture(ui, area, &tank, "常压罐");
            });
            assert!(pass.finish(&ctx).request.is_none());
            page.presented();
            output
        };
        let mut stable = |page: &mut Inspection, labels: &[&str]| {
            // Wait for scroll rebound and verify four consecutive frames to exclude transient text visibility.
            for _ in 0..54 {
                draw(page).drop_without_applying_deltas();
            }
            let mut previous = None;
            for _ in 0..4 {
                let output = draw(page);
                let boxes: Vec<_> = labels
                    .iter()
                    .map(|label| text_box(&output, label, ppp))
                    .collect();
                if previous.is_none() {
                    eprintln!(
                        "scale {ppp} labels {labels:?} bounds {boxes:?} scroll offset {}",
                        page.controls.offset
                    );
                }
                output.drop_without_applying_deltas();
                if let Some(last) = previous.replace(boxes.clone()) {
                    assert_eq!(last, boxes);
                }
            }
            previous.unwrap()
        };
        let top = stable(&mut page, &["确认排空"]);
        page.controls.page(false);
        stable(&mut page, &["水　13.877 mol", "内能　20900.000 J"]);
        assert!(page.controls.offset > 0.);
        page.controls.page(true);
        assert_eq!(top, stable(&mut page, &["确认排空"]));
        assert_eq!(page.controls.offset, 0.);
    }
}

fn text_box(output: &egui::FullOutput, label: &str, ppp: f32) -> Rect {
    for shape in &output.shapes {
        let egui::Shape::Text(text) = &shape.shape else {
            continue;
        };
        if text.galley.text() == label {
            let rect = text.galley.rect.translate(text.pos.to_vec2());
            let gap = (shape.clip_rect.bottom() - rect.bottom()) * ppp;
            assert!(
                rect.is_positive() && shape.clip_rect.contains_rect(rect),
                "{ppp} {label} bottom clearance {gap} px"
            );
            return rect;
        }
    }
    panic!("label not drawn: {label}");
}
