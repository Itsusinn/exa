//! Own exactly the resources of the current connection. A closing authority
//! keeps its save lock until Finished, but can no longer accept Ready.
use super::*;
use crate::local_server::{LocalEvent, LocalServer};
use crate::network_client::QuicSession;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(test)]
mod tests;

fn local_world_message(error: &anyhow::Error) -> String {
    if error.is::<crate::local_server::NoSpawnLand>() {
        "单人世界错误：出生区域没有足够的安全陆地，请使用其他世界种子。".into()
    } else {
        format!("单人世界错误：{error:#}")
    }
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
    source: Source,
}

enum Source {
    AwaitWelcome(Option<u64>),
    Active(u64),
}

impl Source {
    fn receive(&mut self, message: &ServerMessage) -> Result<u64, String> {
        let next = match (&*self, message) {
            (Self::AwaitWelcome(reserved), ServerMessage::Welcome3d { .. }) => *reserved,
            (Self::Active(_), ServerMessage::Welcome3d { .. }) => next_source(),
            (Self::Active(id), _) => return Ok(*id),
            (Self::AwaitWelcome(_), _) => return Err("收到 Welcome3d 之前的世界消息".into()),
        };
        let id = next.ok_or("连接编号已用尽")?;
        *self = Self::Active(id);
        Ok(id)
    }
}

impl Feed {
    fn new(transport: impl Transport + 'static) -> Self {
        Self {
            transport: Box::new(transport),
            requests: Default::default(),
            source: Source::AwaitWelcome(next_source()),
        }
    }

    fn retire(mut self, retired: &mut Vec<Box<dyn Transport>>) {
        self.transport.close();
        retired.push(self.transport);
    }

    fn receive(&mut self, event: NetworkEvent) -> Result<(u64, ServerMessage), String> {
        let message = match event {
            NetworkEvent::Disconnected(reason) => return Err(reason),
            NetworkEvent::Message(ServerMessage::Error { text, .. }) => return Err(text),
            NetworkEvent::Message(message) => message,
        };
        Ok((self.source.receive(&message)?, message))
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
    fn start_local(
        launcher: Option<Launcher>,
        path: PathBuf,
        mode: GameMode,
    ) -> Result<Self, String> {
        let launch = launcher.ok_or("当前客户端未配置单人服务。")?;
        launch(path, mode)
            .map(Self::Starting)
            .map_err(|error| format!("单人游戏启动失败：{error:#}"))
    }

    pub(super) fn remote(transport: impl Transport + 'static) -> Self {
        Self::Remote(Feed::new(transport))
    }

    fn feed(&self) -> Option<&Feed> {
        match self {
            Self::Remote(feed) | Self::Local(_, feed) => Some(feed),
            _ => None,
        }
    }

    fn feed_mut(&mut self) -> Option<&mut Feed> {
        match self {
            Self::Remote(feed) | Self::Local(_, feed) => Some(feed),
            _ => None,
        }
    }

    pub(super) fn source(&self) -> Option<u64> {
        match self.feed()?.source {
            Source::AwaitWelcome(_) => None,
            Source::Active(id) => Some(id),
        }
    }

    pub(super) fn transport(&self) -> Option<&dyn Transport> {
        Some(self.feed()?.transport.as_ref())
    }

    pub(super) fn request_ids(&self) -> Option<&requests::RequestIds> {
        Some(&self.feed()?.requests)
    }

    pub(super) fn request_sender(&mut self) -> Option<(&dyn Transport, &mut requests::RequestIds)> {
        let feed = self.feed_mut()?;
        Some((feed.transport.as_ref(), &mut feed.requests))
    }

    pub(super) fn poll(&mut self) -> Option<Result<(u64, ServerMessage), String>> {
        let feed = self.feed_mut()?;
        let event = feed.transport.poll()?;
        Some(feed.receive(event))
    }

    fn saving(mut server: LocalServer) -> Self {
        server.stop();
        Self::Saving(server)
    }

    // Repeated closes during shutdown must not reset the world or its diagnostic.
    fn stop(&mut self, retired: &mut Vec<Box<dyn Transport>>) -> bool {
        match std::mem::take(self) {
            Self::Starting(server) => *self = Self::saving(server),
            Self::Local(server, feed) => {
                feed.retire(retired);
                *self = Self::saving(server);
            }
            Self::Remote(feed) => feed.retire(retired),
            Self::Offline => return retired.is_empty(),
            Self::Demo => {}
            saving @ Self::Saving(_) => {
                *self = saving;
                return false;
            }
        }
        true
    }

    // Consume one control event before the network inbox. Only connection
    // failure and authority completion produce a status for the session.
    fn poll_local<T: Transport + 'static>(
        &mut self,
        retired: &mut Vec<Box<dyn Transport>>,
        connect: impl FnOnce(SocketAddr, Vec<u8>) -> anyhow::Result<T>,
    ) -> Option<Result<(), String>> {
        let event = match self {
            Self::Starting(server) | Self::Local(server, _) | Self::Saving(server) => {
                server.poll()?
            }
            _ => return None,
        };
        match (std::mem::take(self), event) {
            (Self::Starting(server), LocalEvent::Ready(address, certificate)) => {
                match connect(address, certificate) {
                    Ok(transport) => *self = Self::Local(server, Feed::new(transport)),
                    Err(error) => {
                        *self = Self::saving(server);
                        return Some(Err(format!("本地连接失败：{error:#}")));
                    }
                }
            }
            (state, LocalEvent::Ready(..)) => *self = state,
            (state, LocalEvent::Finished(result)) => {
                // The authority can exit before QUIC reports disconnection.
                if let Self::Local(_, feed) = state {
                    feed.retire(retired);
                }
                return Some(result.map_err(|error| local_world_message(&error)));
            }
        }
        None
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

    // Only the local save lock prevents replacement. Retired transports
    // have no feed and can finish independently of the next world.
    pub(super) fn prepare_world(&mut self) -> bool {
        self.disconnect();
        if self.local_running() {
            return false;
        }
        self.local_error = false;
        true
    }

    pub fn start_singleplayer(&mut self, path: PathBuf) {
        self.start_singleplayer_mode(path, GameMode::Sandbox);
    }

    pub fn start_singleplayer_mode(&mut self, path: PathBuf, mode: GameMode) {
        if !self.prepare_world() {
            return;
        }
        match Connection::start_local(self.launcher, path, mode) {
            Ok(starting) => {
                self.connection = starting;
                self.status = "正在启动单人世界…".into();
            }
            Err(error) => {
                self.local_error = true;
                self.status = error;
            }
        }
    }

    pub fn connect(&mut self) {
        self.connect_remote(|session| {
            QuicSession::connect_file_identity(
                session.address.parse()?,
                session.name.clone(),
                session.certificate.clone(),
                session.identity_path.clone(),
            )
        });
    }

    fn connect_remote<T: Transport + 'static>(
        &mut self,
        connect: impl FnOnce(&Self) -> anyhow::Result<T>,
    ) {
        if !self.prepare_world() {
            return;
        }
        match connect(self) {
            Ok(t) => {
                self.connection = Connection::remote(t);
                self.status = "Connecting...".into();
            }
            Err(e) => self.status = format!("Connection failed: {e:#}"),
        }
    }

    pub fn disconnect(&mut self) {
        if !self.connection.stop(&mut self.retired_transports) {
            return;
        }
        self.clear_world();
        self.status = if self.local_running() {
            "正在保存并关闭单人世界…"
        } else {
            "Disconnected"
        }
        .into();
    }

    pub(super) fn connection_failed(&mut self, reason: String) {
        self.local_error |= self.local_running();
        self.disconnect();
        self.status = reason;
    }

    pub(super) fn poll_workers(&mut self) {
        self.retired_transports
            .retain(|transport| !transport.finished());
        let had_feed = self.connected();
        let Some(result) =
            self.connection
                .poll_local(&mut self.retired_transports, |address, certificate| {
                    QuicSession::connect_identity(
                        address,
                        self.name.clone(),
                        certificate,
                        self.identity_path.clone(),
                    )
                })
        else {
            return;
        };
        if had_feed {
            self.clear_world();
        }
        match result {
            Err(error) => {
                self.local_error = true;
                self.status = error;
            }
            Ok(()) if !self.local_error => self.status = "单人世界已保存并关闭".into(),
            Ok(()) => {}
        }
    }
}
