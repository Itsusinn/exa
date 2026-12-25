//! One FIFO for the single stream reader. During a cold draw, the initial
//! 49 columns alone exceed the ordinary message budget. Extra slots only
//! hold fixed-size sections (392 * 4096 = 1,605,632 bytes of block data).
use super::NetworkEvent;
use anyhow::{Context, Result};
use exa_protocol::{ServerMessage, CHUNK_EDGE, MAX_LOADED_SECTIONS};
use std::sync::Arc;
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};

const ORDINARY: usize = 256;
const SECTION_BYTES: usize = (CHUNK_EDGE as usize).pow(3);
type Entry = (NetworkEvent, Option<OwnedSemaphorePermit>);
pub(super) type Receiver = mpsc::Receiver<Entry>;

pub(super) struct Sender {
    tx: mpsc::Sender<Entry>,
    ordinary: Arc<Semaphore>,
    sections: Arc<Semaphore>,
}

pub(super) fn channel() -> (Sender, Receiver) {
    // The last slot belongs to the one terminal event, even on a full FIFO.
    let (tx, rx) = mpsc::channel(ORDINARY + MAX_LOADED_SECTIONS + 1);
    let sender = Sender {
        tx,
        ordinary: Arc::new(Semaphore::new(ORDINARY)),
        sections: Arc::new(Semaphore::new(MAX_LOADED_SECTIONS)),
    };
    (sender, rx)
}

impl Sender {
    pub(super) async fn send(&self, message: ServerMessage) -> Result<()> {
        let slots = match &message {
            ServerMessage::Chunk3d { blocks, .. }
                if blocks.len() == SECTION_BYTES && blocks.capacity() == SECTION_BYTES =>
            {
                &self.sections
            }
            _ => &self.ordinary,
        };
        // Wait here before reading another frame. The permit leaves the
        // queue with the message; no later frame can bypass a blocked one.
        let permit = tokio::select! {
            _ = self.tx.closed() => anyhow::bail!("UI receiver closed"),
            permit = slots.clone().acquire_owned() => permit?,
        };
        self.tx
            .try_send((NetworkEvent::Message(message), Some(permit)))
            .context("queue incoming message")
    }

    pub(super) fn disconnect(self, reason: String) {
        let result = self.tx.try_send((NetworkEvent::Disconnected(reason), None));
        debug_assert!(!matches!(result, Err(mpsc::error::TrySendError::Full(_))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{mem::size_of, time::Duration};
    use tokio::time::timeout;

    fn section(i: usize) -> ServerMessage {
        let origin = [i % 7, i / 49, (i / 7) % 7].map(|n| n as i32 * CHUNK_EDGE);
        ServerMessage::Chunk3d {
            origin,
            blocks: vec![1; SECTION_BYTES],
        }
    }

    fn ordinary(seq: u32) -> ServerMessage {
        ServerMessage::Pong { seq }
    }

    #[tokio::test]
    async fn only_exact_sections_get_the_extra_budget() {
        let (tx, mut rx) = channel();
        for i in 0..ORDINARY {
            tx.send(ordinary(i as u32)).await.unwrap();
        }
        // A blocked send must remain pending with the entire section budget free.
        for (len, capacity) in [
            (SECTION_BYTES - 1, SECTION_BYTES),
            (SECTION_BYTES + 1, SECTION_BYTES + 1),
            (SECTION_BYTES, SECTION_BYTES * 2),
        ] {
            let mut blocks = Vec::with_capacity(capacity);
            blocks.resize(len, 1);
            let message = ServerMessage::Chunk3d {
                origin: [0; 3],
                blocks,
            };
            tokio::select! {
                biased;
                result = tx.send(message) => panic!("bypassed ordinary limit: {result:?}"),
                _ = tokio::task::yield_now() => {}
            }
        }
        tx.send(section(0)).await.unwrap();
        assert_eq!(rx.len(), ORDINARY + 1);
        let send = tx.send(ordinary(999));
        tokio::pin!(send);
        tokio::select! {
            biased;
            result = &mut send => panic!("ordinary overflow: {result:?}"),
            _ = tokio::task::yield_now() => {}
        }
        drop(rx.try_recv().unwrap());
        timeout(Duration::from_secs(1), send)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rx.len(), ORDINARY + 1);
    }

    #[tokio::test]
    async fn closing_a_stalled_receiver_wakes_each_budget_waiter() {
        for (count, message) in [(ORDINARY, ordinary(0)), (MAX_LOADED_SECTIONS, section(0))] {
            let (tx, mut rx) = channel();
            for _ in 0..count {
                tx.send(message.clone()).await.unwrap();
            }
            let send = tx.send(message);
            tokio::pin!(send);
            tokio::select! {
                biased;
                result = &mut send => panic!("budget overflow: {result:?}"),
                _ = tokio::task::yield_now() => {}
            }
            rx.close();
            assert!(timeout(Duration::from_secs(1), send)
                .await
                .unwrap()
                .is_err());
            assert_eq!(rx.len(), count);
        }
    }

    #[tokio::test]
    async fn cold_view_and_live_traffic_fit_without_polling_and_drain_in_wire_order() {
        let (tx, mut rx) = channel();
        let mut burst = Vec::new();
        for i in 0..MAX_LOADED_SECTIONS {
            burst.push(section(i));
            if i < ORDINARY {
                burst.push(ordinary(i as u32));
            }
        }
        // Exercise the actual decoding allocation, not just vec! in a fixture.
        let mut sent = 0;
        let result = timeout(Duration::from_secs(5), async {
            for message in &burst {
                let bytes = rmp_serde::to_vec(message).unwrap();
                tx.send(rmp_serde::from_slice(&bytes).unwrap())
                    .await
                    .unwrap();
                sent += 1;
            }
        })
        .await;
        println!(
            "sent={sent} target={} entry={} bytes",
            burst.len(),
            size_of::<Entry>()
        );
        result.expect("cold view blocked the only frame reader");
        tx.disconnect("done".into());
        assert_eq!(rx.len(), burst.len() + 1);
        for expected in burst {
            let (NetworkEvent::Message(actual), _) = rx.try_recv().unwrap() else {
                panic!("early disconnect");
            };
            assert_eq!(actual, expected);
        }
        assert!(
            matches!(rx.try_recv(), Ok((NetworkEvent::Disconnected(reason), _)) if reason == "done")
        );
        assert!(matches!(
            rx.try_recv(),
            Err(mpsc::error::TryRecvError::Disconnected)
        ));
    }
}
