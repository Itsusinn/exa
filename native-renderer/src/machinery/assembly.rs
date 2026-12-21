use super::*;

impl Shape {
    pub(super) fn pump_frame(&self) -> Mat3 {
        match self.axis {
            1 => Mat3::from_cols(Y, Z, X),
            2 => Mat3::from_cols(Z, X, Y),
            _ => I,
        }
    }

    pub(super) fn mount(&self) -> Option<Mount> {
        let mut normal = -Z;
        let (position, shoe_depth) = match self.kind {
            K::Pump | K::Valve => {
                if self.axis != 0 {
                    normal = -X;
                }
                let (offset, reach) = match (self.kind, self.axis) {
                    (K::Pump, 2) => (0.296, 0.0),
                    (K::Pump, _) => (0.294, 0.035),
                    (_, 2) => (0.235, 0.05),
                    _ => (0.207, 0.05),
                };
                (C + normal * offset, reach)
            }
            K::HeatExchanger => (v(1.0, 0.5, 0.205), 0.064),
            K::Condenser | K::Reboiler => (
                v(
                    1.5,
                    1.0,
                    if self.kind == K::Condenser {
                        0.83
                    } else {
                        0.78
                    },
                ),
                0.035,
            ),
            K::Column | K::RefluxColumn | K::Tank | K::Vessel => {
                let center = self.size[0] as f32 * 0.5;
                let radius = center - 0.13;
                let (s, c) = (0.48 / radius).asin().sin_cos();
                normal = v(s, 0.0, -c);
                let y = if self.kind.is_column() { 1.31 } else { 1.61 };
                (v(center, y, center) + normal * (radius + 0.01), 0.0)
            }
            _ => return None,
        };
        Some(Mount {
            position,
            basis: Mat3::from_cols(Y.cross(normal), Y, normal),
            shoe_depth,
        })
    }
}

impl Builder<'_> {
    pub(super) fn assemble(&mut self, s: &Shape) -> Result<()> {
        let kind = s.kind;
        let one = Vec3::ONE;
        match kind {
            K::Tank | K::Vessel | K::Column | K::RefluxColumn => self.vessel(s)?,
            K::Pump | K::Valve | K::PipeRack => {
                let (name, f) = match kind {
                    K::PipeRack => (
                        "pipe_rack",
                        if s.axis == 2 {
                            Mat3::from_cols(-Z, Y, X)
                        } else {
                            I
                        },
                    ),
                    K::Pump => ("pump", s.pump_frame()),
                    _ => ("valve", s.pump_frame()),
                };
                self.part(name, C - f * C, one, f, None)?;
                if self.v5 && kind == K::PipeRack {
                    for side in [-0.4, 0.4] {
                        self.block(
                            C + f * v(side, -0.475, 0.0),
                            v(0.099, 0.046, 0.198),
                            self.steel,
                            f,
                        );
                    }
                }
            }
            K::HeatExchanger => {
                self.part("heat_exchanger", Vec3::ZERO, one, I, None)?;
                if self.v5 {
                    for x in [0.26, 1.74] {
                        for z in [0.36, 2.64] {
                            self.block(v(x, 0.172, z), v(0.118, 0.042, 0.29), self.steel, I);
                            self.disc(
                                v(x + if x < 1.0 { 0.041 } else { -0.041 }, 0.198, z),
                                Y,
                                0.016,
                                0.012,
                                6,
                                self.graphite,
                            );
                        }
                    }
                }
            }
            K::Condenser | K::Reboiler => {
                let (name, skin) = if kind == K::Condenser {
                    ("condenser", 2.15)
                } else {
                    ("reboiler", 2.2)
                };
                self.part(name, Vec3::ZERO, one, I, None)?;
                self.part("gauge", v(1.5, 1.25, 0.87), one, I, None)?;
                if self.v5 {
                    let face = v(1.5, 1.0, skin);
                    self.disc(face, Z, 0.235, 0.105, 24, self.graphite);
                    self.disc(face + Z * 0.055, Z, 0.165, 0.032, 20, self.steel);
                    self.bolts(face + Z * 0.055, Z, 0.2, 8, 0.023);
                }
            }
            K::Pipe | K::Tee => self.part("pipe_joint", C, one, I, None)?,
            K::Cable => self.junction(),
            K::Generator => self.generator(),
            K::WaterIntake => self.intake(),
            K::WaterPurifier => self.purifier(),
        }
        for p in &s.ports {
            self.nozzle(s, p)?;
        }
        Ok(())
    }

    fn nozzle(&mut self, s: &Shape, p: &Port) -> Result<()> {
        let at = p.position();
        let axis = -Vec3::from_array(p.normal.map(|x| x as f32));
        let f = along(axis);
        let joint = matches!(s.kind, K::Pipe | K::Tee);
        let length = match s.kind {
            K::Tank | K::Vessel | K::Column | K::RefluxColumn => f32::from_bits(s.neck_bits),
            K::Pipe | K::Tee => 0.5,
            _ => 0.3,
        };
        self.part("pipe_shaft", at, v(length, 1.0, 1.0), f, None)?;
        self.part("port_flange", at, Vec3::ONE, f, None)?;
        if self.v5 {
            self.disc(at + axis * 0.121, axis, 0.096, 0.012, 20, self.graphite);
            if joint {
                self.disc(at + axis * 0.354, axis, 0.102, 0.052, 16, self.steel);
                self.disc(at + axis * 0.387, axis, 0.097, 0.014, 16, self.graphite);
            } else if matches!(s.kind, K::Pump | K::Valve) {
                self.disc(at + axis * 0.164, axis, 0.116, 0.053, 6, self.steel);
            }
        }
        if joint {
            return Ok(());
        }
        let paint = match s.kind {
            K::Tank | K::Vessel => Marine,
            K::Column | K::RefluxColumn => *[Brass, Marine, Warm, Cool, Warm]
                .get(usize::from(p.id))
                .context("unknown column port")?,
            K::Condenser | K::Reboiler if p.circuit != 1 => Marine,
            K::Reboiler => Warm,
            _ if p.circuit == 1 => Cool,
            _ => Warm,
        };
        self.part(
            "pipe_shaft",
            at + axis * 0.05,
            v(0.065, 1.12, 1.12),
            f,
            Some(paint),
        )
    }

    fn vessel(&mut self, s: &Shape) -> Result<()> {
        let center = s.size[0] as f32 * 0.5;
        let height = s.size[1] as f32;
        let origin = v(center, 0.0, center);
        let r = center - 0.13;
        let head = if s.kind == K::Tank { 0.0 } else { 0.28 };
        let shoulder = height - 0.17 - head;
        self.part("plinth", origin + Y * 0.015, v(r, 0.14, r), I, None)?;
        self.part(
            "open_shell",
            origin + Y * 0.15,
            v(r, shoulder - 0.15, r),
            I,
            None,
        )?;
        if head > 0.0 {
            self.part("dished_head", origin + Y * shoulder, v(r, head, r), I, None)?;
        }
        if s.kind == K::Vessel {
            self.part(
                "plinth",
                origin + Y * (height - 0.2),
                v(0.2, 0.19, 0.2),
                I,
                None,
            )?;
        }
        for y in [0.18, shoulder - 0.08] {
            self.part(
                "shell_band",
                origin + Y * y,
                v(r + 0.02, 0.065, r + 0.02),
                I,
                None,
            )?;
        }
        if s.kind.is_column() {
            for y in 1..s.size[1] - 1 {
                self.part(
                    "shell_band",
                    origin + Y * (y as f32 + 0.46),
                    v(r + 0.025, 0.055, r + 0.025),
                    I,
                    None,
                )?;
            }
            // Place the feed ring at the real port independently of decorative tray rings.
            let feed = s.ports.first().context("missing feed port")?.position();
            self.part(
                "shell_band",
                origin + Y * (feed.y - 0.035),
                v(r + 0.035, 0.07, r + 0.035),
                I,
                Some(Brass),
            )?;
        }
        for step in 0..s.size[1] - 1 {
            self.part(
                "ladder_metre",
                v(center, 0.2 + step as f32, center - r + 0.015),
                Vec3::ONE,
                I,
                None,
            )?;
        }
        self.part(
            "gauge",
            v(center + 0.28, 1.1, center - r + 0.089),
            Vec3::splat(0.75),
            I,
            None,
        )?;
        if !self.v5 {
            return Ok(());
        }
        self.shell(s.kind, origin, r, shoulder)
    }

    fn shell(&mut self, kind: K, origin: Vec3, r: f32, shoulder: f32) -> Result<()> {
        let courses = ((shoulder - 0.3) / 2.0).ceil() as i32;
        let pitch = (shoulder - 0.3) / courses as f32;
        for i in 0..courses {
            let y = 0.15 + i as f32 * pitch;
            if i > 0 && !kind.is_column() {
                self.part(
                    "shell_band",
                    origin + Y * y,
                    v(r + 0.008, 0.018, r + 0.008),
                    I,
                    None,
                )?;
            }
            let f = Mat3::from_rotation_y(if i % 2 == 0 { 0.58 } else { 1.02 });
            self.block(
                origin + f.z_axis * r + Y * (y + pitch * 0.5),
                v(0.022, pitch, 0.019),
                self.graphite,
                f,
            );
        }
        for i in 0..6 {
            let f = Mat3::from_rotation_y((i as f32 + 0.5) * TAU / 6.0);
            let base = origin + f.z_axis * (r - 0.028);
            self.block(base + Y * 0.035, v(0.19, 0.066, 0.1), self.steel, f);
            self.block(base + Y * 0.106, v(0.065, 0.088, 0.096), self.steel, f);
        }
        if kind.is_column() {
            for angle in [-0.33, 0.33] {
                let f = Mat3::from_rotation_y(angle);
                let mid = origin + f.z_axis * (r + 0.012) + Y * (shoulder + 0.15) * 0.5;
                self.block(mid, v(0.055, shoulder - 0.23, 0.034), self.steel, f);
            }
        }
        let outward = (-X - Z).normalize();
        let end = if kind.is_column() { shoulder as i32 } else { 2 };
        for level in (1..end).step_by(3) {
            let face = origin + outward * r + Y * level as f32;
            self.disc(face, outward, 0.15, 0.026, 20, self.graphite);
            self.disc(
                face + outward * 0.013,
                outward,
                0.085,
                0.016,
                16,
                self.steel,
            );
            self.bolts(face + outward * 0.015, outward, 0.103, 6, 0.013);
        }
        if kind == K::Vessel {
            self.bolts(origin + Y * (shoulder + 0.441), Y, 0.155, 8, 0.022);
        }
        Ok(())
    }
}
