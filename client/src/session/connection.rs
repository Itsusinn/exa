//! Own exactly the resources of the current connection. A closing authority
//! keeps its save lock until Finished, but can no longer accept Ready.
use super::*;

#[derive(Default)]
pub(super) enum Connection {
    #[default]
    Offline,
    Demo,
    Remote(Box<dyn Transport>),
    Starting(LocalServer),
    Local(LocalServer, Box<dyn Transport>),
    Saving(LocalServer),
}

impl Connection {
    pub(super) fn transport(&self) -> Option<&dyn Transport> {
        match self {
            Self::Remote(t) | Self::Local(_, t) => Some(t.as_ref()),
            _ => None,
        }
    }

    pub(super) fn poll(&mut self) -> Option<NetworkEvent> {
        match self {
            Self::Remote(t) | Self::Local(_, t) => t.poll(),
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
            Connection::Remote(t) => (None, Some(t)),
            Connection::Local(server, t) => (Some(server), Some(t)),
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
                            self.connection = Connection::Local(server, Box::new(transport));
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
                    self.status = format!("单人世界错误：{e:#}");
                } else if !self.local_error {
                    self.status = "单人世界已保存并关闭".into();
                }
            }
            _ => {}
        }
    }
}
