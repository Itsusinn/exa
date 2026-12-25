//! Horizontal displacement drives stride. Smooth gaps, but never infer motion from packet frequency.
use super::{Sample, Vec3};
#[cfg(any(feature = "gpu", test))]
use glam::{vec3, EulerRot, Mat4, Quat};
use std::f32::consts::{FRAC_PI_2, TAU};

const GREETING: f32 = 1.15;

pub(super) struct Motion {
    pub sample: Sample,
    pub mark: bool,
    pub far: bool,
    pub turn: f32,
    pub stride: f32,
    pub phase: f32,
    pub hurt: f32,
    pub wave: f32,
    breath: f32,
    travel: f32,
    coast: f32,
    elapsed: f32,
}

fn approach(v: f32, goal: f32, step: f32) -> f32 {
    v + (goal - v).clamp(-step, step)
}

pub(super) fn smooth(t: f32) -> f32 {
    let u = t.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

impl Motion {
    pub fn new(id: u32, sample: Sample, mark: bool) -> Self {
        Self {
            sample,
            mark,
            far: false,
            turn: 0.,
            stride: 0.,
            phase: 0.,
            hurt: 0.,
            wave: 0.,
            breath: (id % 17) as f32 * TAU / 17.,
            travel: 0.,
            coast: 0.,
            elapsed: if sample.greeting { -1. } else { GREETING },
        }
    }

    pub fn advance(&mut self, id: u32, next: Sample, eye: Vec3, dt: f32, v6: bool, v11: bool) {
        let old = self.sample;
        let offset = next.feet - old.feet;
        let resident = next.kind.resident();
        let distance = next.feet.distance_squared(eye);
        let changed = next.kind != old.kind;
        let far = (resident || v6)
            && distance
                > if self.far && !changed {
                    24. * 24.
                } else {
                    28. * 28.
                };
        let snap = if resident {
            offset.length_squared() > 0.4 * 0.4
        } else {
            offset.length_squared() >= 4.
        };
        let wave = resident && next.greeting && (changed || !old.greeting || self.elapsed < 0.);
        let reset = changed || snap || self.far != far;
        if reset {
            *self = Self::new(id, next, self.mark);
            self.far = far;
            self.elapsed = GREETING;
        }
        self.sample = next;
        if far || (!resident && !v6) {
            return;
        }
        if !reset {
            let angle = next.yaw - old.yaw;
            let turn = angle.sin().atan2(angle.cos());
            if resident {
                self.turn = (self.turn + turn).clamp(-0.42, 0.42);
                if turn.abs() > FRAC_PI_2 {
                    self.travel = 0.;
                    self.stride = 0.;
                    self.phase = 0.;
                }
                let forward = offset.x * next.yaw.sin() - offset.z * next.yaw.cos();
                if forward > 0.001 && !next.greeting {
                    self.travel = (self.travel + forward).min(0.4);
                    self.coast = 0.1;
                }
            } else {
                if v11 {
                    self.turn = (self.turn + turn).clamp(-0.48, 0.48);
                }
                if offset.x != 0. || offset.z != 0. {
                    self.travel = (self.travel + offset.x.hypot(offset.z)).min(0.65);
                    self.coast = 0.085;
                }
                if next.hp < old.hp {
                    self.hurt = 1.;
                }
            }
        }
        if wave {
            self.elapsed = 0.;
            self.travel = 0.;
            self.coast = 0.;
        }
        let (speed, cycle) = if resident { (1.8, 1.12) } else { (6., 1.65) };
        let step = self.travel.min(speed * dt);
        self.travel -= step;
        self.phase = (self.phase + step * TAU / cycle) % TAU;
        self.coast = (self.coast - dt).max(0.);
        if v11 || resident {
            if step > 0. {
                self.stride = approach(self.stride, 1., dt * 8.);
            } else if self.coast == 0. {
                self.stride = approach(self.stride, 0., dt * if resident { 6. } else { 5. });
            }
            self.turn *= (-dt * if resident { 10. } else { 12. }).exp();
            if self.turn.abs() < 0.001 {
                self.turn = 0.;
            }
        } else {
            self.stride = approach(self.stride, if step > 0.0001 { 1. } else { 0. }, dt * 6.);
        }
        self.hurt = approach(self.hurt, 0., 4.5 * dt);
        self.breath = (self.breath + 2.3 * dt) % TAU;
        if resident {
            self.elapsed = if next.greeting {
                (self.elapsed + dt).min(GREETING)
            } else {
                GREETING
            };
            let envelope = smooth(self.elapsed / 0.34)
                * (1. - smooth((self.elapsed - 0.72) / (GREETING - 0.72)));
            self.wave = approach(self.wave, envelope, 5. * dt);
        }
    }
}

#[cfg(any(feature = "gpu", test))]
fn joint(p: Vec3, rot: Vec3) -> Mat4 {
    Mat4::from_rotation_translation(Quat::from_euler(EulerRot::YXZ, rot.y, rot.x, rot.z), p)
}

#[cfg(any(feature = "gpu", test))]
impl Motion {
    /// Torso, head, paired shoulders, thighs, forearms and boots. Distant and legacy models use only the root.
    pub fn pose(&self, eye: Vec3, articulated: bool, out: &mut [Mat4]) {
        let root = Mat4::from_rotation_translation(
            Quat::from_rotation_y(-self.sample.yaw),
            self.sample.feet - eye,
        );
        if out.len() == 1 {
            out[0] = root;
            return;
        }
        let zombie = self.sample.kind == super::Kind::Zombie;
        let swing = self.phase.sin() * self.stride;
        let inhale = self.breath.sin();
        let transfer = self.phase.cos() * self.stride;
        let recoil = smooth(self.hurt);
        let lean = if !zombie {
            0.
        } else if articulated {
            -0.19
        } else {
            -0.105
        };
        let (torso, head) = if articulated {
            (
                joint(
                    vec3(
                        0.024 * transfer,
                        0.62 + 0.005 * inhale - 0.024 * swing.abs(),
                        0.,
                    ),
                    vec3(
                        lean + 0.009 * inhale - 0.065 * self.stride + 0.21 * recoil,
                        self.turn + 0.105 * swing,
                        -0.115 * recoil - 0.045 * transfer + 0.09 * self.turn,
                    ),
                ),
                vec3(
                    -0.7 * lean + 0.04 * self.stride
                        - 0.1 * (std::f32::consts::PI * self.hurt).sin()
                        - 0.13 * self.wave,
                    -0.78 * self.turn - 0.08 * swing,
                    if zombie { 0.13 } else { 0. } + 0.08 * recoil,
                ),
            )
        } else {
            (
                joint(
                    Vec3::Y * (0.62 + 0.005 * inhale + 0.014 * swing.abs()),
                    vec3(
                        lean + 0.009 * inhale + 0.16 * self.hurt,
                        0.055 * swing,
                        -0.08 * self.hurt,
                    ),
                ),
                vec3(
                    -lean * 0.6 + 0.08 * self.hurt,
                    -swing * 0.04,
                    if zombie { 0.065 } else { 0. },
                ),
            )
        };
        out[0] = root * torso;
        out[1] = out[0] * joint(Vec3::Y * 0.68, head);
        for (i, side) in [-1., 1.].into_iter().enumerate() {
            let forward = -side * swing;
            let pivot = vec3(side * 0.32, 0.64, 0.);
            if !articulated {
                let rest = if zombie { [0.41, 0.27][i] } else { 0. };
                out[2 + i] =
                    out[0] * joint(pivot, Vec3::X * (rest - 0.34 * forward - 0.13 * self.hurt));
                out[4 + i] = root
                    * joint(
                        vec3(side * 0.135, 0.62 + 0.058 * forward.abs(), 0.),
                        Vec3::X * (0.42 * forward),
                    );
                continue;
            }
            let wave = if i == 1 { self.wave } else { 0. };
            let rest = if zombie { [0.52, 0.32][i] } else { 0. };
            let arm = vec3(
                rest - 0.39 * forward - 0.23 * recoil,
                0.,
                side * (0.11 * self.stride + 0.19 * recoil + if zombie { 0.12 } else { 0. }),
            );
            out[2 + i] = out[0] * joint(pivot, arm.lerp(vec3(1.3, 0., 1.16), wave));
            let elbow =
                (if zombie { 0.56 } else { 0.18 }) + 0.24 * (self.stride - forward) + 0.34 * recoil;
            out[6 + i] = out[2 + i]
                * joint(
                    Vec3::NEG_Y * 0.32,
                    vec3(
                        elbow + (1.67 - elbow) * wave,
                        0.,
                        0.34 * (self.elapsed * TAU * 1.8).sin() * wave,
                    ),
                );
            // Plant the lowest edge of the rotated sole, lifting only the swinging foot.
            let lift = (-side * transfer).max(0.);
            let bend = 0.71 * lift;
            let thigh = forward * 0.43 + bend * 0.53;
            let shin = thigh - bend;
            let sole = if shin > 0. { 0.115 } else { 0.195 } * shin.sin().abs();
            let height = 0.31 * (thigh.cos() + shin.cos()) + sole + 0.078 * lift;
            out[4 + i] = root * joint(vec3(side * 0.135, height, 0.), Vec3::X * thigh);
            out[8 + i] = out[4 + i] * joint(Vec3::NEG_Y * 0.31, Vec3::NEG_X * bend);
        }
    }
}
