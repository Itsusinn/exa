//! Own exactly the resources of the current connection. A closing authority
//! keeps its save lock until Finished, but can no longer accept Ready.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

fn local_world_message(error: &anyhow::Error) -> String {
    if error.is::<crate::local_server::NoSpawnLand>() {
        "单人世界错误：出生区域没有足够的安全陆地，请使用其他世界种子。".into()
    } else {
        format!("单人世界错误：{error:#}")
    }
}

#[test]
fn safe_spawn_errors_are_localized_only_in_the_session() {
    let error = anyhow::anyhow!("spawn failed")
        .context(crate::local_server::NoSpawnLand)
        .context("Cannot generate terrain");
    assert!(format!("{error:#}").is_ascii() && format!("{error:?}").is_ascii());
    assert!(
        local_world_message(&error)
            == "单人世界错误：出生区域没有足够的安全陆地，请使用其他世界种子。",
        "Missing localized spawn advice"
    );
    let other = anyhow::anyhow!("missing checkpoint");
    assert!(
        local_world_message(&other) == "单人世界错误：missing checkpoint",
        "Other errors must retain their details"
    );
}

fn next_source() -> Option<u64> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .ok()
}

// One owner per private, ordered QUIC inbox. Reserve its first identity at
// attachment. Only an in-band Welcome can start or rotate this feed's epoch.
// No shared backlog can later be drained under a replacement feed's label.
pub(super) struct Feed {
    transport: Box<dyn Transport>,
    // In-band Welcome rotates the world, not the transport's request IDs.
    requests: requests::RequestIds,
    source: Option<u64>,
    welcomed: bool,
}

impl Feed {
    fn new(transport: impl Transport + 'static) -> Self {
        Self {
            transport: Box::new(transport),
            requests: Default::default(),
            source: next_source(),
            welcomed: false,
        }
    }

    fn receive(&mut self, event: NetworkEvent) -> Result<(u64, ServerMessage), String> {
        let message = match event {
            NetworkEvent::Disconnected(reason) => return Err(reason),
            NetworkEvent::Message(ServerMessage::Error { text, .. }) => return Err(text),
            NetworkEvent::Message(message) => message,
        };
        if matches!(message, ServerMessage::Welcome3d { .. }) {
            if self.welcomed {
                self.source = next_source();
            }
            self.welcomed = true;
        } else if !self.welcomed {
            return Err("收到 Welcome3d 之前的世界消息".into());
        }
        self.source
            .map(|id| (id, message))
            .ok_or_else(|| "连接编号已用尽".into())
    }
}

#[derive(Default)]
pub(super) enum Connection {
    #[default]
    Offline,
    Demo,
    Remote(Feed),
    Starting(LocalServer),
    Local(LocalServer, Feed),
    Saving(LocalServer),
}

impl Connection {
    pub(super) fn remote(transport: impl Transport + 'static) -> Self {
        Self::Remote(Feed::new(transport))
    }

    fn feed(&self) -> Option<&Feed> {
        match self {
            Self::Remote(feed) | Self::Local(_, feed) => Some(feed),
            _ => None,
        }
    }

    pub(super) fn source(&self) -> Option<u64> {
        self.feed().filter(|feed| feed.welcomed)?.source
    }

    pub(super) fn transport(&self) -> Option<&dyn Transport> {
        Some(self.feed()?.transport.as_ref())
    }

    pub(super) fn request_ids(&self) -> Option<&requests::RequestIds> {
        Some(&self.feed()?.requests)
    }

    pub(super) fn request_sender(&mut self) -> Option<(&dyn Transport, &mut requests::RequestIds)> {
        match self {
            Self::Remote(feed) | Self::Local(_, feed) => {
                Some((feed.transport.as_ref(), &mut feed.requests))
            }
            _ => None,
        }
    }

    pub(super) fn poll(&mut self) -> Option<Result<(u64, ServerMessage), String>> {
        match self {
            Self::Remote(feed) | Self::Local(_, feed) => {
                let event = feed.transport.poll()?;
                Some(feed.receive(event))
            }
            _ => None,
        }
    }

    fn poll_local(&mut self) -> Option<LocalEvent> {
        match self {
            Self::Starting(server) | Self::Local(server, _) | Self::Saving(server) => server.poll(),
            _ => None,
        }
    }
}

impl Session {
    pub fn demo(&self) -> bool {
        matches!(self.connection, Connection::Demo)
    }

    pub fn connected(&self) -> bool {
        self.connection.transport().is_some()
    }

    pub fn local_running(&self) -> bool {
        matches!(
            self.connection,
            Connection::Starting(_) | Connection::Local(..) | Connection::Saving(_)
        )
    }

    pub fn shutdown_pending(&self) -> bool {
        matches!(self.connection, Connection::Saving(_)) || !self.retired_transports.is_empty()
    }

    pub(super) fn stop_connection(&mut self) {
        let (local, transport) = match std::mem::take(&mut self.connection) {
            Connection::Remote(t) => (None, Some(t.transport)),
            Connection::Local(server, t) => (Some(server), Some(t.transport)),
            Connection::Starting(server) | Connection::Saving(server) => (Some(server), None),
            Connection::Offline | Connection::Demo => return,
        };
        if let Some(mut server) = local {
            server.stop();
            self.connection = Connection::Saving(server);
        }
        if let Some(mut transport) = transport {
            transport.close();
            self.retired_transports.push(transport);
        }
    }

    pub(super) fn poll_local(&mut self) {
        match self.connection.poll_local() {
            Some(LocalEvent::Ready(address, certificate))
                if matches!(self.connection, Connection::Starting(_)) =>
            {
                match QuicSession::connect_identity(
                    address,
                    self.name.clone(),
                    certificate,
                    self.identity_path.clone(),
                ) {
                    Ok(transport) => {
                        if let Connection::Starting(server) = std::mem::take(&mut self.connection) {
                            self.connection = Connection::Local(server, Feed::new(transport));
                        }
                    }
                    Err(e) => {
                        self.status = format!("本地连接失败：{e:#}");
                        self.local_error = true;
                        self.stop_connection();
                    }
                }
            }
            Some(LocalEvent::Finished(result)) => {
                if self.connected() {
                    // The authority can exit before QUIC reports disconnection.
                    self.disconnect();
                }
                self.connection = Connection::Offline;
                if let Err(e) = result {
                    self.local_error = true;
                    self.status = local_world_message(&e);
                } else if !self.local_error {
                    self.status = "单人世界已保存并关闭".into();
                }
            }
            _ => {}
        }
    }
}

#[test]
fn remote_session_needs_no_launcher_for_demo_or_shutdown() {
    let mut session = Session::default();
    session.start_singleplayer("unused.bin".into());
    assert!(session.local_error && !session.local_running());
    assert_eq!(session.status, "当前客户端未配置单人服务。");
    session.load_demo();
    assert!(session.demo() && session.model.ready && !session.connected());
    assert_eq!(
        session.model.item_registry.as_ref().unwrap().iter().len(),
        63
    );
    session.disconnect();
    assert!(!session.shutdown_pending() && !session.demo());
}
