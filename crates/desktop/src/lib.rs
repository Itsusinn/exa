//! Window scheduling and cursor ownership. Default builds link neither window nor GPU support.
use exa_client_runtime::{
    input::{Cursor, Mode},
    Flow,
};
use std::time::{Duration, Instant};

pub struct Clock {
    last: Instant,
    pub next: Instant,
}

impl Clock {
    pub fn new(now: Instant) -> Self {
        Self {
            last: now,
            next: now,
        }
    }

    /// Redraw and timer wakeups can coincide. Consume elapsed time once and leave catch-up to the controller.
    pub fn advance(&mut self, now: Instant, drawable: bool) -> Option<f32> {
        if now < self.next {
            return None;
        }
        let elapsed = now.duration_since(self.last);
        self.last = now;
        self.next = now
            + if drawable {
                Duration::from_nanos(1_000_000_000 / 120)
            } else {
                Duration::from_millis(33)
            };
        Some(elapsed.as_secs_f32())
    }
}

pub trait Pointer {
    fn grab(&self) -> Result<(), String>;
    fn restore(&self) -> Result<(), String>;
}

/// Block virtual requests and releases before calling the backend. Ignore releases from previous captures.
pub struct Owner {
    mode: Mode,
    held: Option<u64>,
}

impl Owner {
    pub fn new(mode: Mode) -> Self {
        Self { mode, held: None }
    }

    pub fn apply(&mut self, cursor: Cursor, pointer: &impl Pointer) -> Result<(), String> {
        if self.mode == Mode::Virtual {
            return Err("Virtual input rejected system cursor request".into());
        }
        match cursor {
            Cursor::Request(id) => {
                if self.held.is_some() {
                    return Err("Previous cursor capture has not been released".into());
                }
                self.held = Some(id);
                if let Err(error) = pointer.grab() {
                    self.release(pointer)
                        .map_err(|e| format!("{error}, restoration failed: {e}"))?;
                    return Err(error);
                }
            }
            Cursor::Release(id) if self.held == Some(id) => self.release(pointer)?,
            Cursor::Release(_) => {}
        }
        Ok(())
    }

    pub fn release(&mut self, pointer: &impl Pointer) -> Result<(), String> {
        if self.mode == Mode::Native && self.held.is_some() {
            pointer.restore()?;
            self.held = None;
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Shutdown {
    Continue,
    Exit,
    SaveFailed,
}

pub fn shutdown(flow: Flow, requested: bool, local_error: bool) -> Shutdown {
    match flow {
        Flow::Exited => Shutdown::Exit,
        Flow::Home if requested && local_error => Shutdown::SaveFailed,
        _ => Shutdown::Continue,
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Scene {
    pub columns: usize,
    pub current: usize,
    pub pending: usize,
}

impl Scene {
    /// Fixed-size survey fixtures stay away from the world boundary.
    /// Live captures use the terrain frame's position and current tickets.
    pub fn ready(self, demo: bool) -> bool {
        let expected = if demo { 16 } else { 49 };
        self.pending == 0 && self.columns == expected && self.current == 8 * expected
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "offscreen"))]
mod offscreen;
