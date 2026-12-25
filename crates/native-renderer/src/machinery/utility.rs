use super::*;
impl Builder<'_> {
    pub(super) fn junction(&mut self) {
        let center = Vec3::ONE * 0.5;
        self.block(center, Vec3::ONE * 0.35, self.graphite, I);
        for axis in WIRE_DIRECTIONS {
            self.disc(center + axis * 0.182, axis, 0.15, 0.034, 8, self.steel);
            self.disc(center + axis * 0.207, axis, 0.122, 0.038, 16, Copper);
            self.disc(center + axis * 0.226, axis, 0.082, 0.024, 16, self.graphite);
            if !self.v5 {
                continue;
            }
            self.disc(center + axis * 0.238, axis, 0.045, 0.003, 12, Copper);
            self.disc(center + axis * 0.202, axis, 0.127, 0.009, 8, self.graphite);
        }
    }
    pub(super) fn generator(&mut self) {
        self.block(v(0.5, 0.077, 0.5), v(0.87, 0.144, 0.79), self.graphite, I);
        self.block(v(0.5, 0.388, 0.5), v(0.738, 0.5, 0.688), Warm, I);
        self.block(v(0.5, 0.652, 0.5), v(0.692, 0.05, 0.64), Warm, I);
        for x in [0.102, 0.898] {
            for z in [0.15, 0.85] {
                self.disc(v(x, 0.404, z), Y, 0.033, 0.576, 12, self.steel);
                if self.v5 {
                    self.disc(v(x, 0.163, z), Y, 0.041, 0.065, 8, self.graphite);
                }
            }
            self.disc(v(x, 0.683, 0.5), Z, 0.033, 0.758, 12, self.steel);
            self.disc(v(x, 0.683, 0.5), Z, 0.036, 0.31, 12, self.graphite);
        }
        self.disc(v(0.3, 0.692, 0.34), Y, 0.097, 0.045, 12, self.graphite);
        self.disc(v(0.76, 0.788, 0.28), Y, 0.059, 0.232, 16, self.steel);
        self.disc(v(0.76, 0.93, 0.28), Y, 0.094, 0.082, 16, self.graphite);
        for sign_z in [-1.0, 1.0] {
            let outward = Z * sign_z;
            let panel = v(0.5, 0.4, 0.5) + outward * 0.353;
            self.block(panel, v(0.65, 0.36, 0.026), self.graphite, I);
            for i in 0..5 {
                self.block(
                    panel + v(-0.119, 0.056 * (i as f32 - 2.0), 0.0) + outward * 0.022,
                    v(0.339, 0.026, 0.036),
                    self.steel,
                    Mat3::from_rotation_x(0.3 * sign_z),
                );
            }
            let socket = panel + v(0.19, 0.043, 0.0) + outward * 0.018;
            self.disc(socket, outward, 0.083, 0.031, 8, Copper);
            self.disc(
                socket + outward * 0.016,
                outward,
                0.059,
                0.012,
                12,
                self.graphite,
            );
            self.block(
                panel + v(0.19, -0.096, 0.0) + outward * 0.021,
                v(0.128, 0.044, 0.023),
                Warm,
                I,
            );
            if !self.v5 {
                continue;
            }
            for dx in [-0.024, 0.024] {
                self.disc(
                    socket + X * dx + outward * 0.023,
                    outward,
                    0.009,
                    0.006,
                    8,
                    Copper,
                );
            }
            for x in [0.194, 0.806] {
                for y in [0.242, 0.558] {
                    self.disc(
                        v(x, y, 0.5) + outward * 0.368,
                        outward,
                        0.011,
                        0.008,
                        6,
                        self.steel,
                    );
                }
            }
        }
    }
    pub(super) fn intake(&mut self) {
        let center = v(0.5, 0.0, 0.49);
        self.block(v(0.5, 0.053, 0.5), v(0.786, 0.098, 0.78), self.graphite, I);
        self.disc(center + Y * 0.144, Y, 0.343, 0.104, 24, Cool);
        self.disc(center + Y * 0.305, Y, 0.228, 0.226, 20, self.graphite);
        for i in 0..16 {
            let frame = Mat3::from_rotation_y(TAU * i as f32 / 16.0);
            self.block(
                center + frame.z_axis * 0.282 + Y * 0.309,
                v(0.042, 0.228, 0.049),
                self.steel,
                frame,
            );
        }
        self.disc(center + Y * 0.422, Y, 0.316, 0.052, 24, self.steel);
        self.disc(center + Y * 0.565, Y, 0.322, 0.246, 32, Cool);
        self.disc(center + Y * 0.711, Y, 0.264, 0.06, 24, Cool);
        for x in [0.351, 0.649] {
            self.block(v(x, 0.785, 0.49), v(0.041, 0.114, 0.047), self.steel, I);
        }
        self.block(
            v(0.5, 0.831, 0.49),
            v(0.339, 0.054, 0.047),
            self.graphite,
            I,
        );
        self.disc(v(0.801, 0.562, 0.49), X, 0.116, 0.093, 16, self.steel);
        self.disc(v(0.844, 0.562, 0.49), X, 0.081, 0.012, 16, self.graphite);
        if !self.v5 {
            return;
        }
        self.disc(center + Y * 0.303, Y, 0.314, 0.028, 24, Cool);
        self.bolts(center + Y * 0.69, Y, 0.292, 8, 0.015);
    }
    pub(super) fn purifier(&mut self) {
        self.block(v(0.5, 0.461, 0.308), v(0.788, 0.894, 0.36), Marine, I);
        self.block(
            v(0.5, 0.486, 0.512),
            v(0.082, 0.702, 0.096),
            self.graphite,
            I,
        );
        self.disc(v(0.5, 0.5, 0.596), Z, 0.061, 0.132, 12, self.graphite);
        self.block(
            v(0.5, 0.776, 0.568),
            v(0.742, 0.152, 0.274),
            self.porcelain,
            I,
        );
        for x in [0.308, 0.692] {
            let axis = v(x, 0.0, 0.672);
            self.disc(axis + Y * 0.425, Y, 0.152, 0.54, 24, self.porcelain);
            self.disc(axis + Y * 0.148, Y, 0.118, 0.053, 20, self.steel);
            self.disc(axis + Y * 0.205, Y, 0.162, 0.046, 24, Cool);
            self.disc(axis + Y * 0.691, Y, 0.18, 0.102, 24, Cool);
            self.block(
                axis + v(0.0, 0.443, 0.152),
                v(0.078, 0.212, 0.012),
                if x < 0.5 { Cool } else { Marine },
                I,
            );
            if !self.v5 {
                continue;
            }
            for i in 0..12 {
                let frame = Mat3::from_rotation_y(TAU * i as f32 / 12.0);
                self.block(
                    axis + frame.z_axis * 0.18 + Y * 0.69,
                    v(0.016, 0.082, 0.014),
                    Cool,
                    frame,
                );
            }
        }
        let dial = v(0.5, 0.746, 0.787);
        self.disc(dial, Z, 0.109, 0.168, 24, self.graphite);
        self.disc(dial + Z * 0.084, Z, 0.085, 0.008, 24, self.porcelain);
        self.block(
            dial + v(0.021, 0.021, 0.09),
            v(0.012, 0.091, 0.004),
            Warm,
            Mat3::from_rotation_z(-PI / 4.0),
        );
        if !self.v5 {
            return;
        }
        for i in 0..9 {
            let frame = Mat3::from_rotation_z((i as f32 - 4.0) * PI / 6.0);
            self.block(
                dial + Z * 0.089 + frame.y_axis * 0.071,
                v(0.006, 0.014, 0.003),
                self.graphite,
                frame,
            );
        }
    }
}
