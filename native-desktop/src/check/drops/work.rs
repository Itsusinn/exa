//! Compare the submitted workload to the transition, including the small-item regrouping.
use super::*;
use exa_native_renderer::gpu::{ItemDraws, ItemUploads};

fn groups(n: usize) -> Result<usize> {
    match n {
        0 => Ok(0),
        1024 | 1025 => Ok(3),
        1026 | 99_999 | 100_000 => Ok(4),
        _ => anyhow::bail!("Unexpected ground count {n}"),
    }
}

pub(super) fn transition(previous: usize, n: usize) -> Result<[usize; 3]> {
    Ok(match (previous, n) {
        (a, b) if a == b => [0, 0, 0],
        (0, _) => [n, 0, 0],
        (_, 0) => [0, 0, groups(previous)?],
        (1026, 1025) => [0, 1, 1],
        (1025, 1024) => [1024, 0, 3],
        (100_000, 99_999) => [1, 1, 0],
        _ => anyhow::bail!("Unexpected ground transition {previous} to {n}"),
    })
}

fn verify(u: &ItemUploads, d: &ItemDraws, previous: usize, n: usize) -> Result<()> {
    let calls = groups(n)?;
    let [writes, removals, released] = transition(previous, n)?;
    ensure!(u.drops == n && d.drops == n && u.drop_batches == calls && d.calls == calls);
    ensure!(d.bags == 0 && u.bags == 0 && u.bag_writes == 0);
    ensure!(
        u.drop_writes == writes
            && u.instance_bytes() == writes * 20
            && u.removals == removals
            && u.released_batches == released,
        "Unexpected GPU update {previous} to {n}: {u:?}"
    );
    Ok(())
}

pub(super) fn read(g: &GroundScene, previous: usize) -> Result<Value> {
    let (u, d) = g.stats().context("Unrecorded ground draw")?;
    let p = g.projection();
    let n = p.len();
    verify(u, d, previous, n)?;
    let singles = if n == 1024 { n } else { 0 };
    let batches = if singles == 0 { groups(n)? } else { 0 };
    ensure!(
        p.singles().len() == singles && p.batches().count() == batches && p.published() == (n > 0)
    );
    Ok(
        json!({"count":n,"singles":singles,"groups":batches,"calls":d.calls,"drawn":d.drops,
        "batches":u.drop_batches,"writes":u.drop_writes,"bytes":u.instance_bytes(),
        "removed":u.removals,"released":u.released_batches,"meshes_in":u.uploaded_meshes,"meshes_out":u.released_meshes}),
    )
}

#[test]
fn reject_rebuilds_in_place_of_delta_or_repeated_writes() -> Result<()> {
    for (old, n, writes, removals, released, calls) in [
        (0, 1026, 1026, 0, 0, 4),
        (1026, 1025, 0, 1, 1, 3),
        (1025, 1024, 1024, 0, 3, 3),
        (1024, 0, 0, 0, 3, 0),
        (0, 1024, 1024, 0, 0, 3),
        (0, 100_000, 100_000, 0, 0, 4),
        (100_000, 99_999, 1, 1, 0, 4),
        (99_999, 99_999, 0, 0, 0, 4),
        (99_999, 0, 0, 0, 4, 0),
    ] {
        let mut u = ItemUploads {
            drops: n,
            drop_batches: calls,
            drop_writes: writes,
            removals,
            released_batches: released,
            ..Default::default()
        };
        let mut d = ItemDraws {
            calls,
            drops: n,
            bags: 0,
        };
        verify(&u, &d, old, n)?;
        d.calls += 1;
        assert!(verify(&u, &d, old, n).is_err());
        d.calls -= 1;
        u.drop_writes = if writes == n { n + 1 } else { n };
        assert!(verify(&u, &d, old, n).is_err());
    }
    assert!(transition(1026, 1024).is_err());
    Ok(())
}
