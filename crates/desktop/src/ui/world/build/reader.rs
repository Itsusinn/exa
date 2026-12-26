//! Only poll results on the event loop. Slow design storage must not block page close or exit.
use super::{Controller, Scope, Specs};
use exa_client_runtime::settings::Paths;
use exa_ui::build::{Import, ImportError, Reply};
use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError, TrySendError},
    thread,
};

#[derive(Default)]
pub(super) enum Reader {
    #[default]
    Idle,
    Reading(Scope, Receiver<Reply>),
    Draining(Receiver<Reply>),
}

type Task = Box<dyn FnOnce() + Send>;

// Transfer the request after thread creation succeeds. On failure return the error on the same ticket to unblock the button.
fn launch<T: Send + 'static, R: Send + 'static>(
    input: T,
    run: impl FnOnce(T) -> R + Send + 'static,
    spawn: impl FnOnce(Task) -> io::Result<()>,
) -> Result<Receiver<R>, (T, io::Error)> {
    let (send, job) = mpsc::sync_channel(1);
    let (done, output) = mpsc::sync_channel(1);
    if let Err(error) = spawn(Box::new(move || {
        if let Ok(request) = job.recv() {
            let _ = done.try_send(run(request));
        }
    })) {
        return Err((input, error));
    }
    if let Err(TrySendError::Full(input) | TrySendError::Disconnected(input)) = send.try_send(input)
    {
        return Err((input, io::Error::other("读取线程已退出。")));
    }
    Ok(output)
}

impl Reader {
    pub fn invalidate(&mut self) {
        *self = match std::mem::take(self) {
            Self::Reading(_, rx) => Self::Draining(rx),
            other => other,
        };
    }

    pub fn start(
        &mut self,
        scope: Scope,
        import: Import,
        paths: &Paths,
        page: &mut Specs,
        game: &mut Controller,
    ) {
        if !matches!(self, Self::Idle) {
            dispatch(
                import.failed(io::Error::other("上一次读取尚未结束，请稍后重试。")),
                page,
                game,
            );
            return;
        }
        let paths = paths.clone();
        match launch(
            Box::new(import),
            move |request| request.read(&paths),
            |task| {
                thread::Builder::new()
                    .name("exa-build-import".into())
                    .spawn(task)
                    .map(drop)
            },
        ) {
            Ok(result) => *self = Self::Reading(scope, result),
            Err((import, error)) => dispatch(import.failed(error), page, game),
        }
    }

    pub fn poll(
        &mut self,
        current: bool,
        page: &mut Specs,
        game: &mut Controller,
    ) -> Result<(), String> {
        let (rx, deliver) = match self {
            Self::Idle => return Ok(()),
            Self::Reading(owner, rx) => (rx, current && *owner == game.frame().scope),
            Self::Draining(rx) => (rx, false),
        };
        let result = rx.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return Ok(());
        }
        *self = Self::Idle;
        if deliver {
            match result {
                Ok(reply) => dispatch(reply, page, game),
                Err(_) => {
                    page.reset();
                    return Err("读取设计的任务已中断，请重试。".into());
                }
            }
        }
        Ok(())
    }
}

fn dispatch(reply: Reply, page: &mut Specs, game: &mut Controller) {
    if let Err(error) = reply.dispatch(page, game) {
        // Show file errors on the originating page. Stale tickets never modify a new page.
        match error {
            ImportError::File(file) => eprintln!("Column design read failed: {:?}", file.kind()),
            ImportError::Build(command) => eprintln!("Column design import failed: {command:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::Driver;

    #[test]
    fn closing_keeps_the_read_slot_and_ignores_late_disconnect() {
        let mut d = Driver::new(&["--demo"]);
        let c = &mut d.controls;
        let scope = c.game.frame().scope;
        let (tx, rx) = mpsc::sync_channel(1);
        let page = &mut c.ui.world.build;
        page.reader = Reader::Reading(scope, rx);
        page.reset();
        page.reset();
        let reader = &mut page.reader;
        reader.poll(true, &mut page.specs, &mut c.game).unwrap();
        assert!(matches!(reader, Reader::Draining(_)));
        drop(tx);
        reader.poll(true, &mut page.specs, &mut c.game).unwrap();
        assert!(matches!(reader, Reader::Idle));

        let (tx, rx) = mpsc::sync_channel(1);
        *reader = Reader::Reading(scope, rx);
        drop(tx);
        assert!(reader.poll(true, &mut page.specs, &mut c.game).is_err());
        assert!(matches!(reader, Reader::Idle));
    }

    #[test]
    fn startup_failure_preserves_the_request_and_retry_can_complete() {
        let ticket = Scope::default();
        let (original, _) =
            launch(ticket, |s| s, |_| Err(io::Error::other("Not started"))).unwrap_err();
        assert_eq!(original, ticket);
        let mut task = None;
        let result = launch(
            original,
            |s| s,
            |job| {
                task = Some(job);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(result.try_recv(), Err(TryRecvError::Empty));
        task.unwrap()();
        assert_eq!(result.try_recv(), Ok(ticket));
        assert_eq!(result.try_recv(), Err(TryRecvError::Disconnected));
    }
}
