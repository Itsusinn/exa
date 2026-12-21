use anyhow::{ensure, Result};
use exa_native_client::controller::Camera;
use glam::{camera::rh::proj::directx, Mat4, Vec3, Vec4};

pub const NEAR: f32 = 0.05;

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

/// 世界坐标先减眼位。无限远反向深度，近面为 1，天空为 0。
pub struct Projection {
    pub eye: Vec3,
    pub clip_from_relative: Mat4,
    planes: [Vec4; 5],
}

impl Projection {
    pub fn new(camera: Camera, [width, height]: [u32; 2]) -> Result<Self> {
        let eye = Vec3::from_array(camera.eye);
        let view = camera.view;
        let fov = camera.fov_degrees.to_radians();
        ensure!(
            eye.is_finite() && view.yaw.is_finite() && view.pitch.is_finite(),
            "相机位置或朝向异常"
        );
        ensure!(
            width > 0 && height > 0 && fov > 0. && fov < std::f32::consts::PI,
            "无效的视场角或视口"
        );
        let aspect = width as f32 / height as f32;
        let m = directx::perspective_infinite_reverse(fov, aspect, NEAR)
            * Mat4::from_rotation_x(-view.pitch)
            * Mat4::from_rotation_y(view.yaw);
        ensure!(m.is_finite(), "投影溢出");
        let w = m.row(3);
        Ok(Self {
            eye,
            clip_from_relative: m,
            planes: [
                w + m.row(0),
                w - m.row(0),
                w + m.row(1),
                w - m.row(1),
                w - m.row(2),
            ],
        })
    }

    /// 只在整盒严格位于同一裁剪面外时剔除。容差随距离增加。
    pub fn intersects(&self, bounds: Bounds) -> bool {
        let lo = bounds.min - self.eye;
        let hi = bounds.max - self.eye;
        self.planes.iter().all(|p| {
            let n = p.truncate();
            let support = (lo * n).max(hi * n);
            let margin = 0.001 + 1e-5 * n.abs().dot(lo.abs().max(hi.abs()));
            support.element_sum() + p.w >= -margin
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exa_native_client::input::View;

    fn camera() -> Camera {
        Camera {
            eye: [-512.5, 8., -64.],
            view: View { yaw: 0., pitch: 0. },
            fov_degrees: 90.,
        }
    }

    #[test]
    fn reverse_depth_aspect_and_turn() {
        let mut c = camera();
        let p = Projection::new(c, [1024, 512]).unwrap();
        for z in [NEAR, 1., 2048., 4096.] {
            let point = Vec3::new(z, z, -z);
            let ndc = p.clip_from_relative.project_point3(point);
            assert!(ndc.abs_diff_eq(Vec3::new(0.5, 1., NEAR / z), 1e-6));
        }
        c.view.yaw = std::f32::consts::FRAC_PI_2;
        c.view.pitch = std::f32::consts::FRAC_PI_4;
        let p = Projection::new(c, [512, 1024]).unwrap();
        let center = p.clip_from_relative.project_point3(Vec3::new(1., 1., 0.));
        assert!(center.x.abs() < 1e-6 && center.y.abs() < 1e-6);
        assert!(Projection::new(c, [0, 1]).is_err());
        c.eye[0] = f32::NAN;
        assert!(Projection::new(c, [1, 1]).is_err());
    }

    #[test]
    fn conservative_even_when_no_box_corner_is_in_view() {
        let p = Projection::new(camera(), [512, 512]).unwrap();
        let hit = |min: [f32; 3], max: [f32; 3]| {
            p.intersects(Bounds {
                min: Vec3::from(min) + p.eye,
                max: Vec3::from(max) + p.eye,
            })
        };
        assert!(hit([-8., -8., -1.], [8., 8., 1.]));
        assert!(hit([2048., -1., -2048.], [2064., 1., -2032.]));
        assert!(hit([-1., -1., -NEAR], [1., 1., 0.]));
        assert!(!hit([2., -1., -1.], [3., 1., 0.]));
        assert!(!hit([-1., -1., 1.], [1., 1., 2.]));
        assert!(!hit([-1., -9., -7.], [1., -8., -6.]));
    }
}
