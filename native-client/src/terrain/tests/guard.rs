//! Fill both near worker slots before allowing the host to submit anything.
use super::*;

fn prime(t: &mut Terrain, s: &mut Session, tile: Tile) {
    let [x, z] = s.model.distant.center;
    column(&mut s.model, x, z);
    super::tile(&mut s.model, tile, 1, STONE);
    let _ = t.sync(s, 0).unwrap();
    t.near
        .schedule(&s.model, s.model.body.position, std::iter::empty());
    let timeout = Instant::now() + Duration::from_secs(10);
    while s
        .distant_mesher
        .peek_key(&mut s.model, s.generation)
        .is_none()
        || t.near.ready() < 2
    {
        assert!(Instant::now() < timeout);
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn border_precedes_second_near_upload_even_after_rejection() {
    let (mut t, mut s) = fixture([-12, 0]);
    let tile = Tile {
        origin: [-16 * 16, 4 * 16],
        stride: 1,
    };
    prime(&mut t, &mut s, tile);
    let mut retry = None;
    for accept in [false, true] {
        let mut sent = Vec::new();
        let attempted = std::cell::Cell::new(false);
        wait(
            &mut t,
            &mut s,
            |ticket, _| {
                sent.push(ticket);
                if let Ticket::Far { tile: key, .. } = ticket {
                    attempted.set(true);
                    assert_eq!(tile, key);
                    assert_eq!(*retry.get_or_insert(ticket), ticket);
                    accept
                } else {
                    true
                }
            },
            |f| f.attempts > 1 || attempted.get(),
        );
        assert!(
            matches!(sent.last(), Some(Ticket::Far { .. })),
            "Starved guard: {sent:?}"
        );
        assert!(sent[..sent.len() - 1]
            .iter()
            .all(|t| matches!(t, Ticket::Near { .. })));
        assert_eq!(t.display.cut().far.contains(&tile), accept);
    }
    drain(&mut t, &mut s);
    assert_eq!(t.display.near().len(), 8);
}

#[test]
fn only_the_outer_fine_ring_is_prioritized() {
    for x in -5..=5i32 {
        for z in -5..=5i32 {
            let mut tile = Tile {
                origin: [(x - 12) * 16, (z + 1) * 16],
                stride: 1,
            };
            assert_eq!(on_border(tile, [-12, 1]), x.abs().max(z.abs()) == 4);
            tile.stride = 2;
            assert!(!on_border(tile, [-12, 1]));
        }
    }
}

#[test]
fn interior_does_not_displace_the_second_near_upload() {
    let (mut t, mut s) = fixture([1, 1]);
    prime(
        &mut t,
        &mut s,
        Tile {
            origin: [16, 16],
            stride: 1,
        },
    );
    let f = t
        .update(&mut s, |ticket, _| {
            assert!(matches!(ticket, Ticket::Near { .. }));
            true
        })
        .unwrap();
    assert!(f.near_current() > 0);
    drain(&mut t, &mut s);
    assert_eq!(t.display.near().len(), 8);
}
