use anyhow::{ensure, Context, Result};
use exa_render_scene::{Batch, Coverage, Frame, Key, Level, Manifest};
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub struct Event {
    pub start: usize,
    pub hit: usize,
    pub facts: Value,
}

// A face on a section boundary changes the neighbour's mesh too.
fn affected(voxel: [i32; 3]) -> Vec<[i32; 3]> {
    let origin = voxel.map(|v| v.div_euclid(16) * 16);
    let mut sections = vec![origin];
    for axis in 0..3 {
        let mut next = origin;
        next[axis] += match voxel[axis].rem_euclid(16) {
            0 => -16,
            15 => 16,
            _ => continue,
        };
        if (0..128).contains(&next[1]) {
            sections.push(next);
        }
    }
    sections.sort();
    sections
}

fn selected(m: &Manifest, b: &Batch, origin: [i32; 3]) -> Result<usize> {
    let mut ids = b
        .visible
        .iter()
        .copied()
        .filter(|&id| matches!(m.resources[id].key,Key::Near{origin:o,..} if o==origin));
    let id = ids.next().context("missing edited section")?;
    ensure!(
        ids.next().is_none() && !b.fallback.contains(&id),
        "ambiguous edited selection"
    );
    Ok(id)
}

fn replacement(old: usize, steps: impl Iterator<Item = (usize, bool)>) -> Result<(usize, usize)> {
    let mut first = None;
    let mut last = old;
    for (i, (id, received)) in steps.enumerate() {
        ensure!(id >= last, "stale edited section");
        if id != last {
            ensure!(received, "edited section predates edit");
            first.get_or_insert((i, id));
        }
        last = id;
    }
    first.context("edit never selected")
}

fn edit(m: &Manifest, start: usize, prior: &Batch, f: &Frame) -> Result<Event> {
    let edit = f.edit.as_ref().context("edit")?;
    let mut sections = Vec::new();
    let mut hit = 0;
    for origin in affected(edit.voxel) {
        let old = selected(m, prior, origin)?;
        let mut uploads = BTreeSet::new();
        let mut steps = Vec::new();
        for b in &f.batches {
            uploads.extend(b.upload.iter().copied());
            let id = selected(m, b, origin)?;
            steps.push((id, uploads.contains(&id)));
        }
        let (first, new) = replacement(old, steps.into_iter())?;
        hit = hit.max(first);
        sections.push(
            json!({"origin":origin,"old":old,"new":new,"first_batch":first,
            "old_key":m.resources[old].key,"new_key":m.resources[new].key}),
        );
    }
    Ok(Event {
        start,
        hit: start + hit,
        facts: json!({"kind":"edit","edit":edit,"sections":sections}),
    })
}

// Cut::measure in the fresh C audit has already reconstructed both counts from
// the exact selection (including empty receipts). Check the square around the eye.
fn forest(c: &Coverage, center: [i32; 2], eye: [f32; 3]) -> (bool, bool) {
    let inside = center.into_iter().zip([eye[0], eye[2]]).all(|(column, x)| {
        let offset = x - (column.div_euclid(32) * 512) as f32;
        (0.0..=512.0).contains(&offset)
    });
    let covered = inside
        && c.roots_covered == 81
        && c.roots_total == c.roots_covered
        && c.covered_columns == 81 * 32 * 32
        && c.columns_total == c.covered_columns;
    (
        covered,
        covered
            && c.wanted > 0
            && c.uploaded == c.wanted
            && c.received == c.wanted
            && c.staged == 0
            && c.outdated == 0
            && c.level == Some(Level::Full),
    )
}

pub fn derive(m: &Manifest) -> Result<Vec<Event>> {
    let mut events = Vec::new();
    let mut found = [false; 2];
    let mut live = BTreeSet::new();
    let mut offset = 0;
    let mut previous: Option<&Frame> = None;
    let mut edits = 0;
    let mut reconnects = 0;
    for f in &m.frames {
        if let Some(prev) = previous {
            if f.session != prev.session {
                let released = f.batches[0]
                    .release
                    .iter()
                    .copied()
                    .collect::<BTreeSet<_>>();
                ensure!(
                    !live.is_empty() && live.is_subset(&released),
                    "old session not retired"
                );
                events.push(Event {
                    start: offset,
                    hit: offset,
                    facts: json!({"kind":"reconnect",
                    "invalidated":live.len(),"previous_session":prev.session}),
                });
                reconnects += 1;
            }
            if f.edit.is_some() {
                events.push(edit(
                    m,
                    offset,
                    prev.batches.last().context("prior selection")?,
                    f,
                )?);
                edits += 1;
            }
        }
        for b in &f.batches {
            live.extend(b.upload.iter().copied());
            for id in &b.release {
                live.remove(id);
            }
            if f.name.starts_with("forest") {
                let (covered, ready) = forest(&b.coverage, f.center, f.eye);
                for (i, (kind, yes)) in [("forest_2048m", covered), ("forest_ready", ready)]
                    .into_iter()
                    .enumerate()
                {
                    if yes && !found[i] {
                        found[i] = true;
                        events.push(Event {
                            start: 0,
                            hit: offset,
                            facts: json!({"kind":kind,"coverage":b.coverage}),
                        });
                    }
                }
            }
            offset += 1;
        }
        previous = Some(f);
    }
    ensure!(
        found == [true, true] && edits == 2 && reconnects == 1,
        "missing route events"
    );
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundary_needs_both_and_no_reversion() {
        assert_eq!(affected([-1, 108, 8]), vec![[-16, 96, 0], [0, 96, 0]]);
        assert_eq!(affected([16, 108, 8]), affected([15, 108, 8]));
        let check = |a: Vec<_>| replacement(2, a.into_iter());
        assert_eq!(check(vec![(2, false), (4, true)]).unwrap(), (1, 4));
        assert!(check(vec![(4, true), (2, false)]).is_err());
        assert!(check(vec![(4, false)]).is_err());
        assert!(check(vec![(2, false)]).is_err());
    }
    #[test]
    fn full_area_and_target_handoff_are_distinct() {
        let mut c = Coverage {
            roots_total: 81,
            roots_covered: 81,
            columns_total: 82944,
            covered_columns: 82944,
            level: Some(Level::Full),
            ..Default::default()
        };
        let check = |c: &Coverage| forest(c, [-1, 0], [-0.5, 0., 0.5]);
        assert_eq!(check(&c), (true, false));
        c.wanted = 1;
        c.received = 1;
        assert_eq!(check(&c), (true, false));
        c.uploaded = 1;
        assert_eq!(check(&c), (true, true));
        c.covered_columns -= 1;
        assert_eq!(check(&c), (false, false));
    }
}
