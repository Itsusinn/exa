use super::*;
impl Manifest {
    pub(super) fn check_header(&self) -> Result<()> {
        ensure!(
            matches!(self.version, LEGACY_VERSION | VERSION) && self.geometry_bytes <= MAX_BYTES,
            "unsupported version or size"
        );
        ensure!(
            self.capture
                .strip_prefix("sha256-")
                .is_some_and(valid_digest)
                && valid_digest(&self.gallery_sha256)
                && valid_digest(&self.geometry_sha256),
            "invalid source or geometry digest"
        );
        ensure!(
            self.hz == 30
                && self.viewport == [1280, 800]
                && self.clip == [0.05, 2048.]
                && self.front == "cw"
        );
        Ok(())
    }
    pub(super) fn validate(&self, data: &[u8]) -> Result<()> {
        let mut offset = 0;
        for (i, s) in self.surfaces.iter().enumerate() {
            ensure!(s.offset == offset, "bad offset");
            let p = s.planes(data).context("surface out of range")?;
            p.check(s).with_context(|| format!("surface {i}"))?;
            offset += s.byte_len().context("overflow")?;
        }
        ensure!(offset == data.len());
        self.schedule()
    }
}

fn scalar(bytes: &[u8]) -> f32 {
    f32::from_le_bytes(bytes[..4].try_into().unwrap())
}

fn vector(bytes: &[u8], i: usize) -> [f32; 3] {
    std::array::from_fn(|k| scalar(&bytes[12 * i + 4 * k..]))
}
impl Planes<'_> {
    fn check(&self, s: &Surface) -> Result<()> {
        ensure!(
            (3..=131072).contains(&s.vertices)
                && (3..=196608).contains(&s.indices)
                && s.indices.is_multiple_of(3)
        );
        if let Material::Industrial {
            name,
            albedo_linear,
            metallic,
            roughness,
        } = &s.material
        {
            ensure!(
                (1..=64).contains(&name.len())
                    && !name.chars().any(char::is_control)
                    && albedo_linear[3] == 1.
                    && albedo_linear
                        .iter()
                        .chain([metallic, roughness])
                        .all(|x| (0.0..=1.).contains(x)),
                "material range"
            );
        } else {
            ensure!(
                s.vertices.is_multiple_of(4) && s.indices == s.vertices / 4 * 6,
                "expected terrain quads"
            );
        }
        for (plane, min, max) in [
            (self.positions, -32768., 32768.),
            (self.uv, -16., 16.),
            (self.colors, 0., 1.),
            (self.uv2, 0., 14.),
        ] {
            ensure!(
                plane
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|b| (min..=max).contains(&scalar(b))),
                "attribute range"
            );
        }
        for i in 0..s.vertices {
            let [x, y, z] = vector(self.normals, i);
            ensure!((x * x + y * y + z * z - 1.).abs() < 0.001, "bad normal");
        }
        for t in self.indices.as_chunks::<12>().0 {
            let idx: [usize; 3] = std::array::from_fn(|k| {
                u32::from_le_bytes(t[k * 4..k * 4 + 4].try_into().unwrap()) as usize
            });
            ensure!(idx.iter().all(|&i| i < s.vertices), "bad index");
            let [a, b, c] = idx.map(|i| vector(self.positions, i));
            let [x, y, z] = std::array::from_fn(|i| b[i] - a[i]);
            let [u, v, w] = std::array::from_fn(|i| c[i] - a[i]);
            let cross = [y * w - z * v, z * u - x * w, x * v - y * u];
            let mut dot = 0.;
            for i in idx {
                let normal = vector(self.normals, i);
                for k in 0..3 {
                    dot += cross[k] * normal[k];
                }
            }
            ensure!(dot < 0., "invalid clockwise triangle");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_offsets_counts_normals_and_front() -> Result<()> {
        let mut s = Surface {
            offset: 0,
            vertices: 3,
            indices: 3,
            material: Material::Industrial {
                name: "metal".into(),
                albedo_linear: [1.; 4],
                metallic: 1.,
                roughness: 0.5,
            },
        };
        let mut data = Vec::new();
        for x in [
            0f32, 0., 0., 0., 1., 0., 1., 0., 0., 0., 0., 1., 0., 0., 1., 0., 0., 1., 0., 0., 0.,
            1., 1., 0.,
        ] {
            data.extend(x.to_le_bytes());
        }
        for i in [0u32, 1, 2] {
            data.extend(i.to_le_bytes());
        }
        s.planes(&data).unwrap().check(&s)?;
        data[104] = 3;
        assert!(s.planes(&data).unwrap().check(&s).is_err());
        data[104] = 1;
        data[100] = 2;
        assert!(s.planes(&data).unwrap().check(&s).is_err());
        data[100] = 1;
        data[104] = 2;
        data[36..40].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(s.planes(&data).unwrap().check(&s).is_err());
        s.offset = 1;
        assert!(s.planes(&data).is_none());
        s.offset = usize::MAX;
        assert!(s.planes(&data).is_none());
        s.vertices = usize::MAX;
        assert!(s.byte_len().is_none());
        Ok(())
    }
}
