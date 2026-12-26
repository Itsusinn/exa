//! Use the real menu, virtual input and V controls in isolated survival. Only the host starts the local server.
use super::*;
use exa_client_runtime::{input::Capture, Flow};
use std::{
    thread,
    time::{Duration, Instant},
};

mod expiry;

impl Driver {
    fn wait(&mut self, done: impl Fn(&Frame<'_>) -> bool) {
        let until = Instant::now() + Duration::from_secs(45);
        loop {
            let _ = self.game.tick(0.);
            self.state.observe(&mut self.game);
            let frame = self.game.frame();
            assert!(!frame.local_error, "Session check failed: {:?}", frame);
            if done(&frame) {
                return;
            }
            assert!(
                Instant::now() < until,
                "{:?} {} {:?}",
                frame.flow,
                frame.status,
                self.state.feedback()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn open_v(&mut self) {
        for edge in [Edge::Press, Edge::Release] {
            let event = input::Event::Button(input::Button::Left, edge);
            let result = self.game.event(event, false);
            assert!(result.cursor.is_none() && result.dispatch.is_none());
        }
        assert_eq!(self.game.capture(), Capture::Captured);
        let open = tap(&mut self.game, Key::V, false);
        assert_eq!(open.command, input::Command::Open(Screen::Frontier));
        assert!(open.inventory.is_none());
        assert_eq!(self.game.capture(), Capture::Free);
        let _ = self.game.set_ui(Frontier::ui());
        self.idle();
    }

    fn close_v(&mut self, key: Key, raw: egui::Key) {
        let out = self.key(key, false, raw);
        assert_eq!(out.ui, Some(controller::Ui::default()));
        assert!(out.request.is_none());
        let _ = self.game.set_ui(out.ui.unwrap());
        assert_eq!(self.game.capture(), Capture::Free);
    }

    fn refresh(&mut self, id: u64) {
        let first = self.find(|a| matches!(a, Action::First(_)));
        let request = self.click(first).request.unwrap();
        assert_eq!(first, Control::Press(request.ticket, request.action()));
        let effects = request.dispatch(&mut self.state, &mut self.game);
        assert_eq!(effects.dispatch, Some(Ok(())));
        assert_eq!(self.state.feedback().page, Status::Waiting(id));
        self.idle();
        assert!(!self
            .state
            .controls
            .hits
            .iter()
            .any(|h| { matches!(h.0, Control::Press(_, Action::First(_) | Action::Next(_))) }));
    }

    fn receipt(&mut self, id: u64) {
        self.wait(|frame| {
            frame
                .world
                .online()
                .unwrap()
                .private()
                .unwrap()
                .tracking
                .request_id
                == id
        });
        let frame = self.game.frame();
        let online = frame.world.online().unwrap();
        let view = online.private().unwrap();
        assert_eq!(view.tracking.after, None);
        assert_eq!(view.player_id, frame.world.player_id);
        assert!(online.dialogue().unwrap().pending_page().is_none());
        assert!(matches!(self.state.feedback().page, Status::Completed(n, _) if n == id));
        assert_eq!(self.state.feedback().vehicle, Status::Idle);
        assert_eq!(self.state.feedback().resident, Status::Idle);
        eprintln!(
            "tracking receipt #{id} tick={:?} player={} generation={} total={}",
            online.tick(),
            view.player_id,
            view.generation,
            view.tracking.total
        );
    }
}
