use super::*;
use exa_client_runtime::{Destination, Frame, Host};
use exa_protocol::CharacterLife;
use exa_protocol::{
    frontier::ground::{GroundPage, MAX_ITEMS, PAGE_SIZE},
    WorldClock, BANDAGE, FIELD_SUPPLIES,
};
use fixture::{rows, World, BODY, FIRST};
use std::collections::BTreeMap;

mod continuous;
pub(crate) mod fixture;
mod load;

fn verify(cache: &Ground, expected: &[GroundItem3d]) -> u64 {
    assert!(cache.published());
    assert_eq!(cache.len(), expected.len());
    let n: usize = cache.batches().map(|b| b.instances.len()).sum();
    assert_eq!(cache.singles().len() + n, expected.len());
    assert_eq!(n > 0, expected.len() > INLINE_LIMIT);
    let mut iter = cache.ordered();
    let mut digest = 0_u64;
    for row in expected {
        let (key, item) = iter.next().unwrap();
        let visual = if row.item_id.starts_with("legacy:") {
            "unknown"
        } else {
            &row.item_id
        };
        assert_eq!(key, visual);
        assert_eq!(item.id, row.id);
        assert_eq!(
            item.position.map(f32::to_bits),
            row.position.map(f32::to_bits)
        );
        assert_eq!(cache.get(row.id), Some((key, item)));
        for word in [item.id]
            .into_iter()
            .chain(item.position.map(f32::to_bits))
            .chain(key.bytes().map(u32::from))
        {
            digest = digest.rotate_left(7).wrapping_mul(31) ^ u64::from(word);
        }
    }
    assert!(iter.next().is_none());
    digest
}

fn buffers(cache: &Ground) -> BTreeMap<String, Vec<Instance>> {
    cache
        .batches()
        .map(|b| (b.kind.clone(), b.instances.clone()))
        .collect()
}

#[test]
fn pages_stay_private_and_bad_order_clears_old_view() {
    let mut cache = Ground::default();
    let mut w = World::new(1, 1);
    let data = rows(PAGE_SIZE + 1, true);
    w.stage(&data, &mut cache);
    w.paged(data.len());
    cache.update(&w.frame().render());
    verify(&cache, &data);
    let page = GroundPage::from_slice(1, FIRST, &data, PAGE_SIZE).unwrap();
    assert!(w.model.receive_ground_page(1, page.clone()).is_err());
    cache.update(&w.frame().render());
    assert!(!cache.published() && cache.is_empty());
    let mut fresh = World::new(2, 1);
    assert!(fresh.model.receive_ground_page(2, page).is_err());
    cache.update(&fresh.frame().render());
    assert!(!cache.published() && fresh.model.ground_items().is_empty());
}

#[test]
fn threshold_both_directions_and_disappearance_across_layouts() {
    let mut w = World::new(1, 1);
    let mut cache = Ground::default();
    let mut data = rows(1026, true);
    for (i, row) in data.iter_mut().enumerate() {
        if i < 2 {
            row.position = BODY;
        }
        if i > 0 && row.item_id == BANDAGE {
            row.item_id = "exa:stone".into();
        }
    }
    w.stage(&data, &mut cache);
    w.paged(data.len());
    cache.update(&w.frame().render());
    verify(&cache, &data);
    assert_eq!(cache.batches().count(), 4);
    let before = cache.revision();
    let candidates = cache.candidates(&w.frame().render()).unwrap();
    assert_eq!(candidates.len(), 2);
    w.delta(vec![data[0].id]);
    assert!(cache.candidates(&w.frame().render()).is_none());
    cache.update(&w.frame().render());
    verify(&cache, &data[1..]);
    assert_eq!(cache.batches().count(), 3);
    let Drops::Patch(patches) = cache.changes_since(Some(before)).drops else {
        panic!("bandage batch should be removed");
    };
    assert_eq!(patches.len(), 1);
    assert_eq!((patches[0].kind.as_str(), patches[0].len), (BANDAGE, 0));
    assert_eq!(cache.disappeared(&candidates[0]), Some(true));
    assert_eq!(cache.disappeared(&candidates[1]), Some(false));
    let previous = cache.revision();
    w.inline(&data[2..]);
    cache.update(&w.frame().render());
    verify(&cache, &data[2..]);
    assert_eq!(cache.changes_since(Some(previous)).drops, Drops::Replace);
    assert_eq!(cache.disappeared(&candidates[1]), Some(true));
    assert_eq!(cache.singles().len(), 1024);
    w.inline(&data[2..]);
    assert_eq!(cache.update(&w.frame().render()), Work::default());

    // A connection cannot insert rows. Switch sources for reverse changes and move the same ID.
    for n in [1025, 1026] {
        let mut next = World::new(n as u64, 1);
        data[0].position[0] += 1.;
        next.stage(&data[..n], &mut Ground::default());
        next.paged(n);
        let last = cache.revision();
        cache.update(&next.frame().render());
        assert_eq!(cache.changes_since(Some(last)).drops, Drops::Replace);
        verify(&cache, &data[..n]);
        assert_eq!(cache.disappeared(&candidates[1]), None);
    }
    let mut empty = World::new(3, 1);
    empty.inline(&[]);
    cache.update(&empty.frame().render());
    verify(&cache, &[]);
}

#[test]
fn patch_replay_empty_delta_and_skipped_versions() {
    let mut cache = Ground::default();
    let mut w = World::new(7, 1);
    let data = rows(2000, true);
    w.stage(&data, &mut cache);
    w.paged(data.len());
    cache.update(&w.frame().render());
    let first = cache.revision();
    let ptr = cache.batches().next().unwrap().instances.as_ptr();
    w.delta(vec![]);
    assert_eq!(cache.update(&w.frame().render()), Work::default());
    assert_eq!(cache.revision(), first);
    assert_eq!(cache.batches().next().unwrap().instances.as_ptr(), ptr);
    assert_eq!(cache.changes_since(Some(first)).drops, Drops::Keep);

    let mut replica = buffers(&cache);
    let ids = [0, 1995, 1, 1999, 768, 999].map(|i| data[i].id);
    w.delta(ids.to_vec());
    let work = cache.update(&w.frame().render());
    assert_eq!((work.built, work.removed), (0, ids.len()));
    assert!((1..=12 * ids.len()).contains(&work.compared));
    let Drops::Patch(edits) = cache.changes_since(Some(first)).drops else {
        panic!("update only slots affected by removals");
    };
    for edit in edits {
        let batch = replica.get_mut(&edit.kind).unwrap();
        if let Some(write) = edit.write {
            batch[edit.index] = write;
        }
        batch.truncate(edit.len);
    }
    assert_eq!(buffers(&cache), replica);
    verify(&cache, w.model.ground_items());
    assert_eq!(cache.changes_since(None).drops, Drops::Replace);
    w.delta(vec![data[5].id]);
    cache.update(&w.frame().render());
    assert_eq!(cache.changes_since(Some(first)).drops, Drops::Replace);
    let last = cache.revision();
    for _ in 0..2 {
        w.delta(w.model.ground_items()[..16].iter().map(|r| r.id).collect());
    }
    assert_eq!(
        cache.update(&w.frame().render()).built,
        w.model.ground_items().len()
    );
    assert_eq!(cache.changes_since(Some(last)).drops, Drops::Replace);
    verify(&cache, w.model.ground_items());
}

#[test]
fn skipped_updates_preserve_order_and_replay_across_repeated_deletions() {
    let mut w = World::new(1, 1);
    let mut cache = Ground::default();
    let mut data = rows(4096, true);
    w.stage(&data, &mut cache);
    w.paged(data.len());
    cache.update(&w.frame().render());
    let mut replica = buffers(&cache);
    for step in 0..128 {
        let previous = cache.revision();
        for side in 0..2 {
            let mut ids = Vec::new();
            for i in 0..8 {
                let index = match (step + side + i) % 4 {
                    0 => 0,
                    1 => data.len() - 1,
                    2 => data.len() / 2,
                    _ => (step * 173 + i * 19 + side) % data.len(),
                };
                ids.push(data.remove(index).id);
            }
            ids.reverse();
            w.delta(ids);
            w.delta(vec![]);
        }
        let work = cache.update(&w.frame().render());
        assert_eq!((work.built, work.removed), (0, 16));
        assert!(work.compared <= 16 * 13);
        let Drops::Patch(edits) = cache.changes_since(Some(previous)).drops else {
            panic!("Skipped pickups must preserve incremental updates");
        };
        for edit in edits {
            let batch = replica.get_mut(&edit.kind).unwrap();
            if let Some(write) = edit.write {
                batch[edit.index] = write;
            }
            batch.truncate(edit.len);
        }
        assert_eq!(buffers(&cache), replica);
        assert_eq!(w.model.ground_items(), data);
        verify(&cache, &data);
    }
}

#[test]
fn bags_death_successor_and_disconnect_do_not_reuse_observations() {
    let mut w = World::new(8, 1);
    let data = rows(1, false);
    let mut cache = Ground::default();
    w.inline(&data);
    cache.update(&w.frame().render());
    let old = cache.revision();
    let seen = cache
        .candidates(&w.frame().render())
        .unwrap()
        .pop()
        .unwrap();
    w.bags.push(RemainsView {
        id: 1,
        position: BODY,
        stacks: 2,
        reachable: true,
    });
    w.inline(&data);
    assert_eq!(cache.update(&w.frame().render()), Work::default());
    let changes = cache.changes_since(Some(old));
    assert_eq!(changes.drops, Drops::Keep);
    assert!(changes.replace_remains);
    assert_eq!(cache.remains(), w.bags);
    w.inline(&[]);
    cache.update(&w.frame().render());
    assert_eq!(cache.disappeared(&seen), Some(true));
    assert_eq!(cache.remains(), w.bags);
    w.life.died_at = Some(WorldClock::default());
    w.inline(&[]);
    cache.update(&w.frame().render());
    assert_eq!(cache.disappeared(&seen), None);
    assert!(cache.candidates(&w.frame().render()).is_none());
    let dead = cache.revision();
    w.life = CharacterLife {
        generation: 2,
        died_at: None,
    };
    w.inline(&[]);
    cache.update(&w.frame().render());
    assert_eq!(cache.changes_since(Some(dead)).drops, Drops::Replace);
    let alive = cache.revision();
    cache.update(
        &Frame {
            connected: false,
            ..w.frame()
        }
        .render(),
    );
    assert!(!cache.published() && cache.remains().is_empty());
    assert!(cache.changes_since(Some(alive)).replace_remains);
    let mut rejoined = World::new(9, 1);
    rejoined.inline(&data);
    cache.update(&rejoined.frame().render());
    verify(&cache, &data);
    assert_eq!(cache.disappeared(&seen), None);
}

#[test]
fn feedback_uses_exact_names_and_strict_radius_with_ambiguity_limit() {
    let mut w = World::new(1, 1);
    let mut cache = Ground::default();
    let mut data = rows(18, false);
    data[1].item_id = "legacy:铁片".into();
    data[17].position[1] += 2.;
    w.inline(&data);
    cache.update(&w.frame().render());
    assert!(cache.candidates(&w.frame().render()).is_none());
    assert_eq!(cache.len(), 18);
    w.inline(&data[1..]);
    cache.update(&w.frame().render());
    let nearby = cache.candidates(&w.frame().render()).unwrap();
    assert_eq!(nearby.len(), MAX_CANDIDATES);
    assert!(
        nearby[0].item_id == "legacy:铁片",
        "Legacy item identifier changed"
    );
    assert!(nearby[0].label == "铁片", "Legacy item label changed");
    assert_eq!(cache.get(nearby[0].instance.id).unwrap().0, "unknown");
}

#[test]
fn host_demo_and_reused_session_player_and_tick() {
    let mut cache = Ground::default();
    let mut host = Host::default();
    host.enter(Destination::Demo);
    cache.update(&host.frame().render());
    verify(&cache, host.frame().world.ground_items());
    assert_eq!(cache.len(), 1);
    assert_eq!(cache.update(&host.frame().render()).built, 0);
    host.disconnect();
    cache.update(&host.frame().render());
    assert!(cache.is_empty() && !cache.published());

    let mut w = World::new(1, 1);
    w.inline(&rows(1, false));
    cache.update(&w.frame().render());
    let first = cache.revision();
    cache.update(
        &Frame {
            generation: 13,
            ..w.frame()
        }
        .render(),
    );
    assert_ne!(first, cache.revision());
    let mut other = World::new(1, 2);
    let data = rows(1, true);
    other.inline(&data);
    cache.update(
        &Frame {
            generation: 13,
            ..other.frame()
        }
        .render(),
    );
    verify(&cache, &data);
    cache.update(
        &Frame {
            frontier_source: Some(2),
            ..other.frame()
        }
        .render(),
    );
    assert!(cache.is_empty() && !cache.published());
}

#[test]
fn full_protocol_limit_keeps_coincident_and_scattered_items() {
    assert_eq!(std::mem::size_of::<Instance>(), 16);
    for mixed in [false, true] {
        let mut w = World::new(1, 1);
        let mut cache = Ground::default();
        let data = rows(MAX_ITEMS, mixed);
        w.stage(&data, &mut cache);
        w.paged(data.len());
        assert_eq!(cache.update(&w.frame().render()).built, MAX_ITEMS);
        verify(&cache, &data);
        assert_eq!(cache.batches().count(), if mixed { 4 } else { 1 });
        w.delta(vec![data[0].id]);
        cache.update(&w.frame().render());
        verify(&cache, &data[1..]);
    }
}
