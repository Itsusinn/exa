use super::Writer;
use crate::voxel::VoxelWorld;
use exa_protocol::{frontier::ground::MAX_PAGES, ServerMessage};
use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};
use tokio::sync::mpsc;

type Sender = mpsc::Sender<ServerMessage>;
const VIEW: ServerMessage = ServerMessage::DistantView {
    epoch: 1,
    center: [0, 0],
};

fn queues() -> (Writer, Sender, Sender) {
    let (live, rx) = mpsc::channel(MAX_PAGES + 2);
    let (distant, far) = mpsc::channel(1);
    (Writer::new(rx, far, Default::default()), live, distant)
}

// Poll exactly once so a regression cannot hang a test waiting for more data.
fn next(writer: &mut Writer) -> Poll<Option<ServerMessage>> {
    pin!(writer.next()).poll(&mut Context::from_waker(Waker::noop()))
}

#[test]
fn live_wins_when_both_are_ready_then_distant_uses_the_gap() {
    let (mut writer, live, distant) = queues();
    distant.try_send(VIEW).unwrap();
    for seq in 1..=2 {
        live.try_send(ServerMessage::Pong { seq }).unwrap();
        assert_eq!(
            next(&mut writer),
            Poll::Ready(Some(ServerMessage::Pong { seq }))
        );
    }
    assert_eq!(next(&mut writer), Poll::Ready(Some(VIEW)));
    assert_eq!(next(&mut writer), Poll::Pending);
}

#[test]
fn distant_waits_between_individual_sends_from_one_snapshot_reservation() {
    let mut world = VoxelWorld::paged_login_fixture();
    let (tx, mut rx) = mpsc::channel(64);
    world
        .register_profile(1, [1; 16], "Viewer".into(), tx)
        .unwrap();
    world.tick();
    let messages: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
        .filter(|m| matches!(m, ServerMessage::GroundPage(_) | ServerMessage::World3d(_)))
        .collect();
    assert_eq!(messages.len(), MAX_PAGES + 1);
    assert!(matches!(messages.last(), Some(ServerMessage::World3d(_))));

    // Reproduce the producer being preempted after each permit, once with
    // the periodic clock and once with the first page opening the batch.
    for clock in [Some(world.clock_sync()), None] {
        let (mut writer, live, distant) = queues();
        distant.try_send(VIEW).unwrap();
        let count = clock.iter().len() + messages.len();
        let permits = live.try_reserve_many(count).unwrap();
        let batch = clock.iter().chain(&messages);
        for (index, (permit, message)) in permits.zip(batch).enumerate() {
            let mut pending = pin!(writer.next());
            let mut context = Context::from_waker(Waker::noop());
            if index != 0 {
                assert!(pending.as_mut().poll(&mut context).is_pending());
            }
            permit.send(message.clone());
            let Poll::Ready(Some(received)) = pending.poll(&mut context) else {
                panic!("missing live message at index {index}");
            };
            assert_eq!(&received, message);
        }
        assert_eq!(next(&mut writer), Poll::Ready(Some(VIEW)));
    }
}

#[test]
fn closed_live_queue_ends_updates_even_if_distant_is_ready() {
    let (mut writer, live, distant) = queues();
    distant.try_send(VIEW).unwrap();
    drop(live);
    assert_eq!(next(&mut writer), Poll::Ready(None));
}

#[test]
fn closed_distant_queue_ends_updates_after_ready_live_traffic() {
    let (mut writer, live, distant) = queues();
    drop(distant);
    live.try_send(ServerMessage::Pong { seq: 7 }).unwrap();
    assert_eq!(
        next(&mut writer),
        Poll::Ready(Some(ServerMessage::Pong { seq: 7 }))
    );
    assert_eq!(next(&mut writer), Poll::Ready(None));
}

#[test]
fn only_live_closure_ends_an_unfinished_snapshot() {
    let (mut writer, live, distant) = queues();
    let clock = ServerMessage::ClockSync {
        mode: Default::default(),
        clock: Default::default(),
    };
    live.try_send(clock.clone()).unwrap();
    assert_eq!(next(&mut writer), Poll::Ready(Some(clock)));
    drop(distant);
    assert_eq!(next(&mut writer), Poll::Pending);
    drop(live);
    assert_eq!(next(&mut writer), Poll::Ready(None));
}
