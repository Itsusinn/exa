use super::*;
use crate::ground::fixture::{rows, World, BODY};
use exa_native_client::{Destination, Frame, Host};
use exa_protocol::{frontier::ground::MAX_ITEMS, GroundItem3d, RemainsView, BANDAGE};
use std::cell::{Cell, RefCell};

mod offscreen;

#[derive(Default)]
struct Memory {
    calls: Cell<usize>,
    fail_at: usize,
}

impl Memory {
    fn attempt(&self) -> Result<()> {
        self.calls.set(self.calls.get() + 1);
        ensure!(
            self.calls.get() != self.fail_at,
            "simulated handoff interruption"
        );
        Ok(())
    }
}

impl Upload for Memory {
    type Buffer = RefCell<Vec<Row>>;

    fn create(&self, rows: &[Row]) -> Result<Self::Buffer> {
        self.attempt()?;
        Ok(RefCell::new(rows.to_vec()))
    }

    fn write(&self, buffer: &Self::Buffer, index: usize, value: Row) -> Result<()> {
        self.attempt()?;
        buffer.borrow_mut()[index] = value;
        Ok(())
    }
}

fn bag(position: [f32; 3]) -> RemainsView {
    RemainsView {
        id: (1 << 33) + 9,
        position,
        stacks: 2,
        reachable: true,
    }
}

fn paged(data: &[GroundItem3d], ground: &mut Ground) -> World {
    let mut world = World::new(1, 1);
    world.stage(data, ground);
    world.paged(data.len());
    ground.update(&world.frame().render());
    world
}

fn verify(ground: &Ground, cache: &Cache<RefCell<Vec<Row>>>) {
    assert_eq!(ground.batches().count(), cache.drops.len());
    for (b, src) in cache.drops.iter().zip(ground.batches()) {
        assert_eq!(b.kind, src.kind);
        assert_eq!(b.rows.len(), src.instances.len());
        let actual = b.buffer.borrow();
        for (r, i) in actual.iter().zip(&src.instances) {
            assert_eq!(r[..3], i.position.map(f32::to_bits));
            assert_eq!(r[3..], [i.id, 0]);
        }
        assert_eq!(actual[..b.rows.len()], b.rows);
    }
}

#[test]
fn shared_mesh_still_patches_each_key_and_releases_empty_batch() -> Result<()> {
    let mut g = Ground::default();
    let mut data = rows(1028, true);
    for item in data.iter_mut().skip(1) {
        if item.item_id == BANDAGE {
            item.item_id = "exa:stone".into();
        }
    }
    let mut w = paged(&data, &mut g);
    let mut cache = Cache::default();
    let mem = Memory::default();
    let first = cache.sync(&g, false, 0., &mem)?;
    assert_eq!((first.drop_batches, first.drop_writes), (4, 1028));
    assert!(cache.drops.iter().all(|b| b.model.key == Key::Legacy));
    w.delta(vec![data[0].id, data[1].id, data[2].id]);
    g.update(&w.frame().render());
    let s = cache.sync(&g, false, 0., &mem)?;
    assert_eq!((s.released_batches, s.removals, s.drop_writes), (1, 3, 2));
    verify(&g, &cache);
    assert_eq!(cache.sync(&g, false, 0., &mem)?.instance_bytes(), 0);
    assert_eq!(mem.calls.get(), 6);
    assert_eq!(cache.sync(&g, true, 0., &mem)?.drop_writes, 1025);
    assert_eq!(cache.drops[2].model.key, Key::Unknown);
    w.inline(&data[4..]);
    g.update(&w.frame().render());
    let s = cache.sync(&g, true, 5., &mem)?;
    assert_eq!((s.released_batches, s.drop_writes), (3, 1024));
    assert_eq!(g.singles().len(), 1024);
    assert_eq!(cache.drops[0].rows[0][3], data[4].id);
    assert_eq!(cache.drops[0].rows[0][4], cache::phase(5.).to_bits());
    Ok(())
}

#[test]
fn singles_preserve_birth_per_id_and_model_within_epoch() -> Result<()> {
    let mut host = Host::default();
    host.enter(Destination::Demo);
    let mut session = exa_client::session::Session::default();
    session.load_demo();
    let mut g = Ground::default();
    let mut cache = Cache::default();
    let mem = Memory::default();
    let publish = |g: &mut Ground, session: &exa_client::session::Session, generation| {
        g.update(
            &Frame {
                world: &session.model,
                generation,
                ..host.frame()
            }
            .render(),
        );
    };
    publish(&mut g, &session, 1);
    cache.sync(&g, true, 1., &mem)?;
    let mut second = session.model.items[0].clone();
    second.id = 2;
    session.model.items.push(second);
    publish(&mut g, &session, 1);
    cache.sync(&g, true, 3., &mem)?;
    let births = |c: &Cache<RefCell<Vec<Row>>>| {
        c.drops
            .iter()
            .flat_map(|b| b.rows.iter().map(|r| f32::from_bits(r[4])))
            .collect::<Vec<_>>()
    };
    assert_eq!(births(&cache), [cache::phase(1.), cache::phase(3.)]);
    assert_eq!(cache.sync(&g, true, 4., &mem)?.instance_bytes(), 0);
    session.model.items[0].item_id = BANDAGE.into();
    publish(&mut g, &session, 1);
    cache.sync(&g, true, 5., &mem)?;
    assert_eq!(births(&cache), [cache::phase(5.), cache::phase(3.)]);
    publish(&mut g, &session, 2);
    cache.sync(&g, true, 6., &mem)?;
    assert_eq!(births(&cache), [cache::phase(6.); 2]);
    assert!(cache.sync(&g, true, f64::NAN, &mem).is_err());
    assert_eq!(cache.batches().count(), 0);
    Ok(())
}

#[test]
fn missed_versions_remains_only_new_source_and_disconnect() -> Result<()> {
    let mut g = Ground::default();
    let data = rows(1030, false);
    let mut w = paged(&data, &mut g);
    let mut cache = Cache::default();
    let mem = Memory::default();
    cache.sync(&g, true, 0., &mem)?;
    for d in &data[..2] {
        w.delta(vec![d.id]);
        g.update(&w.frame().render());
    }
    assert_eq!(cache.sync(&g, true, 0., &mem)?.drop_writes, 1028);
    verify(&g, &cache);
    w.bags.push(bag(BODY));
    w.delta(vec![]);
    g.update(&w.frame().render());
    let s = cache.sync(&g, true, 0., &mem)?;
    assert_eq!((s.drop_writes, s.bag_writes), (0, 1));
    assert_eq!(cache.bags.as_ref().unwrap().rows[0][3..], [9, 2]);
    assert_eq!(cache.sync(&g, false, 0., &mem)?.bag_writes, 0);
    g.update(
        &Frame {
            generation: 17,
            ..w.frame()
        }
        .render(),
    );
    let s = cache.sync(&g, false, 0., &mem)?;
    assert_eq!(
        (s.released_batches, s.drop_writes, s.bag_writes),
        (2, 1028, 1)
    );
    g.update(
        &Frame {
            connected: false,
            ..w.frame()
        }
        .render(),
    );
    assert_eq!(cache.sync(&g, false, 0., &mem)?.released_batches, 2);
    assert_eq!(cache.batches().count(), 0);
    Ok(())
}

#[test]
fn damaged_mapping_and_partial_writes_force_full_retry() -> Result<()> {
    let data = rows(1100, true);
    for failure in 0..7 {
        let mut g = Ground::default();
        let mut w = paged(&data, &mut g);
        let mut cache = Cache::default();
        cache.sync(&g, true, 0., &Memory::default())?;
        w.bags.push(bag(BODY));
        w.delta(vec![data[0].id, data[1].id]);
        g.update(&w.frame().render());
        let mut mem = Memory::default();
        let first = &mut cache.drops[0];
        match failure {
            0 => first.kind.clear(),
            1 => first.rows.last_mut().unwrap()[3] ^= 1,
            2 => first.rows.last_mut().unwrap()[0] ^= 1,
            3 => {
                first.rows.pop();
            }
            4 => first.model = crate::miniatures::remains(),
            5 => mem.fail_at = 2,
            _ => mem.fail_at = 3, // Both batch moves succeed before the remains update fails.
        }
        assert!(cache.sync(&g, true, 0., &mem).is_err());
        assert_eq!(cache.batches().count(), 0);
        let retry = cache.sync(&g, true, 0., &Memory::default())?;
        assert_eq!((retry.drop_writes, retry.bag_writes), (1098, 1));
        verify(&g, &cache);
    }
    Ok(())
}

#[test]
fn repeated_slot_replacement_then_tail_removal() -> Result<()> {
    let data = rows(1030, false);
    let mut g = Ground::default();
    let mut w = paged(&data, &mut g);
    let mut cache = Cache::default();
    let mem = Memory::default();
    cache.sync(&g, true, 0., &mem)?;
    w.delta(vec![data[0].id, data[1029].id]);
    g.update(&w.frame().render());
    assert_eq!(cache.sync(&g, true, 0., &mem)?.drop_writes, 2);
    verify(&g, &cache);
    w.delta(vec![data[1027].id]);
    g.update(&w.frame().render());
    let s = cache.sync(&g, true, 0., &mem)?;
    assert_eq!((s.removals, s.drop_writes), (1, 0));
    verify(&g, &cache);
    Ok(())
}
