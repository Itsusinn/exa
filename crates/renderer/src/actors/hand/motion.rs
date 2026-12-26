use super::{rotation, HEEL};
use exa_client_runtime::controller::Gesture;
use glam::{vec3 as v, Mat4, Vec3};
use std::f32::consts::{PI, TAU};

#[derive(Default, Copy, Clone, Debug, PartialEq)]
struct Pose {
    delta: Vec3,
    angles: Vec3,
}

impl Pose {
    fn new(delta: Vec3, angles: Vec3) -> Self {
        Self { delta, angles }
    }
    fn blend(self, to: Self, weight: f32) -> Self {
        Self::new(
            self.delta.lerp(to.delta, weight),
            self.angles.lerp(to.angles, weight),
        )
    }
    fn transform(self) -> Mat4 {
        Mat4::from_rotation_translation(rotation(self.angles), self.delta)
    }
}

pub(super) fn smooth(start: f32, end: f32, x: f32) -> f32 {
    let t = ((x - start) / (end - start)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn duration(g: Gesture) -> f32 {
    match g {
        Gesture::Melee => 0.40,
        Gesture::Mine => 0.31,
        Gesture::Place => 0.26,
        Gesture::Pickup => 0.38,
    }
}

fn arc(g: Gesture, t: f32, from: Pose) -> Pose {
    let (ready, extend, windup, reach) = match g {
        Gesture::Melee => (
            0.24,
            0.54,
            Pose::new(v(0.34, 0.32, 0.29), v(18., -14., -14.)),
            Pose::new(v(-0.84, 0.49, -1.15), v(-43., 8., 16.)),
        ),
        Gesture::Mine => (
            0.27,
            0.55,
            Pose::new(v(0.09, 0.54, 0.13), v(16., -5., -6.)),
            Pose::new(v(-0.36, -0.06, -1.11), v(-36., 3., 4.)),
        ),
        Gesture::Place => (
            0.12,
            0.46,
            Pose::new(v(0.04, -0.13, 0.07), v(4., 0., 4.)),
            Pose::new(v(-0.46, 0.34, -1.38), v(-11., -8., -3.)),
        ),
        Gesture::Pickup => (
            0.16,
            0.48,
            Pose::new(v(0.04, -0.15, 0.05), v(-6., 3., 4.)),
            Pose::new(v(-0.53, -0.32, -1.06), v(-15., 14., 25.)),
        ),
    };
    let mut pose = from
        .blend(windup, smooth(0., ready, t))
        .blend(reach, smooth(ready, extend, t))
        .blend(Pose::default(), smooth(extend, 1., t));
    if g == Gesture::Pickup {
        let gather = (PI * smooth(extend, 1., t)).sin();
        pose.delta += v(-0.1, 0.34, 0.16) * gather;
        pose.angles.z -= 13. * gather;
    }
    pose
}

struct Swing {
    gesture: Gesture,
    from: Pose,
    elapsed: f32,
}

#[derive(Default)]
pub(super) struct Motion {
    phase: f32,
    stride: f32,
    airborne: bool,
    lift: f32,
    landing: f32,
    switch: f32,
    swing: Option<Swing>,
}

impl Motion {
    pub fn equip(&mut self) {
        self.switch = 1.;
    }

    pub fn action(&self) -> Option<Gesture> {
        self.swing.as_ref().map(|s| s.gesture)
    }

    fn pose(&self) -> Pose {
        self.swing.as_ref().map_or_else(Pose::default, |s| {
            arc(s.gesture, s.elapsed / duration(s.gesture), s.from)
        })
    }

    pub fn step(
        &mut self,
        dt: f32,
        travel: Vec3,
        grounded: bool,
        flying: bool,
        action: Option<Gesture>,
    ) {
        let distance = travel.with_y(0.).length();
        let walking = grounded && !flying;
        let speed = if walking {
            (distance / (dt * 3.).max(0.001)).min(1.)
        } else {
            0.
        };
        self.stride += (speed - self.stride).clamp(-dt * 7., dt * 7.);
        if walking {
            self.phase = (self.phase + distance * 2.9) % TAU;
            if self.airborne {
                self.landing = 1.;
            }
        }
        self.airborne = !grounded && !flying;
        let target = if self.airborne {
            (-travel.y / dt.max(0.001) * 0.025).clamp(-0.16, 0.12)
        } else {
            0.
        };
        self.lift += (target - self.lift) * (1. - (-14. * dt).exp());
        self.landing = (self.landing - dt * 4.2).max(0.);
        self.switch = (self.switch - dt * 5.).max(0.);
        if let Some(gesture) = action {
            self.swing = Some(Swing {
                gesture,
                from: self.pose(),
                elapsed: 0.,
            });
        }
        if let Some(swing) = &mut self.swing {
            swing.elapsed += dt;
            if swing.elapsed >= duration(swing.gesture) {
                self.swing = None;
            }
        }
    }

    pub fn joints(&self) -> [Mat4; 2] {
        let sway = self.phase.sin() * self.stride;
        let landing = (PI * self.landing).sin();
        let mut wrist = self.pose();
        let bob = (2. * self.phase).sin() * self.stride;
        let lower = (PI * self.switch.powf(1.6)).sin();
        wrist.delta += v(
            0.105 * sway + 0.14 * lower,
            self.lift + 0.066 * bob - 0.20 * landing - 0.43 * lower,
            0.04 * bob,
        );
        wrist.angles += v(-10. * lower + 2. * bob, -3. * sway, 4. * sway - 9. * lower);
        let sleeve = rotation(wrist.angles * 0.32);
        let wrist = wrist.transform();
        [
            wrist,
            Mat4::from_rotation_translation(sleeve, wrist.transform_point3(HEEL) - sleeve * HEEL),
        ]
    }
}
