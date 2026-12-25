//! Pre-encode a verified A2 stream. No authority, pacing, meshing or login.
use super::*;
use exa_codec::frame;
use serde::Serialize;
use tokio::task::JoinSet;

struct Packet {
    prefix: [u8; frame::HEADER],
    body: Vec<u8>,
}

#[derive(Default, Serialize)]
struct Row {
    tick: u32,
    kind: &'static str,
    bytes: usize,
    source_ns: u128,
    encode_ns: u128,
    decode_ns: u128,
    apply_ns: u128,
    raw_write_ns: u128,
    typed_write_ns: u128,
    read_ns: u128,
    compare_ns: u128,
    received_apply_ns: u128,
}

#[derive(Serialize)]
struct Step {
    tick: u32,
    session: u64,
    end: usize,
    scene_ns: u128,
    check_ns: u128,
}

#[derive(Serialize)]
struct Transfer {
    session: u64,
    typed: bool,
    connect_ns: u128,
    wall_ns: u128,
    join_ns: u128,
    raw_compare_ns: u128,
    close_ns: u128,
}

#[derive(Default, Serialize)]
struct Report {
    id: String,
    load_ns: u128,
    prepare_ns: u128,
    server_ns: u128,
    steps: Vec<Step>,
    messages: Vec<Row>,
    transfers: Vec<Transfer>,
}

fn packet(version: u32, rest: &mut &[u8]) -> Result<(Packet, Row)> {
    let start = Instant::now();
    let mut tail = *rest;
    let msg = RecordedMessage::take(version, &mut tail)?;
    let source_ns = start.elapsed().as_nanos();
    let kind = msg.kind(diagnostic::kind);
    let start = Instant::now();
    let body = msg.encode()?;
    let (prefix, _) = frame::encode(&body).context("frame too large")?;
    let encode_ns = start.elapsed().as_nanos();
    let expected = &rest[..rest.len() - tail.len()];
    ensure!(body == expected, "noncanonical A2 message");
    *rest = tail;
    Ok((
        Packet { prefix, body },
        Row {
            kind,
            bytes: expected.len(),
            source_ns,
            encode_ns,
            ..Default::default()
        },
    ))
}

fn decode(version: u32, p: &Packet) -> Result<RecordedMessage> {
    let body = frame::decode(&p.prefix).map_err(|_| anyhow::anyhow!("invalid prefix"))?;
    let data = body.finish(p.body.clone()).context("invalid length")?;
    RecordedMessage::body(version, &data)
}

// Only the diagnostic endpoint accepts the v1/v2 layouts. A production login
// must still use read_message and reject an R6 registry.
async fn receive_message(
    version: u32,
    stream: &mut quinn::RecvStream,
    expected: &Packet,
) -> Result<RecordedMessage> {
    if version == 3 {
        return Ok(read_message(stream).await?.into());
    }
    ensure!(matches!(version, 1 | 2), "unknown A2 layout");
    let mut prefix = [0; frame::HEADER];
    stream.read_exact(&mut prefix).await?;
    ensure!(
        prefix == expected.prefix,
        "historical frame length mismatch"
    );
    let body = frame::decode(&prefix).map_err(|_| anyhow::anyhow!("invalid prefix"))?;
    let mut data = body.buffer();
    stream.read_exact(&mut data).await?;
    let data = body.finish(data).context("invalid length")?;
    ensure!(
        data == expected.body,
        "historical payload or order mismatch"
    );
    RecordedMessage::body(version, &data)
}

fn check_id(actual: &str, expected: &str) -> Result<()> {
    ensure!(actual == expected, "snapshot.id mismatch");
    Ok(())
}

fn prepare(data: &Dataset, report: &mut Report) -> Result<Vec<Packet>> {
    let mut scene = data.cursor();
    let mut rx = Receiver::default();
    let mut packets = vec![];
    let samples = &data.index().samples;
    ensure!(
        samples.last().is_some_and(|s| s.state.session == 2)
            && samples.iter().any(|s| s.require == Some(Coverage::Full))
            && samples.iter().filter(|s| s.edit.is_some()).count() == 2,
        "expected full two-session A2 tour with both edits"
    );
    for s in samples {
        let tick = s.key.tick;
        let t = Instant::now();
        scene.advance(tick)?;
        let scene_ns = t.elapsed().as_nanos();
        let mut rest = data.delta(tick as usize)?;
        while !rest.is_empty() {
            let (p, mut row) = packet(data.index().version, &mut rest)?;
            row.tick = tick;
            let t = Instant::now();
            let msg = decode(data.index().version, &p)?;
            row.decode_ns = t.elapsed().as_nanos();
            let t = Instant::now();
            msg.apply_at(s.state.session, &mut rx)?;
            row.apply_ns = t.elapsed().as_nanos();
            ensure!(rx.session == s.state.session, "session boundary at {tick}");
            packets.push(p);
            report.messages.push(row);
        }
        ensure!(rx.state()? == s.state);
        report.steps.push(Step {
            tick,
            session: s.state.session,
            end: packets.len(),
            scene_ns,
            check_ns: 0,
        });
    }
    Ok(packets)
}

// Keep Quinn writes on another task. The writer can overlap the reader and
// can stall on flow control. Its timings are not additive with the wall time.
async fn send(mut stream: quinn::SendStream, packets: Arc<[Packet]>) -> Result<Vec<u128>> {
    let mut times = Vec::with_capacity(packets.len());
    for p in packets.iter() {
        let t = Instant::now();
        stream.write_all(&p.prefix).await?;
        stream.write_all(&p.body).await?;
        times.push(t.elapsed().as_nanos());
    }
    stream.finish()?;
    ensure!(stream.stopped().await?.is_none(), "receiver stopped early");
    Ok(times)
}

fn check_raw(mut raw: &[u8], packets: &[Packet]) -> Result<()> {
    for p in packets {
        raw = raw
            .strip_prefix(&p.prefix)
            .and_then(|r| r.strip_prefix(p.body.as_slice()))
            .context("frame or sequence mismatch")?;
    }
    ensure!(raw.is_empty(), "extra bytes");
    Ok(())
}

struct Batch<'a> {
    data: &'a Dataset,
    packets: Arc<[Packet]>,
    steps: &'a mut [Step],
    rows: &'a mut [Row],
}

impl Batch<'_> {
    async fn receive(&mut self, stream: &mut quinn::RecvStream, rx: &mut Receiver) -> Result<()> {
        let mut i = 0;
        for step in &mut *self.steps {
            let sample = &self.data.index().samples[step.tick as usize];
            while i < self.rows.len() && self.rows[i].tick == step.tick {
                let row = &mut self.rows[i];
                let t = Instant::now();
                let msg =
                    receive_message(self.data.index().version, stream, &self.packets[i]).await?;
                row.read_ns = t.elapsed().as_nanos();
                let t = Instant::now();
                ensure!(
                    msg.encode()? == self.packets[i].body,
                    "payload or order mismatch at {}:{i}",
                    step.tick
                );
                row.compare_ns = t.elapsed().as_nanos();
                let t = Instant::now();
                msg.apply_at(step.session, rx)?;
                row.received_apply_ns = t.elapsed().as_nanos();
                ensure!(rx.session == step.session);
                i += 1;
            }
            let t = Instant::now();
            ensure!(rx.state()? == sample.state, "state at {}", step.tick);
            sample.state.check(&rx.model, sample.require)?;
            step.check_ns = t.elapsed().as_nanos();
        }
        ensure!(i == self.packets.len());
        Ok(())
    }

    async fn transfer(
        &mut self,
        server: &quinn::Endpoint,
        cert: &[u8],
        receiver: Option<&mut Receiver>,
    ) -> Result<Transfer> {
        let typed = receiver.is_some();
        let mut raw = if typed {
            vec![]
        } else {
            vec![
                0;
                self.packets
                    .iter()
                    .map(|p| frame::HEADER + p.body.len())
                    .sum()
            ]
        };
        let t = Instant::now();
        let accept = async {
            let peer = server.accept().await.context("endpoint closed")?.await?;
            ensure!(peer.remote_address().ip() == std::net::Ipv4Addr::LOCALHOST);
            Ok::<_, anyhow::Error>(peer)
        };
        let ((client, connection), peer) = tokio::try_join!(
            diagnostic::connect(server.local_addr()?, cert.to_vec()),
            accept
        )?;
        let connect_ns = t.elapsed().as_nanos();
        let mut writer = JoinSet::new();
        let t = Instant::now();
        writer.spawn(send(peer.open_uni().await?, self.packets.clone()));
        let mut stream = connection.accept_uni().await?;
        if let Some(rx) = receiver {
            self.receive(&mut stream, rx).await?;
        } else {
            stream.read_exact(&mut raw).await?;
        }
        ensure!(stream.read(&mut [0]).await?.is_none(), "extra stream data");
        let wall_ns = t.elapsed().as_nanos();
        let t = Instant::now();
        let times = writer.join_next().await.context("missing writer")???;
        let join_ns = t.elapsed().as_nanos();
        ensure!(times.len() == self.rows.len());
        for (row, ns) in self.rows.iter_mut().zip(times) {
            if typed {
                row.typed_write_ns = ns;
            } else {
                row.raw_write_ns = ns;
            }
        }
        let t = Instant::now();
        connection.close(0u32.into(), b"complete");
        peer.closed().await;
        tokio::join!(client.wait_idle(), server.wait_idle());
        let close_ns = t.elapsed().as_nanos();
        let mut raw_compare_ns = 0;
        if !typed {
            let t = Instant::now();
            check_raw(&raw, &self.packets)?;
            raw_compare_ns = t.elapsed().as_nanos();
        }
        Ok(Transfer {
            session: self.steps[0].session,
            typed,
            connect_ns,
            wall_ns,
            join_ns,
            raw_compare_ns,
            close_ns,
        })
    }
}

pub async fn run(dir: PathBuf, id: String) -> Result<()> {
    let t = Instant::now();
    let data = Dataset::load(dir)?;
    check_id(&data.replay().recording().snapshot.id, &id)?;
    let mut report = Report {
        id,
        load_ns: t.elapsed().as_nanos(),
        ..Default::default()
    };
    let t = Instant::now();
    let packets = prepare(&data, &mut report)?;
    report.prepare_ns = t.elapsed().as_nanos();
    let mut packets = packets.into_iter();
    let t = Instant::now();
    let (server, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
    report.server_ns = t.elapsed().as_nanos();
    let mut rx = Receiver::default();
    let mut start = 0;
    for steps in report.steps.chunk_by_mut(|a, b| a.session == b.session) {
        let end = steps.last().context("missing step")?.end;
        let mut batch = Batch {
            data: &data,
            packets: packets.by_ref().take(end - start).collect(),
            rows: &mut report.messages[start..end],
            steps,
        };
        for receiver in [None, Some(&mut rx)] {
            report.transfers.push(
                timeout(
                    Duration::from_secs(120),
                    batch.transfer(&server, &cert, receiver),
                )
                .await??,
            );
        }
        start = end;
    }
    server.close(0u32.into(), b"complete");
    timeout(Duration::from_secs(10), server.wait_idle()).await?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target")
        .join(format!("r10-d2c2-{}", Uuid::new_v4()));
    fs::create_dir(&root)?;
    let t = Instant::now();
    let json = serde_json::to_vec(&report)?;
    let json_ns = t.elapsed().as_nanos();
    let t = Instant::now();
    fs::write(root.join("loopback.json"), json)?;
    let write_ns = t.elapsed().as_nanos();
    println!("{}", root.display());
    println!(
        "steps={} messages={} json_ns={json_ns} write_ns={write_ns}",
        report.steps.len(),
        report.messages.len()
    );
    Ok(())
}

#[cfg(test)]
#[path = "tests/wire.rs"]
mod wire;
#[cfg(test)]
mod tests {
    use super::*;
    use exa_protocol::frontier::ground::{GroundPage, GroundUpdate, INLINE_LIMIT};

    fn catalog35() -> Result<Vec<u8>> {
        #[derive(Serialize)]
        enum Old {
            ItemCatalog(Vec<ItemDefinition>),
        }
        let rows = serde_json::from_str(include_str!("tests/r6-items.json"))?;
        Ok(rmp_serde::to_vec(&Old::ItemCatalog(rows))?)
    }

    #[test]
    fn catalog_packets_preserve_boundaries_and_reject_mixed_layouts() -> Result<()> {
        let old = catalog35()?;
        let current = rmp_serde::to_vec(&ServerMessage::ItemCatalog(
            exa_server::items::registry()?.clone(),
        ))?;
        let historical36 = wire::catalog36()?;
        for (version, bytes, other) in [(1, &old, 2), (2, &historical36, 1), (3, &current, 1)] {
            let batch = [bytes.as_slice(), bytes.as_slice()].concat();
            let mut rest = batch.as_slice();
            let (mut p, row) = packet(version, &mut rest)?;
            assert_eq!(row.kind, "ItemCatalog");
            assert_eq!(rest, bytes.as_slice());
            assert_eq!(p.body, *bytes);
            assert_eq!(decode(version, &p)?.encode()?, *bytes);
            let raw = [p.prefix.as_slice(), bytes.as_slice()].concat();
            check_raw(&raw, std::slice::from_ref(&p))?;
            assert!(packet(other, &mut rest).is_err());
            assert_eq!(rest, bytes.as_slice());
            assert!(decode(other, &p).is_err());
            p.body.push(0);
            p.prefix = frame::encode(&p.body).unwrap().0;
            assert!(decode(version, &p).is_err());
        }
        assert!(RecordedMessage::body(1, &old[..old.len() - 1]).is_err());
        assert!(RecordedMessage::body(3, &old).is_err());
        assert_eq!(RecordedMessage::body(3, &current)?.encode()?, current);
        assert!(RecordedMessage::body(4, &current).is_err());
        Ok(())
    }

    fn world_packets() -> Result<Vec<(u32, Packet)>> {
        let old = wire::old_world(wire::snapshot())?;
        let rows: Vec<_> = (1..=INLINE_LIMIT + 1)
            .map(|id| GroundItem3d {
                id: id as u32,
                position: [0., 1., 0.],
                item_id: FIELD_SUPPLIES.into(),
                instance: None,
            })
            .collect();
        let page = ServerMessage::GroundPage(GroundPage::from_slice(1, 9, &rows, 0).unwrap());
        let current = wire::frame(9, 123, GroundUpdate::Paged { total: rows.len() });
        let mut packets = Vec::new();
        for (version, bytes, kind) in [
            (1, old.clone(), "LegacyWorld3d"),
            (2, old, "LegacyWorld3d"),
            (3, rmp_serde::to_vec(&page)?, "GroundPage"),
            (3, rmp_serde::to_vec(&current)?, "World3d"),
        ] {
            let mut rest = bytes.as_slice();
            let (p, row) = packet(version, &mut rest)?;
            assert!(rest.is_empty());
            assert_eq!(row.kind, kind);
            assert_eq!(decode(version, &p)?.encode()?, bytes);
            assert!(decode(if version == 3 { 2 } else { 3 }, &p).is_err());
            packets.push((version, p));
        }
        Ok(packets)
    }

    #[tokio::test]
    async fn historical_quic_reads_exact_frame_without_relaxing_live_decode() -> Result<()> {
        timeout(Duration::from_secs(15), async {
            let (server, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
            let accept = async {
                server
                    .accept()
                    .await
                    .context("closed")?
                    .await
                    .map_err(anyhow::Error::from)
            };
            let ((client, connection), peer) =
                tokio::try_join!(diagnostic::connect(server.local_addr()?, cert), accept)?;
            let old = catalog35()?;
            let (p, _) = packet(1, &mut old.as_slice())?;
            let mut outgoing = peer.open_uni().await?;
            for _ in 0..3 {
                outgoing.write_all(&p.prefix).await?;
                outgoing.write_all(&p.body).await?;
            }
            let packets = world_packets()?;
            for (_, object) in &packets {
                outgoing.write_all(&object.prefix).await?;
                outgoing.write_all(&object.body).await?;
            }
            // A bare v36 world sent to the actual production decoder.
            outgoing.write_all(&packets[1].1.prefix).await?;
            outgoing.write_all(&packets[1].1.body).await?;
            outgoing.finish()?;
            let mut incoming = connection.accept_uni().await?;
            let msg = receive_message(1, &mut incoming, &p).await?;
            assert_eq!(msg.encode()?, old);
            let mut wrong = Packet {
                prefix: p.prefix,
                body: p.body.clone(),
            };
            wrong.body[20] ^= 1;
            let error = receive_message(1, &mut incoming, &wrong)
                .await
                .err()
                .context("accepted wrong payload")?;
            assert!(error.to_string().contains("historical payload"));
            let error = read_message(&mut incoming).await.unwrap_err();
            assert!(
                format!("{error:#}").contains("missing or invalid vehicle part"),
                "{error:#}"
            );
            for (version, object) in &packets {
                let got = receive_message(*version, &mut incoming, object).await?;
                assert_eq!(got.encode()?, object.body);
            }
            assert!(read_message(&mut incoming).await.is_err());
            ensure!(incoming.read(&mut [0]).await?.is_none());
            connection.close(0u32.into(), b"done");
            peer.closed().await;
            server.close(0u32.into(), b"done");
            tokio::join!(client.wait_idle(), server.wait_idle());
            Ok(())
        })
        .await?
    }

    #[test]
    fn exact_id_and_order_required() -> Result<()> {
        check_id("sha256-a", "sha256-a")?;
        ensure!(check_id("sha256-ab", "sha256-a").is_err());
        let messages = [
            ServerMessage::UnloadColumn { column: [0, 1] },
            ServerMessage::UnloadColumn { column: [1, 0] },
        ];
        let mut bytes = vec![];
        let mut wire = vec![];
        for m in &messages {
            let body = rmp_serde::to_vec(m)?;
            wire.extend(frame::encode(&body).unwrap().0);
            wire.extend(&body);
            bytes.extend(body);
        }
        let mut rest = bytes.as_slice();
        let mut packets = [packet(2, &mut rest)?.0, packet(2, &mut rest)?.0];
        ensure!(rest.is_empty());
        for (packet, msg) in packets.iter().zip(messages) {
            ensure!(decode(2, packet)?.common() == Some(&msg));
        }
        check_raw(&wire, &packets)?;
        ensure!(check_raw(&wire[1..], &packets).is_err());
        ensure!(check_raw(&wire[..wire.len() - 1], &packets).is_err());
        wire.push(0);
        ensure!(check_raw(&wire, &packets).is_err());
        wire.pop();
        packets.reverse();
        ensure!(check_raw(&wire, &packets).is_err());
        packets[0].prefix = [0xff; frame::HEADER];
        ensure!(decode(2, &packets[0]).is_err());
        packets[1].body.pop();
        ensure!(decode(2, &packets[1]).is_err());
        ensure!(packet(2, &mut &bytes[..bytes.len() - 1 - packets[0].body.len()]).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn loopback_checks_certificate_and_closes() -> Result<()> {
        timeout(Duration::from_secs(15), async {
            let (server, cert) = make_server_endpoint("127.0.0.1:0".parse()?)?;
            let (other, wrong) = make_server_endpoint("127.0.0.1:0".parse()?)?;
            let address = server.local_addr()?;
            let accept = || async { server.accept().await.unwrap().await };
            let (client, _) = tokio::join!(diagnostic::connect(address, wrong), accept());
            let error = client.err().context("accepted unrelated certificate")?;
            ensure!(
                error.to_string().contains("invalid peer certificate"),
                "{error:?}"
            );
            let (client, peer) = tokio::join!(diagnostic::connect(address, cert), accept());
            let (endpoint, connection) = client?;
            ensure!(endpoint.local_addr()?.ip() == std::net::Ipv4Addr::LOCALHOST);
            connection.close(0u32.into(), b"done");
            peer?.closed().await;
            server.close(0u32.into(), b"done");
            other.close(0u32.into(), b"done");
            tokio::join!(endpoint.wait_idle(), server.wait_idle(), other.wait_idle());
            Ok(())
        })
        .await?
    }
}
