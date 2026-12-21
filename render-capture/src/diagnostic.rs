use super::*;
use quinn::{rustls, Endpoint};
use serde::Serialize;
use std::path::Path;

// connect_endpoint binds 0.0.0.0. Match its trust store, provider, protocol
// and server name while restricting the diagnostic client socket as well.
pub async fn connect(address: SocketAddr, cert: Vec<u8>) -> Result<(Endpoint, quinn::Connection)> {
    ensure!(address.ip() == std::net::Ipv4Addr::LOCALHOST);
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.into())?;
    let tls = rustls::ClientConfig::builder_with_provider(
        rustls::crypto::aws_lc_rs::default_provider().into(),
    )
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls)?;
    let mut endpoint = Endpoint::client("127.0.0.1:0".parse()?)?;
    endpoint.set_default_client_config(quinn::ClientConfig::new(Arc::new(crypto)));
    let connection = timeout(
        Duration::from_secs(5),
        endpoint.connect(address, "localhost")?,
    )
    .await??;
    Ok((endpoint, connection))
}

pub fn kind(message: &ServerMessage) -> &'static str {
    use ServerMessage::*;
    match message {
        Welcome3d { .. } => "Welcome3d",
        World3d(_) => "World3d",
        GroundPage(_) => "GroundPage",
        ClockSync { .. } => "ClockSync",
        EquipmentState { .. } => "EquipmentState",
        ItemCatalog(_) => "ItemCatalog",
        DistantView { .. } => "DistantView",
        DistantTile { .. } => "DistantTile",
        UnloadColumn { .. } => "UnloadColumn",
        Chunk3d { .. } => "Chunk3d",
        _ => "other",
    }
}

#[derive(Serialize)]
struct Span {
    tick: usize,
    label: &'static str,
    start_ns: u128,
    ns: u128,
}

#[derive(Serialize)]
pub struct Live {
    #[serde(skip)]
    start: Instant,
    #[serde(skip)]
    tick: usize,
    spans: Vec<Span>,
    messages: Vec<Message>,
}

#[derive(Serialize)]
struct Message {
    tick: usize,
    wait: &'static str,
    kind: &'static str,
    bytes: usize,
    start_ns: u128,
    read_ns: u128,
    record_ns: u128,
    apply_ns: u128,
}

impl Live {
    pub fn new(start: Instant) -> Self {
        Self {
            start,
            tick: 0,
            spans: vec![],
            messages: vec![],
        }
    }
    pub fn span(&mut self, label: &'static str, start: Instant) {
        self.spans.push(Span {
            tick: self.tick,
            label,
            start_ns: (start - self.start).as_nanos(),
            ns: start.elapsed().as_nanos(),
        });
        if label == "checkpoint" {
            self.tick += 1;
        }
    }
    pub fn message(
        &mut self,
        wait: &'static str,
        kind: &'static str,
        bytes: usize,
        [start, record, apply]: [Instant; 3],
    ) {
        self.messages.push(Message {
            tick: self.tick,
            wait,
            kind,
            bytes,
            start_ns: (start - self.start).as_nanos(),
            read_ns: (record - start).as_nanos(),
            record_ns: (apply - record).as_nanos(),
            apply_ns: apply.elapsed().as_nanos(),
        });
    }
    pub fn save(&self, root: &Path) -> Result<()> {
        let t = Instant::now();
        fs::write(root.join("live.json"), serde_json::to_vec(self)?)?;
        println!("live_report_ns={}", t.elapsed().as_nanos());
        Ok(())
    }
}
