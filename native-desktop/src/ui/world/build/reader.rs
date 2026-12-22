//! Only poll results on the event loop. Slow design storage must not block page close or exit.
use super::{Controller, Scope, Specs};
use exa_native_client::settings::Paths;
use exa_native_ui::build::{Import, ImportError, Reply};
use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError, TrySendError},
    thread,
};

#[derive(Default)]
pub(super) struct Reader {
    running: Option<Receiver<Reply>>,
    owner: Option<Scope>,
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
        self.owner = None;
    }

    pub fn start(
        &mut self,
        scope: Scope,
        import: Import,
        paths: &Paths,
        page: &mut Specs,
        game: &mut Controller,
    ) {
        if self.running.is_some() {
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
            Ok(result) => {
                self.running = Some(result);
                self.owner = Some(scope);
            }
            Err((import, error)) => dispatch(import.failed(error), page, game),
        }
    }

    pub fn poll(
        &mut self,
        current: bool,
        page: &mut Specs,
        game: &mut Controller,
    ) -> Result<(), String> {
        let Some(rx) = &self.running else {
            return Ok(());
        };
        let result = rx.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return Ok(());
        }
        self.running = None;
        if self.owner.take() == Some(game.frame().scope) && current {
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
        page.reader.running = Some(rx);
        page.reader.owner = Some(scope);
        page.reset();
        let reader = &mut page.reader;
        reader.poll(true, &mut page.specs, &mut c.game).unwrap();
        assert!(reader.running.is_some() && reader.owner.is_none());
        drop(tx);
        reader.poll(true, &mut page.specs, &mut c.game).unwrap();
        assert!(reader.running.is_none());

        let (tx, rx) = mpsc::sync_channel(1);
        reader.running = Some(rx);
        reader.owner = Some(scope);
        drop(tx);
        assert!(reader.poll(true, &mut page.specs, &mut c.game).is_err());
        assert!(reader.running.is_none());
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
