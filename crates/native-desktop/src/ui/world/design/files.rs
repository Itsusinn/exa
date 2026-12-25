//! One file task spans pages. Navigation neither cancels a confirmed atomic save nor waits for disk.
use exa_desktop::Shutdown;
use exa_native_ui::design::{FileReply, FileTask};
use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

type Work = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(super) enum Files<T = FileReply> {
    #[default]
    Idle,
    Running {
        saving: bool,
        result: Receiver<T>,
        failed: Box<dyn Fn(io::Error) -> T>,
    },
    // Collect tasks even without drawing. Hold receipts during input so imports cannot preempt edits.
    Ready(bool, T),
}

impl Files {
    pub fn start(&mut self, task: FileTask, saving: bool) -> Option<FileReply> {
        let ticket = task.ticket();
        self.launch(
            saving,
            move || task.run(),
            move |e| ticket.failed(e),
            |work| {
                thread::Builder::new()
                    .name("exa-design-file".into())
                    .spawn(work)
                    .map(drop)
            },
        )
    }
}

impl<T: Send + 'static> Files<T> {
    fn launch(
        &mut self,
        saving: bool,
        run: impl FnOnce() -> T + Send + 'static,
        failed: impl Fn(io::Error) -> T + 'static,
        spawn: impl FnOnce(Work) -> io::Result<()>,
    ) -> Option<T> {
        if !matches!(self, Self::Idle) {
            return Some(failed(io::Error::other(
                "上一次设计文件操作尚未结束，请稍后重试。",
            )));
        }
        let (tx, result) = mpsc::sync_channel(1);
        if let Err(error) = spawn(Box::new(move || {
            let _ = tx.try_send(run());
        })) {
            return Some(failed(error));
        }
        *self = Self::Running {
            saving,
            result,
            failed: Box::new(failed),
        };
        None
    }

    fn saving(&self) -> bool {
        // Deliver diagnostics before exit even when background results have arrived.
        matches!(
            self,
            Self::Running { saving: true, .. } | Self::Ready(true, _)
        )
    }

    pub fn shutdown(&self, world: Shutdown) -> Option<Shutdown> {
        // Return to the menu on world save failure. Design writes can delay only a tick already exiting.
        match world {
            Shutdown::Exit if self.saving() => None,
            other => Some(other),
        }
    }

    pub fn poll(&mut self, deliver: bool) -> Option<(bool, T)> {
        if let Self::Running {
            saving,
            result,
            failed,
        } = self
        {
            let reply = match result.try_recv() {
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    failed(io::Error::other("设计文件任务意外中断，请重试。"))
                }
                Ok(reply) => reply,
            };
            *self = Self::Ready(*saving, reply);
        }
        if !deliver || matches!(self, Self::Idle) {
            return None;
        }
        match std::mem::take(self) {
            Self::Ready(saving, reply) => Some((saving, reply)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_failure_frees_the_slot_and_import_does_not_delay_exit() {
        let mut files = Files::default();
        let reply = files.launch(
            true,
            || Ok(()),
            Err,
            |_| Err(io::Error::other("Not started")),
        );
        assert_eq!(reply.unwrap().unwrap_err().to_string(), "Not started");
        assert_eq!(files.shutdown(Shutdown::Exit), Some(Shutdown::Exit));
        let mut held = None;
        let immediate = files.launch(
            false,
            || Ok(()),
            Err,
            |work| {
                held = Some(work);
                Ok(())
            },
        );
        assert!(immediate.is_none());
        assert_eq!(files.shutdown(Shutdown::Exit), Some(Shutdown::Exit));
        held.unwrap()();
        assert!(files.poll(false).is_none());
        assert_eq!(files.shutdown(Shutdown::Exit), Some(Shutdown::Exit));
        assert!(matches!(files.poll(true), Some((false, Ok(())))));
        assert_eq!(files.shutdown(Shutdown::Exit), Some(Shutdown::Exit));
        assert!(files.poll(true).is_none());
    }

    #[test]
    fn exit_without_redraw_keeps_the_blocked_write_across_blur_and_close() {
        use crate::ui::tests::{Driver, Forbidden};
        use exa_desktop::shutdown;

        let mut d = Driver::new(&["--demo"]);
        let c = &mut d.controls;
        let mut held = None;
        let result = c.ui.world.design.files.launch(
            true,
            || panic!("Task should remain blocked"),
            |_| panic!("Premature delivery"),
            |work| {
                held = Some(work);
                Ok(())
            },
        );
        assert!(result.is_none());
        c.ui.world.design.reset();
        c.focus(false, &Forbidden);
        let effects = c.game.request_exit();
        c.apply(effects, &Forbidden);
        for _ in 0..3 {
            c.tick_world(0.02, &Forbidden);
            let frame = c.game.frame();
            let world = shutdown(frame.flow, true, frame.local_error);
            assert_eq!(c.ui.design_shutdown(world), None);
        }
        drop(held);
    }

    #[test]
    fn exit_drains_success_failure_and_channel_loss_once_without_a_frame() {
        // Offline mode lacks real design tickets. Control the production task slot's timing and result directly.
        for outcome in ["Saved", "Write failed", "Channel disconnected"] {
            let mut files = Files::default();
            let mut held = None;
            let result = files.launch(
                true,
                move || match outcome {
                    "Saved" => Ok(()),
                    "Write failed" => Err(io::Error::other("Write failed")),
                    _ => panic!("Do not run task after disconnect"),
                },
                Err,
                |work| {
                    held = Some(work);
                    Ok(())
                },
            );
            assert!(result.is_none() && files.poll(true).is_none());
            assert_eq!(files.shutdown(Shutdown::Exit), None);
            assert_eq!(files.shutdown(Shutdown::Continue), Some(Shutdown::Continue));
            assert_eq!(
                files.shutdown(Shutdown::SaveFailed),
                Some(Shutdown::SaveFailed)
            );
            if outcome == "Channel disconnected" {
                drop(held);
            } else {
                held.unwrap()();
            }
            // After receiving the result, retain it until the foreground records diagnostics even without presentation.
            assert!(files.poll(false).is_none());
            assert_eq!(files.shutdown(Shutdown::Exit), None);
            let (save, result) = files.poll(true).unwrap();
            assert!(save);
            match outcome {
                "Saved" => result.unwrap(),
                "Write failed" => assert_eq!(result.unwrap_err().to_string(), outcome),
                _ => assert!(
                    result.unwrap_err().to_string().contains("意外中断"),
                    "Missing interruption message"
                ),
            }
            assert!(files.poll(true).is_none());
            assert_eq!(files.shutdown(Shutdown::Exit), Some(Shutdown::Exit));
            assert_eq!(
                files.shutdown(Shutdown::SaveFailed),
                Some(Shutdown::SaveFailed)
            );
        }
    }

    #[test]
    fn blocked_write_refuses_more_work_and_delivers_only_its_input() {
        let mut files = Files::default();
        let mut held = None;
        let mut draft = String::from("点击时");
        let frozen = draft.clone();
        let result = files.launch(
            true,
            move || Ok(frozen),
            Err,
            |work| {
                held = Some(work);
                Ok(())
            },
        );
        assert!(result.is_none());
        draft.push_str("已修改");
        for _ in 0..32 {
            assert!(files.saving() && files.poll(true).is_none());
            let busy = files.launch(
                false,
                || unreachable!(),
                Err,
                |_| panic!("Started another file thread"),
            );
            assert!(busy.unwrap().is_err());
        }
        held.unwrap()();
        assert!(files.saving());
        assert!(files.poll(false).is_none());
        assert!(files.saving());
        let (save, value) = files.poll(true).unwrap();
        assert!(save && !files.saving());
        assert!(
            value.unwrap() == "点击时",
            "Request lost the value at click time"
        );
        assert!(files.poll(true).is_none());
    }
}
