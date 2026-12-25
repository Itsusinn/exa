use super::*;
use exa_client::session::Session;
use exa_client_core::voxel::Client3d;

pub(super) struct Pair {
    pub alice: Session,
    pub bob: Client3d,
    source: crate::online::Connection,
    seq: u32,
    send: quinn::SendStream,
    recv: quinn::RecvStream,
    connection: quinn::Connection,
    client: quinn::Endpoint,
    world: Arc<Mutex<VoxelWorld>>,
    stop: oneshot::Sender<()>,
    server: tokio::task::JoinHandle<anyhow::Result<()>>,
}

pub(super) fn aim(model: &Client3d, id: u64) -> (f32, f32) {
    let d = &model.terrain.equipment[&id];
    let [x, y, z] = model.body.position;
    let [ox, oy, oz] = d.origin.map(|n| n as f32);
    let [sx, sy, sz] = d.size().map(|n| n as f32 / 2.);
    let (dx, dz) = (ox + sx - x, oz + sz - z);
    let yaw = dx.atan2(-dz);
    let pitch = (oy + sy - y - exa_simulation::EYE_HEIGHT).atan2(dx.hypot(dz));
    let hit = exa_simulation::equipment::target(&model.terrain, model.body.position, yaw, pitch);
    assert_eq!(hit.and_then(|h| h.equipment), Some(id));
    (yaw, pitch)
}

impl Pair {
    pub async fn connect(fixture: &Fixture) -> Self {
        let path = fixture.root.join("world.bin");
        let world = Arc::new(Mutex::new(
            VoxelWorld::open_or_create(&path, GameMode::Survival).unwrap(),
        ));
        let (endpoint, cert) = make_server_endpoint("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = endpoint.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let server = tokio::spawn(serve_endpoint(endpoint, world.clone(), async {
            let _ = stopped.await;
        }));

        let certificate = fixture.root.join("server.cert.der");
        std::fs::write(&certificate, &cert).unwrap();
        let mut alice = Session::default();
        alice.address = address.to_string();
        alice.name = "Alice".into();
        alice.identity_path = fixture.root.join("alice.uuid");
        alice.certificate = certificate.to_str().unwrap().into();
        alice.connect();
        let (client, connection) = connect_endpoint(address, cert).await.unwrap();
        let source = crate::online::Connection::new();
        let (mut send, recv) = connection.open_bi().await.unwrap();
        write_message(
            &mut send,
            &ClientMessage::Login {
                version: PROTOCOL_VERSION,
                player_name: "Bob".into(),
                player_uuid: fixture.bob,
            },
        )
        .await
        .unwrap();
        let mut p = Self {
            alice,
            bob: Client3d::default(),
            source,
            seq: 0,
            send,
            recv,
            connection,
            client,
            world,
            stop,
            server,
        };
        p.until("login and subscriptions", Self::ready).await;
        assert_ne!(p.alice.model.player_id, p.bob.player_id);
        assert!(p.alice.utility_result().is_none() && p.reply().is_none());
        println!(
            "D2 {:?} {address} Alice={} Bob={}",
            fixture.root, p.alice.model.player_id, p.bob.player_id
        );
        p
    }

    fn ready(&self) -> bool {
        let a = &self.alice.model;
        let b = &self.bob;
        a.ready
            && b.ready
            && a.body.grounded
            && b.body.grounded
            && a.actors.iter().any(|v| v.id == b.player_id)
            && b.actors.iter().any(|v| v.id == a.player_id)
            && a.terrain.equipment.len() == 4
            && self.synced()
    }

    pub fn synced(&self) -> bool {
        *self.alice.model.terrain.equipment == *self.bob.terrain.equipment
    }

    pub fn device(&self, id: u64) -> &Equipment {
        &self.alice.model.terrain.equipment[&id]
    }

    pub fn bags(&self) -> [PlayerInventory; 2] {
        [
            self.alice.model.inventory.clone(),
            self.bob.inventory.clone(),
        ]
    }

    pub fn reply(&self) -> Option<&UtilityResult> {
        self.bob.survival.as_ref()?.utility.as_ref()
    }

    // Always finish a frame. A timeout aborts the test, never resumes a partial read.
    async fn next(&mut self) {
        loop {
            let message = read_message(&mut self.recv).await.unwrap();
            let snapshot = if let ServerMessage::World3d(frame) = &message {
                self.seq = frame.snapshot.seq;
                true
            } else {
                false
            };
            crate::online::receive(&mut self.bob, self.source, message);
            self.alice.tick();
            if snapshot {
                return;
            }
        }
    }

    pub async fn until(&mut self, phase: &str, done: impl Fn(&Self) -> bool) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        while !done(self) {
            if tokio::time::timeout_at(deadline, self.next())
                .await
                .is_err()
            {
                panic!(
                    "{phase}: Alice connected={} receipt={:?}, Bob seq={} receipt={:?}, device counts {} / {}",
                    self.alice.connected(),
                    self.alice.utility_result().map(|r| (r.request_id, r.id, r.success)),
                    self.seq,
                    self.reply().map(|r| (r.request_id, r.id, r.success)),
                    self.alice.model.terrain.equipment.len(),
                    self.bob.terrain.equipment.len()
                );
            }
        }
    }

    // The only live world queries are the server clock and online count.
    pub async fn cooldown(&mut self) {
        let until = self.world.lock().await.clock().elapsed_ticks() + 6;
        while self.world.lock().await.clock().elapsed_ticks() < until {
            self.next().await;
        }
    }

    async fn write(&mut self, message: ClientMessage) {
        write_message(&mut self.send, &message).await.unwrap();
    }

    pub async fn barrier(&mut self) {
        let seq = self.seq + 1;
        self.write(ClientMessage::Input3d {
            generation: 1,
            seq,
            input: Default::default(),
        })
        .await;
        self.until("subsequent input acknowledged", |p| p.seq >= seq)
            .await;
        assert_eq!(self.seq, seq);
    }

    pub fn request(&self, request_id: u64, id: u64, action: UtilityAction) -> UtilityRequest {
        let (yaw, pitch) = aim(&self.bob, id);
        UtilityRequest {
            player_id: self.bob.player_id,
            generation: 1,
            request_id,
            id,
            revision: self.bob.terrain.equipment[&id].revision,
            yaw,
            pitch,
            action,
        }
    }

    pub async fn raw(&mut self, generation: u32, r: UtilityRequest) {
        self.write(ClientMessage::Equipment(
            generation,
            EquipmentCommand::Utility(r),
        ))
        .await;
    }

    pub async fn reject(&mut self, r: UtilityRequest, reason: &str) {
        let bags = self.bags();
        let previous = self.alice.utility_result().cloned();
        let facts = |d: &Equipment| Equipment {
            reading: None,
            ..d.clone()
        };
        let old = facts(self.device(r.id));
        self.raw(1, r).await;
        self.until("rejection", |p| {
            p.reply().is_some_and(|v| v.request_id == r.request_id)
        })
        .await;
        let result = self.reply().unwrap();
        println!("rejected {:?}: {result:?}", r.action);
        assert!(
            !result.success && result.id == r.id && result.message.contains(reason),
            "{result:?}"
        );
        assert_eq!(self.alice.utility_result(), previous.as_ref());
        assert_eq!(self.bags(), bags);
        assert_eq!(facts(self.device(r.id)), old);
        assert_eq!(facts(&self.bob.terrain.equipment[&r.id]), old);
    }

    pub fn queue(&mut self, id: u64, action: UtilityAction) -> u64 {
        let (yaw, pitch) = aim(&self.alice.model, id);
        let target = self.alice.utility_target(yaw, pitch).unwrap();
        assert_eq!(
            (target.id(), target.revision()),
            (id, self.device(id).revision)
        );
        self.alice
            .send_utility(&target, action, yaw, pitch)
            .unwrap()
    }

    pub async fn perform(&mut self, id: u64, action: UtilityAction) -> u64 {
        let old = self.device(id).revision;
        let previous = self.reply().cloned();
        let bags = self.bags();
        let number = self.queue(id, action);
        self.until("Session result and shared device", |p| {
            p.alice.utility_result().is_some_and(|v| {
                v.request_id == number
                    && (!v.success || (p.device(id).revision > old && p.synced()))
            })
        })
        .await;
        let reply = self.alice.utility_result().unwrap();
        assert!(reply.success && reply.id == id, "{reply:?}");
        assert_eq!(self.reply(), previous.as_ref());
        assert_eq!(self.bob.inventory, bags[1]);
        if !matches!(action, LoadFuel { .. } | CollectWater { .. }) {
            assert_eq!(self.alice.model.inventory, bags[0]);
        }
        self.cooldown().await;
        number
    }

    pub async fn reconnect(&mut self) {
        let id = self.alice.model.player_id;
        self.alice.disconnect();
        assert!(self.alice.utility_result().is_none());
        self.until("logout", |p| {
            !p.alice.shutdown_pending() && !p.bob.actors.iter().any(|a| a.id == id)
        })
        .await;
        assert_eq!(self.world.lock().await.player_count(), 1);
        self.alice.connect();
        self.until("same UUID rejoined", Self::ready).await;
        assert_ne!(id, self.alice.model.player_id);
        println!("Alice rejoined: {id} -> {}", self.alice.model.player_id);
        assert!(self.alice.utility_result().is_none());
    }

    pub async fn shutdown(mut self) {
        self.alice.disconnect();
        self.write(ClientMessage::Logout).await;
        let mut poll = tokio::time::interval(Duration::from_millis(5));
        while self.world.lock().await.player_count() != 0 || self.alice.shutdown_pending() {
            poll.tick().await;
            self.alice.tick();
        }
        self.connection.closed().await;
        self.client.wait_idle().await;
        self.stop.send(()).unwrap();
        self.server.await.unwrap().unwrap();
    }
}
