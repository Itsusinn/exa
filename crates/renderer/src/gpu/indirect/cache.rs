//! One 16^3 section per slot. The 8^3 ring covers the full 7x7x8 near set.
//! Shader lookups verify signed world coordinates before dereferencing a slot.
use super::*;
use exa_client_runtime::terrain::Ticket;

const COUNT: usize = 512;
const BYTES: u64 = 4096;
pub(super) const HEADER: u64 = (COUNT * 16) as u64;
pub(super) const SIZE: u64 = HEADER + COUNT as u64 * BYTES;

pub(super) fn slot(origin: [i32; 3]) -> usize {
    let [x, y, z] = origin.map(|v| v.div_euclid(16).rem_euclid(8) as usize);
    x + 8 * (z + 8 * y)
}

pub(super) struct Cache {
    pages: Box<[Option<Ticket>]>,
}

impl Cache {
    pub fn new() -> Self {
        Self {
            pages: vec![None; COUNT].into_boxed_slice(),
        }
    }

    pub fn sync(&mut self, frame: &Frame, reset: bool, mut write: impl FnMut(u64, &[u8])) -> usize {
        let changes = &frame.changes;
        if !reset
            && changes.unloaded.is_empty()
            && !changes
                .installed
                .iter()
                .any(|t| matches!(t, Ticket::Near { .. }))
        {
            return 0;
        }
        if reset {
            self.pages.fill(None);
        }
        let mut tags = [[0i32; 4]; COUNT];
        let mut dirty = reset;
        let mut uploaded = 0;
        for r in frame.near_sections() {
            let Ticket::Near { origin, .. } = r.ticket else {
                continue;
            };
            let i = slot(origin);
            if self.pages[i] != Some(r.ticket) {
                let Some(bytes) = frame.section_cells(r.ticket) else {
                    continue;
                };
                write(HEADER + i as u64 * BYTES, &bytes);
                self.pages[i] = Some(r.ticket);
                dirty = true;
                uploaded += 1;
            }
            tags[i] = [origin[0], origin[1], origin[2], 1];
        }
        for (page, tag) in self.pages.iter_mut().zip(&tags) {
            if tag[3] == 0 && page.take().is_some() {
                dirty = true;
            }
        }
        if dirty {
            write(0, bytemuck::cast_slice(&tags));
        }
        uploaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signed_slots_fit_every_resident_section_and_header() {
        for x in -8..8 {
            for z in -8..8 {
                let mut seen = [false; COUNT];
                for i in 0..7 {
                    for j in 0..7 {
                        for k in 0..8 {
                            let p = [x + i, k, z + j].map(|v| v * 16);
                            let index = slot(p);
                            assert!(!std::mem::replace(&mut seen[index], true));
                            assert!(HEADER + (index as u64 + 1) * BYTES <= SIZE);
                            assert_eq!(slot([p[0] - 128, p[1], p[2] + 128]), index);
                        }
                    }
                }
            }
        }
    }
}
