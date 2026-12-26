use super::*;

fn routing() -> (Session, fixture::Peer) {
    let mut session = Session::default();
    let peer = fixture::Peer::attach(&mut session);
    peer.login(&mut session);
    session.model.inventory.slots[0] = Some(InventoryEntry {
        instance: None,
        item_id: PIPE_ITEM.into(),
        quantity: 4,
    });
    for (id, z) in [(1, 10), (2, 5)] {
        let pipe = equipment::routed_pipe([5, 5, z], [4, 5], id, 0);
        session.model.terrain.equipment.insert(id, pipe);
    }
    session.toggle_pipe_mode();
    session.click_pipe_route(std::f32::consts::PI, 0.);
    assert!(matches!(
        peer.outgoing.try_recv(),
        Ok(ClientMessage::Equipment(
            1,
            EquipmentCommand::BeginPipe { request_id: 1, .. }
        ))
    ));
    peer.push(ServerMessage::PipeRouteReply(PipeRouteReply {
        request_id: 1,
        stage: PipeRouteStage::Started,
        anchor: Some(PipeAnchor {
            id: 1,
            revision: 0,
            port: 0,
        }),
        message: "started".into(),
    }));
    session.tick();
    session.update_pipe_route(0., 0.);
    assert_eq!(session.pipe_plan.len(), 4, "{}", session.pipe_status);
    (session, peer)
}

#[test]
fn preview_tracks_geometry_terrain_and_lost_target_but_ignores_runtime_readings() {
    let (mut session, _peer) = routing();
    let initial = session.pipe_plan_revision;
    session.model.equipment_revision += 1;
    session.update_pipe_route(0., 0.);
    assert_eq!(session.pipe_plan_revision, initial);
    session.model.equipment_geometry_revision += 1;
    session.update_pipe_route(0., 0.);
    assert_eq!(session.pipe_plan_revision, initial + 1);
    session.model.revision += 1;
    session.update_pipe_route(0., 0.);
    assert_eq!(session.pipe_plan_revision, initial + 2);

    for _ in 0..2 {
        session.update_pipe_route(std::f32::consts::FRAC_PI_2, 0.);
        assert!(session.pipe_target.is_none() && session.pipe_plan.is_empty());
        assert_eq!(session.pipe_plan_revision, initial + 3);
    }
    session.update_pipe_route(0., 0.);
    assert_eq!(session.pipe_plan.len(), 4);
    assert_eq!(session.pipe_plan_revision, initial + 4);
}

fn revise_port_owner(session: &mut Session, peer: &fixture::Peer, id: u64) {
    let geometry = session.model.equipment_geometry_revision;
    let mut devices: Vec<_> = session
        .model
        .terrain
        .equipment
        .values()
        .cloned()
        .map(EquipmentSnapshot::from)
        .collect();
    devices.iter_mut().find(|d| d.id == id).unwrap().revision += 1;
    peer.push(ServerMessage::EquipmentState {
        revision: session.model.equipment_revision + 1,
        devices,
    });
    session.tick();
    assert_eq!(session.model.terrain.equipment[&id].revision, 1);
    assert_eq!(session.model.equipment_geometry_revision, geometry);
}

#[test]
fn a_revised_start_cannot_submit_cached_cells_before_the_authority_revokes_it() {
    let (mut session, peer) = routing();
    let initial = session.pipe_plan_revision;
    revise_port_owner(&mut session, &peer, 1);
    session.click_pipe_route(0., 0.);
    assert_eq!(peer.outgoing.try_recv().ok(), None);
    assert!(session.pipe_plan.is_empty());
    assert_eq!(session.pipe_status, "pipe anchor revision changed");
    assert_eq!(session.pipe_pending(), None);
    assert_eq!(session.pipe_plan_revision, initial + 1);
    session.update_pipe_route(0., 0.);
    assert_eq!(session.pipe_plan_revision, initial + 1);
    peer.push(ServerMessage::PipeRouteReply(PipeRouteReply {
        request_id: 1,
        stage: PipeRouteStage::Cancelled,
        anchor: None,
        message: "revoked".into(),
    }));
    session.tick();
    assert!(!session.pipe_mode());
    assert_eq!(session.pipe_status, "revoked");
}

#[test]
fn revised_target_is_replanned_but_a_submitted_route_keeps_its_receipt() {
    let (mut session, peer) = routing();
    let initial = session.pipe_plan_revision;
    revise_port_owner(&mut session, &peer, 2);
    session.click_pipe_route(0., 0.);
    let plan = session.pipe_plan.clone();
    assert_eq!(session.pipe_plan_revision, initial + 1);
    let ClientMessage::Equipment(
        1,
        EquipmentCommand::LayPipe {
            request_id,
            start,
            end,
            cells,
            ..
        },
    ) = peer.outgoing.try_recv().unwrap()
    else {
        panic!("expected a route to the new revision");
    };
    assert_eq!(request_id, 2);
    assert_eq!(start, session.pipe_start().unwrap());
    assert_eq!(
        end,
        PipeAnchor {
            id: 2,
            port: 1,
            revision: 1
        }
    );
    assert_eq!(
        cells,
        plan.iter().map(|(cell, _)| *cell).collect::<Vec<_>>()
    );
    revise_port_owner(&mut session, &peer, 1);
    session.click_pipe_route(0., 0.);
    assert_eq!(session.pipe_pending(), Some(request_id));
    assert_eq!(session.pipe_plan, plan);
    assert!(peer.outgoing.try_recv().is_err());
    peer.push(ServerMessage::PipeRouteReply(PipeRouteReply {
        request_id,
        stage: PipeRouteStage::Laid,
        anchor: None,
        message: "accepted".into(),
    }));
    session.tick();
    assert_eq!(session.pipe_pending(), None);
    assert!(session.pipe_mode() && session.pipe_plan.is_empty());
    assert_eq!(session.pipe_status, "accepted");
}

#[test]
fn failed_lay_preserves_preview_until_retried_and_rejected_with_an_anchor() {
    let (mut session, peer) = routing();
    let initial = session.pipe_plan_revision;
    let start = session.pipe_start().unwrap();
    let plan = session.pipe_plan.clone();
    assert!(session.needs(NeedsAction::Claim));
    session.click_pipe_route(0., 0.);
    assert_eq!(session.pipe_pending(), None);
    assert_eq!(session.pipe_plan, plan);
    assert!(matches!(
        peer.outgoing.try_recv(),
        Ok(ClientMessage::Needs(_))
    ));

    session.click_pipe_route(0., 0.);
    assert_eq!(
        peer.outgoing.try_recv().unwrap(),
        ClientMessage::Equipment(
            1,
            EquipmentCommand::LayPipe {
                request_id: 2,
                start,
                end: session.pipe_target.unwrap(),
                cells: plan.iter().map(|(cell, _)| *cell).collect(),
                yaw: 0.,
                pitch: 0.,
                inventory_revision: session.model.inventory.revision,
            }
        )
    );
    session.update_pipe_route(std::f32::consts::FRAC_PI_2, 0.);
    assert_eq!(session.pipe_pending(), Some(2));
    assert_eq!(session.pipe_plan, plan);
    assert_eq!(session.pipe_plan_revision, initial);
    peer.push(ServerMessage::PipeRouteReply(PipeRouteReply {
        request_id: 2,
        stage: PipeRouteStage::Rejected,
        anchor: Some(start),
        message: "retry".into(),
    }));
    session.tick();
    assert_eq!(session.pipe_start(), Some(start));
    assert!(session.pipe_pending().is_none() && session.pipe_plan.is_empty());
    assert_eq!(session.pipe_plan_revision, initial + 1);
    session.update_pipe_route(0., 0.);
    assert_eq!(session.pipe_plan, plan);
    assert_eq!(session.pipe_plan_revision, initial + 2);
    assert!(peer.outgoing.try_recv().is_err());
}
