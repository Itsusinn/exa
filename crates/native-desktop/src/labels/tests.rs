use super::*;
use exa_native_client::input::View;
use exa_native_renderer::fittings::Role;
use exa_native_ui::theme;

fn install(ctx: &Context) -> bool {
    match theme::fonts::install_windows(ctx) {
        Ok(()) => {
            eprintln!("Checking instrument meshes with installed Chinese fonts.");
            true
        }
        Err(error) => {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
            eprintln!("Checking fallback without fonts. {error}");
            false
        }
    }
}

fn projection(x: f32) -> Projection {
    Projection::new(
        Camera {
            eye: [x, 0., 0.],
            view: View { yaw: 0., pitch: 0. },
            fov_degrees: 90.,
        },
        [800, 800],
    )
    .unwrap()
}

// Use the atmospheric tank's absolute pressure row as renderer output. The desktop never synthesizes readings.
fn pressure() -> fittings::Label {
    fittings::Label {
        role: Role::Pressure,
        offset: [0., -0.084, 0.0015].into(),
        basis: Default::default(),
        height: 0.04,
        max_width: 0.31,
        color: [0.85, 0.91, 0.85, 1.],
        text: "绝压  101.33 kPa".into(),
    }
}

pub(crate) fn sample(ctx: &Context, mesh: &mut Mesh) {
    let rows = [pressure()];
    rebuild(
        ctx,
        mesh,
        &projection(0.),
        [([0., 0., -2.], &rows[..])],
        [],
        DepthSampling::Center,
    );
}

#[test]
fn borrows_reading_and_keeps_columns() {
    let mut row = pressure();
    row.basis.x_axis = [0., 0., -1.].into();
    row.basis.z_axis = [1., 0., 0.].into();
    let label = convert([-2., 0., 0.], &row);
    assert_eq!(label.center, [-2., -0.084, 0.0015]);
    assert_eq!(label.basis, [[0., 0., -1.], [0., 1., 0.], [1., 0., 0.]]);
    assert_eq!(label.color, row.color);
    assert_eq!((label.height, label.max_width), (0.04, 0.31));
    assert!(std::ptr::eq(label.text, row.text.as_str()));
}

#[test]
fn public_bags_face_the_camera_and_do_not_replace_device_readings() {
    let ctx = Context::default();
    let fonts = install(&ctx);
    let mut mesh = Mesh::default();
    let row = pressure();
    for (yaw, pitch) in [(0., 0.), (1.4, -0.7), (-2., 0.45)] {
        let p = Projection::new(
            Camera {
                eye: [-32., 8., -96.],
                view: View { yaw, pitch },
                fov_degrees: 75.,
            },
            [1280, 800],
        )
        .unwrap();
        let dir = p.clip_from_relative.row(3).truncate().normalize();
        let at = p.eye + dir * 2.;
        let mut bag = at.to_array();
        bag[1] -= 0.62;
        ctx.run_ui(Default::default(), |ui| {
            rebuild(ui.ctx(), &mut mesh, &p, [], [bag], DepthSampling::Center);
        })
        .drop_without_applying_deltas();
        assert_eq!(mesh.labels(), usize::from(fonts));
        if fonts {
            assert_eq!(mesh.vertices().len(), 5 * 9 * 4);
            assert!(mesh.vertices().iter().all(|v| (v[3] - 2.).abs() < 0.0001));
            let area = |axis: usize| {
                let values = mesh.vertices().iter().map(|v| v[axis] / v[3]);
                values.clone().reduce(f32::max).unwrap() - values.reduce(f32::min).unwrap()
            };
            assert!(area(0) * 1280. > area(1) * 800. * 3.);
        }
    }
    let mut render = |x, z| {
        let p = projection(x);
        ctx.run_ui(Default::default(), |ui| {
            rebuild(
                ui.ctx(),
                &mut mesh,
                &p,
                [([x, 0., -2.], std::slice::from_ref(&row))],
                [[x, -0.62, z]],
                DepthSampling::Center,
            );
        })
        .drop_without_applying_deltas();
        (mesh.labels(), mesh.vertices().to_vec())
    };
    assert_eq!(render(0., -7.).0, if fonts { 2 } else { 0 });
    assert_eq!(render(0., -7.001).0, usize::from(fonts));
    assert_eq!(render(0., 2.).0, usize::from(fonts));
    assert_eq!(render(0., -2.), render(16_777_216., -2.));
}

#[test]
fn distance_orientation_and_local_precision() {
    let ctx = Context::default();
    let fonts = install(&ctx);
    let mut mesh = Mesh::default();
    let mut row = pressure();
    row.offset = Default::default();
    let mut draw = |x, z, row: &fittings::Label, visible| {
        let out = ctx.run_ui(Default::default(), |ui| {
            let devices = [([x, 0., z], std::slice::from_ref(row))];
            rebuild(
                ui.ctx(),
                &mut mesh,
                &projection(x),
                devices,
                [],
                DepthSampling::Center,
            );
        });
        out.drop_without_applying_deltas();
        assert_eq!(mesh.labels(), usize::from(fonts && visible));
        mesh.vertices().to_vec()
    };
    draw(0., -14., &row, true);
    draw(0., -14.001, &row, true);
    draw(0., -15.205, &row, true);
    draw(0., -16.001, &row, false);
    draw(0., 2., &row, false);
    row.offset.x = 0.0015;
    let near = draw(0., -2., &row, true);
    assert_eq!(near, draw(16_777_216., -2., &row, true));
    row.max_width = 0.08;
    let narrow = draw(0., -2., &row, true);
    if fonts {
        let span = |vertices: &[exa_native_ui::world_text::Vertex]| {
            let x = vertices.iter().map(|v| v[0]);
            x.clone().reduce(f32::max).unwrap() - x.reduce(f32::min).unwrap()
        };
        assert!(span(&narrow) < span(&near));
    }
    row.basis.x_axis = -row.basis.x_axis;
    row.basis.z_axis = -row.basis.z_axis;
    draw(0., -2., &row, false);
}

#[test]
fn final_pass_only_and_no_hud_shapes() {
    let ctx = Context::default();
    let fonts = install(&ctx);
    let mut mesh = Mesh::default();
    let p = projection(0.);
    let rows = [pressure(), pressure()];
    for scale in [1., 1.5] {
        ctx.set_pixels_per_point(scale);
        let mut passes = 0;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            passes += 1;
            let count = if passes == 1 {
                ui.ctx().request_discard("Relayout instruments");
                2
            } else {
                1
            };
            rebuild(
                ui.ctx(),
                &mut mesh,
                &p,
                [([0., 0., -2.], &rows[..count])],
                [],
                DepthSampling::Center,
            );
            assert_eq!(mesh.labels(), if fonts { count } else { 0 });
        });
        assert_eq!(passes, 2);
        out.textures_delta.clear();
        assert!(ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
        assert_eq!(mesh.indices().len() * 2, mesh.vertices().len() * 3);
        let out = ctx.run_ui(Default::default(), |ui| {
            rebuild(ui.ctx(), &mut mesh, &p, [], [], DepthSampling::Center);
        });
        out.drop_without_applying_deltas();
        assert_eq!(mesh.labels(), 0);
        assert!(mesh.vertices().is_empty() && mesh.indices().is_empty());
    }
}

#[test]
fn skipped_menu_pass_and_invalidated_source() {
    let ctx = Context::default();
    let fonts = install(&ctx);
    let mut mesh = Mesh::default();
    for skipped in [true, false] {
        ctx.run_ui(Default::default(), |ui| sample(ui.ctx(), &mut mesh))
            .drop_without_applying_deltas();
        assert_eq!(mesh.labels(), usize::from(fonts));
        {
            let mut pass = begin(&mut mesh, None);
            if !skipped {
                pass(&ctx);
            }
        }
        assert_eq!(mesh.labels(), 0);
        assert!(mesh.vertices().is_empty() && mesh.indices().is_empty());
    }
}

#[test]
fn sampled_depth_changes_only_instrument_z() {
    let ctx = Context::default();
    if !install(&ctx) {
        return;
    }
    let mut row = pressure();
    row.basis.x_axis = [0.8, 0., -0.6].into();
    row.basis.z_axis = [0.6, 0., 0.8].into();
    let mut mesh = Mesh::default();
    let mut render = |sampling| {
        ctx.run_ui(Default::default(), |ui| {
            rebuild(
                ui.ctx(),
                &mut mesh,
                &projection(0.),
                [([0., 0., -6.], std::slice::from_ref(&row))],
                [[0., -0.62, -3.]],
                sampling,
            );
        })
        .drop_without_applying_deltas();
        assert_eq!(mesh.labels(), 2);
        mesh.vertices().to_vec()
    };
    let original = render(DepthSampling::Center);
    let bags = original.len() - 5 * 9 * 4;
    assert!(bags > 0);
    for mode in [
        DepthSampling::Msaa2([800, 800]),
        DepthSampling::Msaa4([800, 800]),
        DepthSampling::Temporal([800, 800]),
    ] {
        let adjusted = render(mode);
        assert_eq!(original[bags..], adjusted[bags..]);
        for (a, b) in original[..bags].iter().zip(&adjusted) {
            assert_eq!(a[..2], b[..2]);
            assert_eq!(a[3..], b[3..]);
            assert!(a[2] < b[2]);
        }
    }
}
