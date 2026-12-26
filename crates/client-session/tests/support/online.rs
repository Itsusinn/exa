//! Test adapter for consuming one ordered QUIC stream through the v37 model.
use exa_client_state::voxel::Client3d;
use exa_protocol::ServerMessage;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy)]
pub struct Connection(u64);

impl Connection {
    /// Allocate at transport establishment, before the receive task can queue Welcome.
    pub fn new() -> Self {
        Self(NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed))
    }
}

/// Dispatch the next wire message without skipping login/catalog/frame order.
/// A new source id is allocated only when this model consumes its Welcome.
pub fn receive(model: &mut Client3d, source: Connection, message: ServerMessage) {
    match message {
        ServerMessage::Welcome3d {
            player_id,
            rotation,
            ..
        } if model.online().is_none() => model
            .begin_online(source.0, player_id, rotation)
            .unwrap_or_else(|error| panic!("v37 Welcome rejected: {error:?}")),
        message => {
            let is_world = matches!(&message, ServerMessage::World3d(_));
            let staged_page = matches!(&message, ServerMessage::GroundPage(_));
            let visible_before = staged_page.then(|| model.ground_items().to_vec());
            if let ServerMessage::World3d(frame) = &message {
                if model.online().is_some_and(|online| online.tick().is_none()) {
                    match &frame.ground {
                        exa_protocol::frontier::ground::GroundUpdate::Inline => {
                            assert!(
                                frame.snapshot.items.len()
                                    <= exa_protocol::frontier::ground::INLINE_LIMIT
                            );
                        }
                        exa_protocol::frontier::ground::GroundUpdate::Paged { total } => {
                            assert!(*total > exa_protocol::frontier::ground::INLINE_LIMIT);
                        }
                        exa_protocol::frontier::ground::GroundUpdate::Delta { .. } => {
                            panic!("first world frame cannot use a ground delta");
                        }
                    }
                }
            }
            let effects = model
                .receive_online(source.0, message)
                .unwrap_or_else(|error| panic!("v37 message rejected: {error:?}"));
            assert_eq!(
                effects.is_some(),
                is_world,
                "only a complete frame publishes effects"
            );
            if let Some(before) = visible_before {
                assert_eq!(
                    model.ground_items(),
                    before.as_slice(),
                    "GroundPage stays staged until a world frame commits it"
                );
            }
        }
    }
}
