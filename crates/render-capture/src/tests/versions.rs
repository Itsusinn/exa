use super::*;
use exa_protocol::{
    frontier::ground::{GroundPage, PAGE_SIZE},
    GroundItem3d, FIELD_SUPPLIES,
};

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
            seed: CAPTURE_SEED,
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
        seed: CAPTURE_SEED,
        player_id: 1,
        rotation: [0.; 2],
    };
    let mut live = Receiver::default();
    let mut recorded = Receiver::default();
    for source in 1..=2 {
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let message = RecordedMessage::take(3, &mut rest)?;
            let current = message.common().clone();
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
