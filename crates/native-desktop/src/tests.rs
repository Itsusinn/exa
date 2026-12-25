use super::*;
use std::cell::Cell;

#[test]
fn redraw_and_wake_share_a_real_clock() {
    let t = Instant::now();
    let mut clock = Clock::new(t);
    assert_eq!(clock.advance(t, true), Some(0.));
    assert_eq!(clock.advance(t, true), None);
    let later = t + Duration::from_millis(87);
    assert_eq!(clock.advance(later, false), Some(0.087));
    assert_eq!(
        clock.advance(later + Duration::from_millis(16), false),
        None
    );
    assert_eq!(
        clock.advance(later + Duration::from_millis(33), false),
        Some(0.033)
    );
}

#[test]
fn stopping_is_not_exit_and_failed_save_needs_a_new_decision() {
    assert_eq!(shutdown(Flow::Stopping, true, false), Shutdown::Continue);
    assert_eq!(shutdown(Flow::Home, true, true), Shutdown::SaveFailed);
    assert_eq!(shutdown(Flow::Home, false, true), Shutdown::Continue);
    assert_eq!(shutdown(Flow::Exited, true, false), Shutdown::Exit);
}

#[test]
fn near_must_be_current_and_drained() {
    let mut scene = Scene {
        columns: 16,
        current: 128,
        pending: 0,
    };
    assert!(scene.ready(true));
    assert!(!scene.ready(false));
    scene.pending = 1;
    assert!(!scene.ready(true));
    scene = Scene {
        columns: 49,
        current: 391,
        pending: 0,
    };
    assert!(!scene.ready(false));
    scene.current += 1;
    assert!(scene.ready(false));
}

#[derive(Default)]
struct Fake {
    calls: Cell<u32>,
    fail: bool,
}

impl Pointer for Fake {
    fn grab(&self) -> Result<(), String> {
        self.calls.set(self.calls.get() + 1);
        if self.fail {
            Err("Rejected".into())
        } else {
            Ok(())
        }
    }

    fn restore(&self) -> Result<(), String> {
        self.calls.set(self.calls.get() + 1);
        Ok(())
    }
}

#[test]
fn virtual_blocks_even_unexpected_backend_actions() {
    let mut owner = Owner::new(Mode::Virtual);
    let fake = Fake::default();
    assert!(owner.apply(Cursor::Request(1), &fake).is_err());
    assert!(owner.apply(Cursor::Release(1), &fake).is_err());
    owner.release(&fake).unwrap();
    assert_eq!(fake.calls.get(), 0);
}

#[test]
fn failure_restores_and_old_release_does_not_steal_the_next_grab() {
    let mut owner = Owner::new(Mode::Native);
    let mut fake = Fake {
        fail: true,
        ..Default::default()
    };
    assert!(owner.apply(Cursor::Request(1), &fake).is_err());
    assert_eq!(fake.calls.get(), 2);
    fake.fail = false;
    owner.apply(Cursor::Request(2), &fake).unwrap();
    owner.apply(Cursor::Release(1), &fake).unwrap();
    assert_eq!(fake.calls.get(), 3);
    owner.release(&fake).unwrap();
    owner.release(&fake).unwrap();
    assert_eq!(fake.calls.get(), 4);
}
