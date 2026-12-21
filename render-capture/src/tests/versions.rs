use super::*;
use exa_protocol::{
    frontier::ground::{GroundPage, PAGE_SIZE},
    GroundItem3d, FIELD_SUPPLIES,
};

fn v2(catalog: &[u8]) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let (sample, bytes) = sample_and_messages(2, catalog)?;
    let index = Index {
        version: 2,
        producer: Some(Producer {
            protocol: 36,
            collector_sha256: "cd".repeat(32),
        }),
        seed: R6_SEED,
        address: "127.0.0.1:10000".into(),
        world_created_ms: 1,
        samples: vec![sample],
    };
    let metadata = serde_json::to_vec_pretty(&index)?;
    let track = json!({
        "version":2,"protocol":36,"collector_sha256":"cd".repeat(32),"hz":30,"view":R6_VIEW,
        "snapshot":{"source":"capture","mode":"sandbox","seed":"12345","center":[0,0],
            "sim_tick":"7","clock_tick":"7","id":format!("sha256-{}",sha256(&[metadata.as_slice(),&bytes].concat()))},
        "camera":[index.samples[0].key],"events":[],"checkpoints":[]
    });
    Ok((serde_json::to_vec(&track)?, metadata, bytes))
}

#[test]
fn v2_preserves_original_catalog_snapshot_and_clock_but_is_read_only() -> Result<()> {
    let catalog = wire::catalog36()?;
    assert_eq!(catalog.len(), 3605);
    assert_eq!(
        sha256(&catalog),
        "29f60d1546e101f4f3b133135ebf2afd745a80a9ab25fbedd1382ce052596e0f"
    );
    let (track, metadata, bytes) = v2(&catalog)?;
    let data = Dataset::decode(&track, metadata.clone(), bytes.clone())?;
    assert_eq!(data.delta(0)?, bytes);
    let mut scene = data.cursor();
    scene.advance(0)?;
    assert_eq!(
        scene.model().item_registry.as_ref().unwrap().iter().len(),
        63
    );
    assert!(scene.r6_items().is_none());
    assert!(scene.model().online().is_none());
    assert!(data.index().samples[0].state.frame.is_none());
    let recorded = data.replay().recording();
    assert_eq!((recorded.version, recorded.protocol), (2, 36));
    assert_eq!(
        (recorded.snapshot.sim_tick, recorded.snapshot.clock_tick),
        (7, 7)
    );
    assert!(Dataset::from_parts(metadata.clone(), bytes.clone()).is_err());
    let mut bad = recorded.clone();
    bad.version = 3;
    bad.protocol = 37;
    assert!(Dataset::decode(&serde_json::to_vec(&bad)?, metadata.clone(), bytes.clone()).is_err());
    let mut bad_index: Index = serde_json::from_slice(&metadata)?;
    bad_index.producer.as_mut().unwrap().protocol = 37;
    assert!(Dataset::decode(&track, serde_json::to_vec(&bad_index)?, bytes.clone()).is_err());
    let mut damaged = bytes;
    damaged[0] ^= 1;
    assert!(Dataset::decode(&track, metadata, damaged).is_err());
    let mut changed = catalog.clone();
    // A display-only change still decodes as a valid registry but is not v36.
    let pos = changed.windows(8).position(|w| w == b"Supplies").unwrap();
    changed[pos] = b's';
    rmp_serde::from_slice::<ServerMessage>(&changed)?;
    for bad in [
        historical_catalog()?,
        changed,
        vec![],
        [catalog.as_slice(), &catalog].concat(),
    ] {
        let (track, meta, bytes) = v2(&bad)?;
        let input = Dataset::decode(&track, meta, bytes)?;
        assert!(input.cursor().advance(0).is_err());
    }
    Ok(())
}

#[test]
fn exact_historical_world_boundaries_and_no_production_fallback() -> Result<()> {
    let bare = wire::old_world(wire::snapshot())?;
    // Independent v35/v36 bytes: body vectors are f32, inventory has 36 slots.
    let mut expected = b"\x81\xa7World3d\x9b\xc0\x7b\x93".to_vec();
    let zero_vector = [0x93, 0xca, 0, 0, 0, 0, 0xca, 0, 0, 0, 0, 0xca, 0, 0, 0, 0];
    expected.extend(zero_vector);
    expected.extend(zero_vector);
    expected.extend([0xc2, 0xc3, 0x90, 0x90, 100, 0x93, 0xdc, 0, 36]);
    expected.extend([0xc0; 36]);
    expected.extend([0, 0, 0x90, 0xc0, 0xa0]);
    assert_eq!(bare, expected);
    assert!(rmp_serde::from_slice::<ServerMessage>(&bare).is_err());
    let wrapped = rmp_serde::to_vec(&wire::frame(9, 123, GroundUpdate::Inline))?;
    let page = rmp_serde::to_vec(&pages()[0])?;
    let mut forged = bare.clone();
    forged[2] = b'X';
    let mut alias = vec![0x81, 0xd9, 7];
    alias.extend_from_slice(&bare[2..]);
    let mut oversized = wire::snapshot();
    oversized.container_error = "x".repeat(exa_codec::frame::MAX_BODY);
    let oversized = wire::old_world(oversized)?;
    let mut expanded = bare.clone();
    expanded.splice(11..12, [0xcc, 123]); // Same ACK in non-minimal form.
    for (version, bytes) in [(1, &bare), (2, &bare), (3, &wrapped)] {
        let combined = [bytes.as_slice(), bytes.as_slice()].concat();
        let mut input = combined.as_slice();
        let message = RecordedMessage::take(version, &mut input)?;
        assert_eq!(message.encode()?, *bytes);
        assert_eq!(message.common().is_some(), version == 3);
        assert_eq!(input, bytes.as_slice());
        assert!(RecordedMessage::body(version, &combined).is_err());
        for end in 0..bytes.len() {
            assert!(RecordedMessage::body(version, &bytes[..end]).is_err());
        }
        for wrong in [&forged, &alias, if version == 3 { &bare } else { &wrapped }] {
            assert!(RecordedMessage::body(version, wrong).is_err());
        }
    }
    for version in [1, 2] {
        assert!(RecordedMessage::body(version, &page).is_err());
        assert!(RecordedMessage::body(version, &expanded).is_err());
        assert!(RecordedMessage::body(version, &oversized).is_err());
        let mut rx = Receiver::default();
        let catalog = if version == 1 {
            historical_catalog()?
        } else {
            wire::catalog36()?
        };
        let (_, bytes) = sample_and_messages(version, &catalog)?;
        let mut input = bytes.as_slice();
        while !input.is_empty() {
            RecordedMessage::take(version, &mut input)?.apply(&mut rx)?;
        }
        assert_eq!(rx.ack, 123);
        let mut stale = wire::snapshot();
        stale.seq = 122;
        assert!(RecordedMessage::body(version, &wire::old_world(stale)?)?
            .apply(&mut rx)
            .is_err());
        let mut outside = wire::snapshot();
        outside.body.position[0] = 32768.;
        assert!(RecordedMessage::body(version, &wire::old_world(outside)?)?
            .apply(&mut rx)
            .is_err());
        assert!(RecordedMessage::body(3, &wrapped)?.apply(&mut rx).is_err());
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            RecordedMessage::take(version, &mut rest)?.apply_at(2, &mut rx)?;
        }
        assert_eq!(rx.session, 2);
        assert!(rx.model.online().is_none());
        assert_eq!(rx.state()?.frame, None);
    }
    Ok(())
}

fn pages() -> [ServerMessage; 2] {
    let rows: Vec<_> = (1..=PAGE_SIZE + 1)
        .map(|id| GroundItem3d {
            id: id as u32,
            position: [0., 1., 0.],
            item_id: FIELD_SUPPLIES.into(),
            instance: None,
        })
        .collect();
    [0, PAGE_SIZE].map(|offset| {
        ServerMessage::GroundPage(GroundPage::from_slice(1, 9, &rows, offset).unwrap())
    })
}

fn with_messages(index: &Index, bytes: &[u8]) -> Result<Dataset> {
    let mut index: Index = serde_json::from_slice(&serde_json::to_vec(index)?)?;
    index.samples.last_mut().unwrap().end = bytes.len();
    Dataset::from_parts(serde_json::to_vec(&index)?, bytes.to_vec())
}

#[test]
fn v3_pages_commit_only_with_the_matching_world_and_never_cross_samples() -> Result<()> {
    let (mut index, mut bytes) = fixture()?;
    let normal = rmp_serde::to_vec(&wire::frame(9, 123, GroundUpdate::Inline))?;
    assert!(bytes.ends_with(&normal));
    bytes.truncate(bytes.len() - normal.len());
    let pages = pages();
    let page = rmp_serde::to_vec(&pages[0])?;
    let mut damaged = page.clone();
    damaged[2] = b'X';
    for bad in [&damaged[..], &page[..page.len() - 1]] {
        assert!(RecordedMessage::body(3, bad).is_err());
    }
    assert_eq!(RecordedMessage::body(3, &page)?.encode()?, page);
    let mut input = bytes.clone();
    rmp_serde::encode::write(&mut input, &pages[0])?;
    let split = input.len();
    let mut complete = input.clone();
    rmp_serde::encode::write(&mut complete, &pages[1])?;
    let world = wire::frame(
        9,
        123,
        GroundUpdate::Paged {
            total: PAGE_SIZE + 1,
        },
    );
    for partial in [&input, &complete] {
        let d = with_messages(&index, partial)?;
        let error = d.cursor().advance(0).unwrap_err();
        assert!(error.to_string().contains("unfinished"), "{error:#}");
    }
    for wrong in [
        pages[0].clone(),
        world.clone(),
        ServerMessage::Welcome3d {
            player_id: 2,
            seed: R6_SEED,
            rotation: [0.; 2],
        },
        ServerMessage::ClockSync {
            mode: GameMode::Sandbox,
            clock: Default::default(),
        },
    ] {
        let mut bad = input.clone();
        rmp_serde::encode::write(&mut bad, &wrong)?;
        assert!(with_messages(&index, &bad)?.cursor().advance(0).is_err());
    }
    let mut wrong_tick = complete.clone();
    rmp_serde::encode::write(
        &mut wrong_tick,
        &wire::frame(
            10,
            123,
            GroundUpdate::Paged {
                total: PAGE_SIZE + 1,
            },
        ),
    )?;
    assert!(with_messages(&index, &wrong_tick)?
        .cursor()
        .advance(0)
        .is_err());
    rmp_serde::encode::write(&mut complete, &world)?;
    let d = with_messages(&index, &complete)?;
    let mut scene = d.cursor();
    scene.advance(0)?;
    assert_eq!(scene.model().ground_items().len(), PAGE_SIZE + 1);
    let mut second: Sample = serde_json::from_slice(&serde_json::to_vec(&index.samples[0])?)?;
    second.key.tick = 1;
    second.state.frame = Some(FrameStamp { tick: 10, ack: 124 });
    index.samples[0].end = complete.len();
    index.samples.push(second);
    let delta = wire::frame(
        10,
        124,
        GroundUpdate::Delta {
            base_tick: 9,
            before: PAGE_SIZE + 1,
            removed: vec![1],
        },
    );
    rmp_serde::encode::write(&mut complete, &delta)?;
    let d = with_messages(&index, &complete)?;
    let mut scene = d.cursor();
    scene.advance(0)?;
    scene.advance(1)?;
    assert_eq!(scene.model().ground_items().len(), PAGE_SIZE);
    index.samples[0].end = split;
    assert!(with_messages(&index, &complete)?
        .cursor()
        .advance(0)
        .is_err());
    Ok(())
}

#[test]
fn v3_live_and_recorded_receivers_agree_and_reject_stale_sources() -> Result<()> {
    let (mut index, bytes) = fixture()?;
    let welcome = ServerMessage::Welcome3d {
        seed: R6_SEED,
        player_id: 1,
        rotation: [0.; 2],
    };
    let mut live = Receiver::default();
    let mut recorded = Receiver::default();
    for source in 1..=2 {
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let message = RecordedMessage::take(3, &mut rest)?;
            let current = message.common().unwrap().clone();
            live.apply_from(source, current)?;
            message.apply_at(source, &mut recorded)?;
        }
        assert!(live.model.online().is_some());
        assert_eq!(live.session, source);
        assert_eq!(live.state()?, recorded.state()?);
        assert_eq!(live.state()?.frame, Some(FrameStamp { tick: 9, ack: 123 }));
    }
    let previous = live.state()?;
    assert!(live
        .apply_from(1, wire::frame(10, 124, GroundUpdate::Inline))
        .is_err());
    assert_eq!(live.state()?, previous);
    assert!(live.apply_from(2, welcome.clone()).is_err());
    assert!(live
        .apply_from(2, wire::frame(10, 122, GroundUpdate::Inline))
        .is_err());
    assert_eq!(live.ack, 123);
    assert!(recorded
        .apply_from(2, wire::frame(11, 124, GroundUpdate::Inline))
        .is_err());
    assert_eq!(recorded.ack, 123);

    let mut second: Sample = serde_json::from_slice(&serde_json::to_vec(&index.samples[0])?)?;
    second.state.session = 2;
    second.key.tick = 1;
    index.samples.push(second);
    let both = [bytes.as_slice(), &bytes].concat();
    let d = with_messages(&index, &both)?;
    let mut scene = d.cursor();
    scene.advance(0)?;
    scene.advance(1)?;
    let mut partial = bytes.clone();
    rmp_serde::encode::write(&mut partial, &welcome)?;
    let incomplete = with_messages(&index, &partial)?;
    let mut scene = incomplete.cursor();
    scene.advance(0)?;
    assert!(scene.advance(1).is_err());
    assert!(scene.advance(1).is_err());
    index.samples[0].end += rmp_serde::to_vec(&welcome)?.len();
    assert!(with_messages(&index, &both)?.cursor().advance(0).is_err());
    Ok(())
}

#[test]
fn v3_stamp_and_login_are_mandatory_even_with_a_new_digest() -> Result<()> {
    let (mut index, bytes) = fixture()?;
    let stamp = index.samples[0].state.frame.unwrap();
    index.samples[0].state.frame = None;
    assert!(with_messages(&index, &bytes).is_err());
    let mut explicit_null = serde_json::to_value(&index)?;
    explicit_null["samples"][0]["state"]["frame"] = Value::Null;
    assert!(serde_json::from_value::<Index>(explicit_null).is_err());
    for wrong in [
        FrameStamp { tick: 10, ..stamp },
        FrameStamp { ack: 122, ..stamp },
    ] {
        index.samples[0].state.frame = Some(wrong);
        let d = with_messages(&index, &bytes)?;
        let error = d.cursor().advance(0).unwrap_err();
        assert!(error.to_string().contains("state mismatch"));
    }
    index.samples[0].state.frame = Some(stamp);
    let mut rest = bytes.as_slice();
    for _ in 0..3 {
        RecordedMessage::take(3, &mut rest)?;
        let d = with_messages(&index, &bytes[..bytes.len() - rest.len()])?;
        let error = d.cursor().advance(0).unwrap_err();
        assert!(error.to_string().contains("unfinished"));
    }
    let mut live = Receiver::default();
    assert!(live
        .apply_from(1, wire::frame(9, 1, GroundUpdate::Inline))
        .is_err());
    let mut rest = bytes.as_slice();
    for _ in 0..3 {
        RecordedMessage::take(3, &mut rest)?.apply(&mut live)?;
    }
    let mut outside = wire::frame(9, 1, GroundUpdate::Inline);
    if let ServerMessage::World3d(w) = &mut outside {
        w.snapshot.body.position[0] = 32768.;
    }
    assert!(live.apply_from(1, outside).is_err());
    let mut no_owner = wire::frame(9, 1, GroundUpdate::Inline);
    if let ServerMessage::World3d(w) = &mut no_owner {
        w.snapshot.actors.clear();
    }
    assert!(live.apply_from(1, no_owner).is_err());
    assert_eq!(live.ack, 0);
    assert!(!live.complete());
    Ok(())
}

#[test]
fn historical_clocks_allow_equal_ticks_but_reject_regression() -> Result<()> {
    for (version, catalog) in [(1, historical_catalog()?), (2, wire::catalog36()?)] {
        let (_, bytes) = sample_and_messages(version, &catalog)?;
        let mut rx = Receiver::default();
        let mut stream = bytes.as_slice();
        while !stream.is_empty() {
            RecordedMessage::take(version, &mut stream)?.apply_at(1, &mut rx)?;
        }
        let mut earlier = exa_protocol::WorldClock::default();
        for _ in 0..4 {
            earlier.advance_tick();
        }
        let mut later = earlier;
        later.advance_tick();
        let sync = |clock| ServerMessage::ClockSync {
            mode: GameMode::Sandbox,
            clock,
        };
        for time in [later, later] {
            RecordedMessage::body(version, &rmp_serde::to_vec(&sync(time))?)?
                .apply_at(1, &mut rx)?;
        }
        let err = RecordedMessage::body(version, &rmp_serde::to_vec(&sync(earlier))?)?
            .apply_at(1, &mut rx)
            .unwrap_err();
        assert!(err.to_string().contains("clock regression"));
        assert_eq!(rx.model.calendar, Some((GameMode::Sandbox, later)));
        let mut reconnect = bytes.as_slice();
        RecordedMessage::take(version, &mut reconnect)?.apply_at(2, &mut rx)?;
        let err = RecordedMessage::take(version, &mut reconnect)?
            .apply_at(2, &mut rx)
            .unwrap_err();
        assert!(err.to_string().contains("clock regression"));
    }
    Ok(())
}
