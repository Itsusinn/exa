//! Compare successive cuts of the static forest, including obscured parents.
use crate::{probes::resource, reference::View};
use anyhow::{ensure, Result};
use exa_render_scene::{Batch, Frame, Key, Manifest};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Forest {
    parents: BTreeSet<usize>,
    tags: Vec<u32>,
    pose: Option<([f32; 3], f32, f32)>,
    pub refinements: usize,
    pub direct: usize,
}

#[derive(Default, Serialize)]
pub struct Transition {
    // Old parent ID -> complete set of replacing descendants.
    children: BTreeMap<usize, BTreeSet<usize>>,
    coarser: BTreeMap<usize, usize>,
    direct_pixels: usize,
    to_clear: usize,
    ground_to_clear: usize,
    missing_ground_column: usize,
    first_ground_loss: Option<([usize; 2], u32, [f64; 3])>,
    example: Option<[u32; 4]>,
}

fn span(m: &Manifest, id: usize) -> ([i32; 2], i32) {
    let Key::Far { origin, stride, .. } = m.resources[id].key else {
        unreachable!()
    };
    (origin, 16 * i32::from(stride))
}

impl Forest {
    pub fn observe(
        &mut self,
        m: &Manifest,
        f: &Frame,
        b: &Batch,
        v: &View,
        tags: &[[u8; 4]],
    ) -> Result<Transition> {
        let mut t = Transition::default();
        let far = b
            .visible
            .iter()
            .copied()
            .filter(|&id| matches!(m.resources[id].key, Key::Far { .. }))
            .collect::<BTreeSet<_>>();
        for &old in self.parents.difference(&far) {
            let (p, s) = span(m, old);
            let mut area = 0;
            for &new in &far {
                let (q, d) = span(m, new);
                if d >= s && p.map(|x| x.div_euclid(d) * d) == q {
                    t.coarser.insert(old, new);
                } else if d < s && q.map(|x| x.div_euclid(s) * s) == p {
                    t.children.entry(old).or_default().insert(new);
                    area += d * d;
                }
            }
            // Scene::audit already excluded overlapping selections.
            ensure!(
                area == if t.coarser.contains_key(&old) {
                    0
                } else {
                    s * s
                },
                "lost parent {old}"
            );
        }
        let pose = (f.eye, f.yaw, f.pitch);
        if self.pose == Some(pose) && (!t.children.is_empty() || !t.coarser.is_empty()) {
            for (i, (&before, &raw)) in self.tags.iter().zip(tags).enumerate() {
                if before == 0 {
                    continue;
                }
                let after = u32::from_le_bytes(raw);
                let id = resource(before);
                if after == 0 {
                    t.to_clear += 1;
                    if let Some(g) = v.ground(i) {
                        t.ground_to_clear += 1;
                        t.first_ground_loss.get_or_insert((
                            [i % v.width, i / v.width],
                            before,
                            g.to_array(),
                        ));
                        let p = [g.x.floor() as i32, g.z.floor() as i32];
                        let covered=far.iter().any(|&new|{
                            let (o,d)=span(m,new);
                            p.map(|x|x.div_euclid(d)*d)==o
                        }) || b.visible.iter().filter(|&&new|matches!(m.resources[new].key,Key::Near{origin:[x,_,z],..} if [x,z]==p.map(|x|x.div_euclid(16)*16)) && !b.fallback.contains(&new)).count()==8;
                        t.missing_ground_column += usize::from(!covered);
                    }
                } else if t
                    .children
                    .get(&id)
                    .is_some_and(|ids| ids.contains(&resource(after)))
                {
                    t.direct_pixels += 1;
                    t.example.get_or_insert([
                        (i % v.width) as u32,
                        (i / v.width) as u32,
                        before,
                        after,
                    ]);
                }
            }
        }
        self.tags = tags.iter().copied().map(u32::from_le_bytes).collect();
        self.parents = far.into_iter().filter(|&id| span(m, id).1 > 16).collect();
        self.pose = Some(pose);
        self.refinements += t.children.len();
        self.direct += t.direct_pixels;
        Ok(t)
    }
}
