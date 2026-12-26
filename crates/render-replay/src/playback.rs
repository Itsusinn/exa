use crate::{Change, Checkpoint, Coverage, Event, Motion, Pose, Replay};

impl Replay {
    /// Random access to camera only. Repeated samples cannot consume or issue events.
    pub fn sample(&self, tick: u32) -> Option<Pose> {
        self.camera_at(tick).map(|(pose, _)| pose)
    }

    fn camera_at(&self, tick: u32) -> Option<(Pose, bool)> {
        let track = &self.recording().camera;
        match track.binary_search_by_key(&tick, |key| key.tick) {
            Ok(i) => Some((track[i].pose, track[i].motion == Motion::Cut)),
            Err(i) => {
                let next = track.get(i)?;
                let prev = track[i - 1]; // First key is at tick zero.
                if next.motion == Motion::Cut {
                    return Some((prev.pose, false));
                }
                let t = f64::from(tick - prev.tick) / f64::from(next.tick - prev.tick);
                let lerp =
                    |a: f32, b: f32| (f64::from(a) + (f64::from(b) - f64::from(a)) * t) as f32;
                let (a, b) = (prev.pose, next.pose);
                // Shortest arc. Resolve the half-turn tie toward negative yaw.
                use std::f32::consts::{PI, TAU};
                let delta = (b.yaw - a.yaw).rem_euclid(TAU);
                let delta = if delta >= PI { delta - TAU } else { delta };
                Some((
                    Pose {
                        eye: std::array::from_fn(|k| lerp(a.eye[k], b.eye[k])),
                        yaw: lerp(a.yaw, a.yaw + delta) % TAU,
                        pitch: lerp(a.pitch, b.pitch),
                        fov_y_deg: lerp(a.fov_y_deg, b.fov_y_deg),
                    },
                    false,
                ))
            }
        }
    }

    /// Create an independent, forward-only playback from the same initial snapshot.
    pub fn playback(&self) -> Playback<'_> {
        Playback {
            replay: self,
            next: Some(0),
            event: 0,
            checkpoint: 0,
            stream: Stream {
                session: 1,
                epoch: 1,
                center: self.recording().snapshot.center,
            },
            waiting: None,
        }
    }
}

/// Replay-local generations. Reconnect changes session even at an unchanged center.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    pub session: u64,
    pub epoch: u64,
    pub center: [i32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
    pub stream: Stream,
    pub checkpoint: Checkpoint,
}

#[derive(Debug, PartialEq)]
pub struct Frame<'a> {
    pub tick: u32,
    pub sim_tick: u64,
    pub clock_tick: u64,
    pub pose: Pose,
    pub cut: bool,
    /// State after applying this frame's events in file order.
    pub stream: Stream,
    pub events: &'a [Event],
    pub gate: Option<Gate>,
}

#[derive(Debug, PartialEq)]
#[must_use]
pub enum Step<'a> {
    Frame(Frame<'a>),
    Waiting(Gate),
    Done,
}

pub struct Playback<'a> {
    replay: &'a Replay,
    next: Option<u32>,
    event: usize,
    checkpoint: usize,
    stream: Stream,
    waiting: Option<Gate>,
}

impl<'a> Playback<'a> {
    /// Emit each tick exactly once, including zero and the final key.
    /// A waiting tick never re-emits its edits or advances simulation time.
    pub fn step(&mut self) -> Step<'a> {
        if let Some(gate) = self.waiting {
            return Step::Waiting(gate);
        }
        let Some(tick) = self.next else {
            return Step::Done;
        };
        let Some((pose, cut)) = self.replay.camera_at(tick) else {
            self.next = None;
            return Step::Done;
        };
        let data = self.replay.recording();
        let start = self.event;
        while let Some(event) = data.events.get(self.event).filter(|e| e.tick == tick) {
            match event.change {
                Change::Center(center) => {
                    self.stream.epoch += 1;
                    self.stream.center = center;
                }
                Change::Reconnect(center) => {
                    self.stream = Stream {
                        session: self.stream.session + 1,
                        epoch: 1,
                        center,
                    };
                }
                Change::Edit { .. } => {}
            }
            self.event += 1;
        }
        if let Some(&point) = data
            .checkpoints
            .get(self.checkpoint)
            .filter(|p| p.tick == tick)
        {
            self.waiting = Some(Gate {
                stream: self.stream,
                checkpoint: point,
            });
            self.checkpoint += 1;
        }
        self.next = tick.checked_add(1);
        Step::Frame(Frame {
            tick,
            sim_tick: data.snapshot.sim_tick + u64::from(tick),
            clock_tick: data.snapshot.clock_tick + u64::from(tick),
            pose,
            cut,
            stream: self.stream,
            events: &data.events[start..self.event],
            gate: self.waiting,
        })
    }

    /// Only the active, post-event gate may release this cursor.
    /// The driver supplies its own evidence of readiness; no GPU readback is needed.
    pub fn confirm(&mut self, gate: Gate, observed: Coverage) -> bool {
        if self.waiting != Some(gate) || observed < gate.checkpoint.require {
            return false;
        }
        self.waiting = None;
        true
    }
}
