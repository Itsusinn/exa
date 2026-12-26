use super::*;
use egui::FullOutput;

// Look toward -Z with reversed infinite projection and a 0.1 m near plane.
const CLIP: [[f32; 4]; 4] = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 0., -1.],
    [0., 0., 0.1, 0.],
];

fn label(text: &str) -> Label<'_> {
    Label {
        center: [0., 0., -2.],
        basis: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        color: [0.4, 0.6, 0.8, 1.],
        height: 0.04,
        max_width: 0.31,
        text,
    }
}

fn frame(ctx: &Context, mesh: &mut Mesh, labels: &[Label<'_>]) -> FullOutput {
    let mut output = ctx.run_ui(Default::default(), |ui| {
        mesh.rebuild(ui.ctx(), CLIP, labels.iter().copied());
    });
    // Consume pass deltas explicitly without texture uploads in CPU tests.
    output.textures_delta.clear();
    output
}

#[test]
fn markers_are_bounded_separately_from_instruments() {
    let p = [0., -0.62, -1.];
    let mut labels = remains::captions(CLIP, [p; 33]);
    let first = labels.next().unwrap();
    assert!(first.text == "公共遗物包", "Wrong public relic label");
    assert_eq!(first.basis, label("").basis);
    assert_eq!(first.center, [0., 0., -1.]);
    assert_eq!(labels.count(), 31);
    assert_eq!(remains::captions(CLIP, [[0., -0.62, -7.]]).count(), 1);
    let invalid = [[f32::NAN, 0., 0.], [0., 0., -7.], [0., -0.62, -7.0001]];
    assert_eq!(remains::captions(CLIP, invalid).count(), 0);
}

#[test]
fn front_distance_and_camera() {
    let mut l = label("液量");
    let visible = |l: &Label<'_>| Plane::visible(l, &CLIP, 14.).is_some();
    l.center[2] = -14.;
    assert!(visible(&l));
    l.center[2] = -14.001;
    assert!(!visible(&l));
    l.center[2] = -2.;
    l.basis[2][2] = -1.;
    assert!(!visible(&l));
    l.center[2] = 2.;
    assert!(!visible(&l));
    l = label("绝压");
    l.center[0] = 2.05;
    assert!(visible(&l));
    l.center[0] = 3.;
    assert!(!visible(&l));
    l.center = [0., 0., -0.05];
    assert!(!visible(&l));
    l.center = [f32::NAN, 0., -1.];
    assert!(!visible(&l));

    let mut turned = CLIP;
    turned[0] = [0., 0., 0., 1.];
    turned[2] = [1., 0., 0., 0.];
    l.center = [2., 0., 0.];
    l.basis = [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]];
    let plane = Plane::visible(&l, &turned, 14.).unwrap();
    assert_eq!(plane.at(0.1, 0.2), [0.1, 0.2, 0.1, 2.]);
}

fn previous_reading() -> Mesh {
    Mesh {
        vertices: vec![[0.; 10]; 4],
        indices: vec![0, 1, 2],
        labels: 1,
    }
}

fn assert_empty(mesh: &Mesh) {
    assert_eq!(mesh.labels(), 0);
    assert!(mesh.vertices().is_empty() && mesh.indices().is_empty());
}

#[test]
fn missing_font_clears_previous_reading() {
    let ctx = Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let mut mesh = previous_reading();
    frame(&ctx, &mut mesh, &[label("压力")]);
    assert_empty(&mesh);
}

#[cfg(windows)]
mod installed {
    use super::*;
    use crate::theme::fonts;
    use egui::epaint::Primitive;
    use std::{env, io::ErrorKind, path::PathBuf};

    fn context() -> (Context, bool) {
        let ctx = Context::default();
        match fonts::install_windows(&ctx) {
            Ok(()) => {
                eprintln!("checking actual glyph meshes with a Windows Chinese font");
                (ctx, true)
            }
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::NotFound, "{error}");
                let dir = PathBuf::from(env::var_os("SystemRoot").unwrap()).join("Fonts");
                // Check the directory directly so missed startup installation cannot mimic missing fonts.
                let direct = fonts::install(&ctx, &dir).unwrap_err();
                assert_eq!(direct.kind(), ErrorKind::NotFound);
                assert_eq!(error.to_string(), direct.to_string());
                assert!(error.to_string().contains(&dir.display().to_string()));
                assert!(
                    error.to_string().contains("请安装"),
                    "Missing font installation guidance"
                );
                eprintln!("testing missing glyph behaviour only, glyphs unverified: {error}");
                (ctx, false)
            }
        }
    }

    fn bounds(mesh: &Mesh, axis: usize) -> (f32, f32) {
        mesh.vertices()
            .iter()
            .map(|v| v[axis])
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            })
    }

    #[test]
    fn width_scale_and_partial_near_clip() {
        let (ctx, available) = context();
        let mut mesh = previous_reading();
        let mut l = label("−12.35 kg/s");
        if !available {
            for width in [l.max_width, 0.08] {
                l.max_width = width;
                assert!(Plane::visible(&l, &CLIP, 14.).is_some());
                frame(&ctx, &mut mesh, &[l]);
                assert_empty(&mesh);
            }
            l.center[2] = -0.1;
            l.basis = [[0.8, 0., -0.6], [0., 1., 0.], [0.6, 0., 0.8]];
            let plane = Plane::visible(&l, &CLIP, 14.).unwrap();
            assert!(plane.at(-0.04, 0.)[3] < 0.1 && plane.at(0.04, 0.)[3] > 0.1);
            frame(&ctx, &mut mesh, &[l]);
            assert_empty(&mesh);
            return;
        }
        frame(&ctx, &mut mesh, &[l]);
        let (left, right) = bounds(&mesh, 0);
        let (bottom, top) = bounds(&mesh, 1);
        assert!(left < 0. && right > 0. && (left + right).abs() < 0.02);
        assert!(bottom < 0. && top > 0.);
        assert!(mesh.vertices().iter().all(|v| v[6..] == l.color));
        l.max_width = 0.08;
        frame(&ctx, &mut mesh, &[l]);
        let (a, b) = bounds(&mesh, 0);
        let (c, d) = bounds(&mesh, 1);
        assert!(b - a <= 0.085 && b - a < right - left);
        assert!(((b - a) / (right - left) - (d - c) / (top - bottom)).abs() < 0.001);

        l = label("绝压 −123.456 kPa");
        l.center[2] = -0.1;
        l.basis = [[0.8, 0., -0.6], [0., 1., 0.], [0.6, 0., 0.8]];
        frame(&ctx, &mut mesh, &[l]);
        assert!(mesh.vertices().iter().any(|v| v[3] < v[2]));
        assert!(mesh.vertices().iter().any(|v| v[3] > v[2]));
        assert!(mesh.vertices().iter().all(|v| v[2] == 0.1));
    }

    #[test]
    fn final_pass_shares_hud_atlas_without_overlay() {
        let (ctx, available) = context();
        let mut mesh = previous_reading();
        let mut passes = 0;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            passes += 1;
            if passes == 1 {
                mesh.rebuild(ui.ctx(), CLIP, [label("旧值"), label("旧值")]);
                if available {
                    assert_eq!(mesh.labels(), 2);
                } else {
                    assert_empty(&mesh);
                    mesh = previous_reading();
                }
                ui.ctx().request_discard("Check repeated layout");
            } else {
                mesh.rebuild(ui.ctx(), CLIP, [label("流量 −0.1 kg/s")]);
            }
            if available {
                ui.label("背包");
            }
        });
        let id = mesh.texture_id();
        let updated = output.textures_delta.set.iter().any(|(key, _)| *key == id);
        output.textures_delta.clear();
        if !available {
            assert_eq!(passes, 2);
            assert_empty(&mesh);
            assert!(ctx
                .tessellate(output.shapes, output.pixels_per_point)
                .is_empty());
            return;
        }
        assert!(updated);
        assert_eq!((passes, mesh.labels()), (2, 1));
        let hud = ctx.tessellate(output.shapes, output.pixels_per_point);
        assert!(hud
            .iter()
            .any(|p| matches!(&p.primitive, Primitive::Mesh(m) if m.texture_id == id)));
        let [w, h] = ctx.fonts(|f| f.font_image_size());
        assert!(mesh
            .vertices()
            .iter()
            .all(|v| { (0.0..=w as f32).contains(&v[4]) && (0.0..=h as f32).contains(&v[5]) }));
        ctx.set_pixels_per_point(1.5);
        let only = frame(&ctx, &mut mesh, &[label("罐 #3"), label("100 m³")]);
        assert!(ctx
            .tessellate(only.shapes, only.pixels_per_point)
            .is_empty());
        assert_eq!(mesh.labels(), 2);
        frame(&ctx, &mut mesh, &[label("液量 12%")]);
        assert_eq!(mesh.labels(), 1);
        frame(&ctx, &mut mesh, &[]);
        assert!(mesh.vertices().is_empty() && mesh.indices().is_empty());
        frame(
            &ctx,
            &mut mesh,
            &[label(""), label("1\n2"), label(&"罐".repeat(MAX_CHARS + 1))],
        );
        assert_eq!(mesh.labels(), 0);
    }

    #[test]
    fn font_reset_and_input_isolation() {
        let (ctx, available) = context();
        let mut mesh = previous_reading();
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Text("测试".into()));
        let mut output = ctx.run_ui(raw, |ui| {
            let before = ui.available_rect_before_wrap();
            let input = ui.input(|i| i.events.clone());
            assert!(!input.is_empty());
            mesh.rebuild(ui.ctx(), CLIP, [label("−12 °C")]);
            assert_eq!(before, ui.available_rect_before_wrap());
            assert_eq!(input, ui.input(|i| i.events.clone()));
        });
        output.textures_delta.clear();
        if !available {
            assert_empty(&mesh);
            ctx.set_fonts(egui::FontDefinitions::empty());
            assert_eq!(
                fonts::install_windows(&ctx).unwrap_err().kind(),
                ErrorKind::NotFound
            );
            frame(&ctx, &mut mesh, &[label("液量 85%")]);
            assert_empty(&mesh);
            return;
        }
        assert_eq!(mesh.labels(), 1);
        let old = mesh.vertices().to_vec();
        ctx.set_fonts(egui::FontDefinitions::empty());
        frame(&ctx, &mut mesh, &[label("−12 °C")]);
        assert!(mesh.vertices().is_empty() && mesh.indices().is_empty());
        crate::theme::fonts::install_windows(&ctx).unwrap();
        frame(&ctx, &mut mesh, &[label("液量 85%")]);
        assert_eq!(mesh.labels(), 1);
        assert_ne!(mesh.vertices(), old);
    }

    #[test]
    fn capacity_and_repeat_frames() {
        let (ctx, available) = context();
        let mut mesh = previous_reading();
        let labels = vec![label("1"); MAX_LABELS + 1];
        if !available {
            // Missing fonts must stop processing before scanning labels or allocating meshes even for oversized input.
            let storage = (mesh.vertices.capacity(), mesh.indices.capacity());
            for count in [MAX_LABELS, MAX_LABELS + 1, 0] {
                let mut scanned = 0;
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    let rows = labels[..count].iter().copied().inspect(|_| scanned += 1);
                    mesh.rebuild(ui.ctx(), CLIP, rows);
                });
                output.textures_delta.clear();
                assert_eq!(scanned, 0);
                assert_empty(&mesh);
                assert_eq!(storage, (mesh.vertices.capacity(), mesh.indices.capacity()));
            }
            return;
        }
        frame(&ctx, &mut mesh, &labels);
        assert_eq!(mesh.labels(), MAX_LABELS);
        let text = "8".repeat(63);
        frame(&ctx, &mut mesh, &[label(&text)]);
        assert_eq!(mesh.labels(), 1);
        let (vertices, indices) = (mesh.vertices().len(), mesh.indices().len());
        assert!(vertices > 0 && indices > 0);
        let full_rows = (MAX_QUADS * 4 / vertices).min(MAX_QUADS * 6 / indices);
        assert!(full_rows < MAX_LABELS);
        let labels = vec![label(&text); MAX_LABELS];
        frame(&ctx, &mut mesh, &labels);
        assert_eq!(mesh.labels(), full_rows);
        assert_eq!(mesh.vertices().len(), mesh.labels() * vertices);
        assert_eq!(mesh.indices().len(), mesh.labels() * indices);
        assert!(mesh
            .indices()
            .iter()
            .all(|&i| (i as usize) < mesh.vertices().len()));
        let previous = (mesh.vertices.clone(), mesh.indices.clone());
        let storage = (mesh.vertices.as_ptr(), mesh.indices.as_ptr());
        for _ in 0..3 {
            frame(&ctx, &mut mesh, &labels);
            assert_eq!(storage, (mesh.vertices.as_ptr(), mesh.indices.as_ptr()));
            assert_eq!(mesh.vertices(), previous.0);
            assert_eq!(mesh.indices(), previous.1);
        }
        mesh.clear();
        assert_eq!(mesh.labels(), 0);
    }
}

#[test]
fn selected_panel_keeps_its_whole_reading_beyond_the_nominal_range() {
    let ctx = Context::default();
    let mut mesh = Mesh::default();
    let mut row = label("绝压  101.33 kPa");
    row.center[2] = -15.21;
    assert!(Plane::visible(&row, &CLIP, 14.).is_none());
    assert!(Plane::visible(&row, &CLIP, 16.).is_some());
    if crate::theme::fonts::install_windows(&ctx).is_ok() {
        ctx.run_ui(Default::default(), |ui| {
            mesh.rebuild_panels(ui.ctx(), CLIP, [row], [], DepthSampling::Center);
            assert_eq!(mesh.labels(), 1);
            mesh.rebuild(ui.ctx(), CLIP, [row]);
            assert_empty(&mesh);
        })
        .drop_without_applying_deltas();
    }
}
