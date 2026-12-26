use super::*;
use exa_simulation::equipment::Footprint;

#[test]
fn staged_and_abandoned_changes_are_invisible_to_construction_and_pickup_feedback() {
    let items = catalog();
    let mut source = rows(PAGE_SIZE + 1);
    source[0].position = [-0.01, 15.99, -16.01];
    source[1].position = [0., 16., -16.];
    source[PAGE_SIZE].position = [-1., 15., -17.];
    let left = [-1, 15, -17];
    let right = [0, 16, -16];
    let volume = Footprint::cell(right).with_border();
    let mut ground = cache();
    for offset in [0, PAGE_SIZE] {
        ground.stage(ME, page(&source, offset), &items).unwrap();
        let view = ground.view();
        assert!(!view.contains_id(source[0].id));
        assert!(!view.at_cell(left) && !view.occupies(volume));
    }
    let update = paged(source.len());
    {
        let _abandoned = ground.prepare(ME, TICK, &update, vec![], &items).unwrap();
    }
    assert!(!ground.view().occupies(volume));
    ground
        .prepare(ME, TICK, &update, vec![], &items)
        .unwrap()
        .adopt();
    assert!(ground.view().at_cell(left) && ground.view().at_cell(right));
    let all = Footprint::cell([0; 3]).expanded(u16::MAX);
    assert!(ground.view().occupies(all));
    assert!(!ground
        .view()
        .occupies(Footprint::cell([i32::MAX; 3]).expanded(u16::MAX)));
    assert!(ground.view().occupies(volume));
    let ids = [source[1].id, source[0].id];
    let removal = delta(TICK, source.len(), &ids);
    {
        let _abandoned = ground
            .prepare(ME, TICK + 1, &removal, vec![], &items)
            .unwrap();
    }
    assert!(ground.view().contains_id(ids[0]));
    assert!(ground.view().at_cell(right));
    ground
        .prepare(ME, TICK + 1, &removal, vec![], &items)
        .unwrap()
        .adopt();
    assert!(!ground.view().at_cell(right));
    assert!(ground.view().at_cell(left) && ground.view().occupies(volume));
    assert!(ids.iter().all(|&id| !ground.view().contains_id(id)));
    let last = source[PAGE_SIZE].id;
    assert!(ground.view().contains_id(last));
    let removal = delta(TICK + 1, source.len() - 2, &[last]);
    ground
        .prepare(ME, TICK + 2, &removal, vec![], &items)
        .unwrap()
        .adopt();
    assert!(!ground.view().at_cell(left) && !ground.view().occupies(volume));
    assert!(!ground.view().contains_id(last));
}

#[test]
fn accepted_deltas_and_inline_transition_match_published_rows_only() {
    let items = catalog();
    let mut source = rows(INLINE_LIMIT + 32);
    for (i, row) in source.iter_mut().enumerate() {
        row.position = [(i % 32) as f32 - 15.25, 4., -(i as f32 / 32.).floor()];
    }
    let mut ground = baseline(&source, &items);
    for step in 0..=3 {
        for (i, row) in source.iter().enumerate() {
            assert!(ground.view().contains_id(row.id));
            assert!(ground
                .view()
                .at_cell(row.position.map(|v| v.floor() as i32)));
            if i % 53 == 0 {
                let cell = row.position.map(|v| v.floor() as i32);
                assert!(ground.view().occupies(Footprint::cell(cell).with_border()));
            }
        }
        if step == 3 {
            break;
        }
        let before = source.len();
        let removed: Vec<_> = source.drain(0..MAX_REMOVED).collect();
        let (update, inline) = if source.len() > INLINE_LIMIT {
            let ids: Vec<_> = removed.iter().rev().map(|r| r.id).collect();
            (delta(TICK + step, before, &ids), vec![])
        } else {
            (GroundUpdate::Inline, source.clone())
        };
        ground
            .prepare(ME, TICK + step + 1, &update, inline, &items)
            .unwrap()
            .adopt();
        for row in removed {
            assert!(!ground.view().contains_id(row.id));
            assert!(!ground
                .view()
                .at_cell(row.position.map(|v| v.floor() as i32)));
        }
    }
}
