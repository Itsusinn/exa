//! Scan one circular listener window and record only confirmed arrivals.
use super::*;
use std::sync::Arc;

impl Sound {
    // Keep the actual chest as the acoustic origin. For airborne swings
    // or building, project the goal to the first known support below.
    fn goal(self, terrain: &Grid, stats: &mut Stats) -> Option<[f32; 3]> {
        if self.grounded {
            return Some(self.feet);
        }
        let [x, y, z] = self.feet.map(|v| v.floor() as i32);
        for drop in 1..=i32::from(self.strength()) {
            if stats.reads == READS {
                break;
            }
            stats.reads += 1;
            match terrain.get([x, y - drop, z]) {
                AIR | WATER => continue,
                b if valid_block(b) => {
                    return Some([self.feet[0], (y - drop + 1) as f32, self.feet[2]])
                }
                _ => break,
            }
        }
        None
    }
}

impl Npcs {
    // Count by bucket length, not by iterating occupants. The circular
    // window advances by actual visits, even when an entire bucket is
    // vertically out of range. No dependence on HashMap iteration order.
    fn listeners(
        &self,
        source: [f32; 3],
        strength: u8,
        cursor: &mut usize,
        stats: &mut Stats,
    ) -> Vec<(Entity, [f32; 3])> {
        let radius = f32::from(strength);
        let buckets = self.buckets(source, radius).collect::<Vec<_>>();
        let total: usize = buckets.iter().map(|b| b.len()).sum();
        if total == 0 {
            return Vec::new();
        }
        let mut skip = *cursor % total;
        *cursor = skip;
        let mut remaining = total.min(CANDIDATES);
        let mut batch = Vec::new();
        let start = source.map(|v| v.floor() as i32);
        for bucket in buckets.iter().cycle() {
            if skip >= bucket.len() {
                skip -= bucket.len();
                continue;
            }
            for &handle in &bucket[skip..] {
                *cursor += 1;
                stats.candidates += 1;
                remaining -= 1;
                let ear = chest(self.npc(handle).body.position);
                let d: u32 = (0..3)
                    .map(|i| start[i].abs_diff(ear[i].floor() as i32))
                    .sum();
                if d < u32::from(strength) {
                    batch.push((handle, ear));
                }
                if remaining == 0 || batch.len() == acoustics::MAX_LISTENERS {
                    return batch;
                }
            }
            skip = 0;
        }
        batch
    }

    // Return the next scan offset only for a complete window. An incomplete
    // wave still yields exact strengths for resolved ears.
    pub(super) fn deliver(
        &mut self,
        (id, token): (u32, &Arc<()>),
        sound: Sound,
        mut cursor: usize,
        terrain: &Grid,
        stats: &mut Stats,
    ) -> Option<usize> {
        let source = chest(sound.feet);
        let batch = self.listeners(source, sound.strength(), &mut cursor, stats);
        if batch.is_empty() {
            return Some(cursor);
        }
        let Some(goal) = sound.goal(terrain, stats) else {
            return Some(cursor);
        };
        let ears: Vec<_> = batch.iter().map(|&(_, ear)| ear).collect();
        stats.listeners += ears.len();
        let wave = acoustics::propagate(
            terrain,
            source,
            sound.strength(),
            &ears,
            READS - stats.reads,
        )
        .expect("bounded listener batch");
        stats.reads += wave.reads;
        stats.exhausted += usize::from(wave.exhausted);
        for (handle, ear) in batch {
            if let Some(heard) = wave.heard_at(ear) {
                stats.heard += 1;
                self.world
                    .query_one_mut::<&mut Hearing>(handle)
                    .expect("indexed listener")
                    .record(
                        Sighting {
                            player: id,
                            token: token.clone(),
                            point: goal,
                            tick: sound.tick,
                        },
                        heard.strength,
                    );
            }
        }
        (!wave.exhausted).then_some(cursor)
    }
}
