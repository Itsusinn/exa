//! 文件任务跨页占用一个名额。离页不取消已经确认的原子保存，也不等待磁盘。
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
    // 无绘制时也回收任务。原页仍在处理输入时先保留回执，不抢先应用导入。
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
        // 退出前也要消费一次错误诊断，不能在拿到后台结果后直接绕过回交。
        matches!(
            self,
            Self::Running { saving: true, .. } | Self::Ready(true, _)
        )
    }

    pub fn shutdown(&self, world: Shutdown) -> Option<Shutdown> {
        // 世界保存失败必须照常回到菜单。只有原本要退出的 tick 才能因设计写盘而推迟。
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
        let reply = files.launch(true, || Ok(()), Err, |_| Err(io::Error::other("未启动")));
        assert_eq!(reply.unwrap().unwrap_err().to_string(), "未启动");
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
            || panic!("任务应保持阻塞"),
            |_| panic!("不应提前回交"),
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
        // 离线没有真实设计票据。直接控制生产任务槽的执行时机和返回值。
        for outcome in ["已保存", "写入失败", "通道中断"] {
            let mut files = Files::default();
            let mut held = None;
            let result = files.launch(
                true,
                move || match outcome {
                    "已保存" => Ok(()),
                    "写入失败" => Err(io::Error::other("写入失败")),
                    _ => panic!("中断时不运行任务"),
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
            if outcome == "通道中断" {
                drop(held);
            } else {
                held.unwrap()();
            }
            // 从通道收取后，还要等交给前台记录诊断，不能因为此刻尚无呈现就丢弃。
            assert!(files.poll(false).is_none());
            assert_eq!(files.shutdown(Shutdown::Exit), None);
            let (save, result) = files.poll(true).unwrap();
            assert!(save);
            match outcome {
                "已保存" => result.unwrap(),
                "写入失败" => assert_eq!(result.unwrap_err().to_string(), outcome),
                _ => assert!(result.unwrap_err().to_string().contains("意外中断")),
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
            let busy = files.launch(false, || unreachable!(), Err, |_| panic!("另起了文件线程"));
            assert!(busy.unwrap().is_err());
        }
        held.unwrap()();
        assert!(files.saving());
        assert!(files.poll(false).is_none());
        assert!(files.saving());
        let (save, value) = files.poll(true).unwrap();
        assert!(save && !files.saving());
        assert_eq!(value.unwrap(), "点击时");
        assert!(files.poll(true).is_none());
    }
}
