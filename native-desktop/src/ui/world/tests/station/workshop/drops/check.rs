//! Keep the expected layout independent of both the item registry and batch builder.
use super::*;
use exa_native_renderer::ground::Instance;
use serde_json::json;
use std::collections::HashSet;

pub(super) fn expected(total: usize, i: usize) -> (Instance, &'static str) {
    let id = if i + 1 == total {
        u32::MAX
    } else {
        1 + i as u32
    };
    let position = match (i, total) {
        (0, _) => [16., 7., 19.],
        (1, 1026) => [16.5, 7., 19.],
        _ => [
            24. + 0.125 * (i % 200) as f32,
            7. + (i % 4) as f32,
            6. + 0.0625 * (i / 200) as f32,
        ],
    };
    let name = match i % 5 {
        0 if total == 100_000 || i == 0 => "exa:bandage",
        0 | 1 => "exa:stone",
        2 => "exa:plank",
        3 => "legacy:coil",
        _ => "legacy:nut",
    };
    (Instance { id, position }, name)
}

fn visual(name: &str) -> &str {
    if name.starts_with("legacy:") {
        "unknown"
    } else {
        name
    }
}

pub(super) fn rows(r: &Run, scene: &GroundScene, total: usize, removed: usize) -> Result<()> {
    let f = r.c.game.frame();
    let m = f.world;
    let source = m.online().context("No world source")?;
    let state = source
        .ground_state()
        .context("Missing published item state")?;
    let n = total - removed;
    ensure!(
        state.total == n
            && state.player_id == m.player_id
            && source.source().player_id == m.player_id
    );
    ensure!(Some(source.source().connection) == f.frontier_source && state.tick > 0);
    let g = scene.projection();
    ensure!(g.published() && g.remains().is_empty() && g.len() == n && m.ground_items().len() == n);
    let mut iter = g.ordered();
    for (index, raw) in m.ground_items().iter().enumerate() {
        let (v, name) = expected(total, index + removed);
        ensure!(
            raw.id == v.id
                && raw.item_id == name
                && raw.instance.is_none()
                && raw.position == v.position,
            "Authoritative row mismatch at {index}"
        );
        ensure!(
            iter.next() == Some((visual(name), v)) && g.get(v.id) == Some((visual(name), v)),
            "Wrong order or index for item {}",
            v.id
        );
    }
    ensure!(iter.next().is_none());
    let mut keys = HashSet::new();
    let mut seen = HashSet::new();
    for batch in g.batches() {
        ensure!(keys.insert(&batch.kind) && !batch.instances.is_empty());
        for v in &batch.instances {
            ensure!(
                seen.insert(v.id) && g.get(v.id) == Some((&batch.kind, *v)),
                "Invalid instance in {}",
                batch.kind
            );
        }
    }
    match n {
        1024 => ensure!(g.singles().len() == n && keys.is_empty()),
        1025 => ensure!(keys.len() == 3 && seen.len() == n && g.singles().is_empty()),
        _ => ensure!(keys.len() == 4 && seen.len() == n && g.singles().is_empty()),
    }
    eprintln!(
        "Ground tick {}, {n} verified rows, {} groups, {} singles",
        state.tick,
        keys.len(),
        g.singles().len()
    );
    Ok(())
}

pub(super) fn inventory(r: &Run, owner: bool, removed: usize, revision: u64) -> Result<Value> {
    let actual = warehouse::ledger::bag(r);
    let bar = actual[0][3].as_str().context("No equipped tool")?;
    ensure!(bar.len() == 32 && u128::from_str_radix(bar, 16)? != 0);
    let mut want = json!([
        [0, "exa:crowbar", 1, bar, 60],
        [1, "exa:ration", 2, "", 0],
        [2, "exa:drinking_water", 2, "", 0],
        [
            8,
            "exa:bandage",
            if owner && removed > 0 { 3 } else { 2 },
            "",
            0
        ]
    ]);
    if owner && removed == 2 {
        want.as_array_mut()
            .unwrap()
            .insert(3, json!([3, "exa:stone", 1, "", 0]));
    }
    ensure!(
        actual == want && r.c.game.frame().world.inventory.revision == revision,
        "Unexpected inventory after removing {removed} items"
    );
    Ok(actual)
}

#[test]
fn rows_cover_four_heights_two_aliases_and_the_high_id() {
    assert_eq!(expected(1026, 5).1, "exa:stone");
    assert_eq!(expected(100_000, 5).1, "exa:bandage");
    let a = expected(100_000, 3).1;
    let b = expected(100_000, 4).1;
    assert_ne!(a, b);
    assert_eq!(visual(a), visual(b));
    assert_eq!(expected(100_000, 99_999).0.id, u32::MAX);
    assert_eq!(
        [4, 5, 6, 7].map(|i| expected(1026, i).0.position[1]),
        [7., 8., 9., 10.]
    );
}
