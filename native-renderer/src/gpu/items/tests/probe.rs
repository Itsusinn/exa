use super::*;
use crate::gpu::probe::{self, Reader};
pub(super) use probe::COLOR;
use std::{fs, path::PathBuf};

const SIZE: [u32; 2] = [320, 192];
const PLANE: usize = SIZE[0] as usize * SIZE[1] as usize * 4;
const CENTER: usize = PLANE / 2 + SIZE[0] as usize * 2;

#[derive(PartialEq)]
pub(super) struct Shot(Vec<u8>);

impl Shot {
    pub fn depth(&self) -> f32 {
        f32::from_le_bytes(self.0[PLANE + CENTER..][..4].try_into().unwrap())
    }

    pub fn rgb(&self) -> [u8; 3] {
        self.0[CENTER..][..3].try_into().unwrap()
    }

    pub fn covered(&self) -> usize {
        self.0[PLANE..]
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|d| **d != [0; 4])
            .count()
    }
}

pub(super) struct Probe {
    pub renderer: Renderer,
    out: PathBuf,
}

impl Probe {
    pub fn new() -> Result<Self> {
        let (renderer, out) = probe::open("EXA_M3E3_DIR", "items")?;
        Ok(Self { renderer, out })
    }

    pub fn sync(&mut self, ground: &Ground, v6: bool) -> Result<ItemUploads> {
        let s = self.renderer.update_items(ground, v6, 0.)?;
        eprintln!("v6={v6} instance_bytes={} {s:?}", s.instance_bytes());
        Ok(s)
    }

    // Check every live GPU row directly against Ground order and coordinate bits without the upload mirror.
    pub fn audit(&self, name: &str, g: &Ground) -> Result<()> {
        let cache = &self.renderer.items.cache;
        let mut groups = Vec::<(&str, Vec<([f32; 3], u64)>)>::new();
        for (key, i) in g.singles() {
            if !groups.iter().any(|(k, _)| k == key) {
                groups.push((key, Vec::new()));
            }
            let group = groups.iter_mut().find(|(k, _)| k == key).unwrap();
            group.1.push((i.position, i.id.into()));
        }
        for batch in g.batches() {
            groups.push((
                &batch.kind,
                batch
                    .instances
                    .iter()
                    .map(|i| (i.position, i.id.into()))
                    .collect(),
            ));
        }
        if !g.remains().is_empty() {
            groups.push(("", g.remains().iter().map(|b| (b.position, b.id)).collect()));
        }
        ensure!(groups.len() == cache.batches().count());
        for (index, (b, (key, expected))) in cache.batches().zip(groups).enumerate() {
            ensure!(b.kind == key && b.rows.len() == expected.len());
            let bytes = (20 * expected.len()) as u64;
            let raw = Reader::new(&self.renderer).read(bytes, |encoder, dst| {
                encoder.copy_buffer_to_buffer(&b.buffer, 0, dst, 0, bytes);
                Ok(())
            })?;
            fs::write(self.out.join(format!("{name}-{index}.bin")), &raw)?;
            eprintln!(
                "{name}-{index} key={key:?} model={:?} rows={} first={:?} last={:?}",
                b.model.key,
                expected.len(),
                expected.first(),
                expected.last()
            );
            for (slot, (r, (position, id))) in
                raw.as_chunks::<20>().0.iter().zip(expected).enumerate()
            {
                ensure!(
                    if key.is_empty() {
                        u64::from_le_bytes(r[12..].try_into()?) == id
                    } else {
                        u64::from(u32::from_le_bytes(r[12..16].try_into()?)) == id
                    },
                    "ID {key}:{slot}"
                );
                for (&word, c) in r[..12].as_chunks::<4>().0.iter().zip(position) {
                    ensure!(
                        u32::from_le_bytes(word) == c.to_bits(),
                        "position {key}:{slot}"
                    );
                }
            }
        }
        Ok(())
    }

    pub fn capture(&self, name: &str, camera: Camera, time: Option<f64>) -> Result<Shot> {
        let r = &self.renderer;

        let shot = Shot(
            Reader::new(r).capture(&self.out, name, SIZE, |encoder, c, d| {
                if let Some(t) = time {
                    let (_, draws) = r.encode_with_items(encoder, c, d, camera, SIZE, t)?;
                    let cache = &r.items.cache;
                    ensure!(draws.calls == cache.batches().count());
                    ensure!(draws.drops == cache.drops.iter().map(|b| b.rows.len()).sum::<usize>());
                    ensure!(draws.bags == cache.bags.as_ref().map_or(0, |b| b.rows.len()));
                    eprintln!("{name} {draws:?}");
                } else {
                    r.encode(encoder, c, d, camera, SIZE)?;
                }

                Ok(())
            })?,
        );
        eprintln!(
            "{name} rgb={:?} depth={} covered={}",
            shot.rgb(),
            shot.depth(),
            shot.covered()
        );
        Ok(shot)
    }
}
