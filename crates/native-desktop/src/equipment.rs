//! Decode industrial parts once per application. The renderer owns instance versions and receives updates after texture acquisition.
use anyhow::{ensure, Context, Result};
use exa_native_client::Controller;
use exa_native_renderer::{components::Library, facility::Facility, gpu::EquipmentUploads};
use std::{
    sync::{
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
    thread,
};

#[cfg(test)]
mod tests;

pub struct Equipment {
    facility: Facility,
    pending: Option<Receiver<Result<Library>>>,
    library: Option<Arc<Library>>,
    installed: bool,
    v5: bool,
}

impl Equipment {
    pub fn new(v5: bool) -> Result<Self> {
        Self::start(v5, Library::load)
    }

    fn start(v5: bool, load: impl FnOnce() -> Result<Library> + Send + 'static) -> Result<Self> {
        let (send, receive) = mpsc::sync_channel(1);
        // Workers read embedded data without holding windows, devices or sessions. Drop the receiver on exit.
        thread::Builder::new()
            .name("exa-equipment".into())
            .spawn(move || {
                let _ = send.send(load());
            })
            .context("Could not start industrial component decoder thread")?;
        Ok(Self {
            facility: Facility::default(),
            pending: Some(receive),
            library: None,
            installed: false,
            v5,
        })
    }

    pub fn new_device(&mut self) {
        self.installed = false;
    }

    pub fn tick(&mut self, game: &Controller) -> Result<()> {
        self.facility
            .update(game)
            .context("Industrial scene synchronization failed")?;
        if let Some(job) = &self.pending {
            let result = match job.try_recv() {
                Err(TryRecvError::Empty) => return Ok(()),
                result => result,
            };
            self.pending = None;
            let library = result
                .context("Industrial component decoder thread exited early")?
                .context("Failed to decode embedded industrial components")?;
            self.library = Some(Arc::new(library));
        }
        Ok(())
    }

    /// Call after surface acquisition. Draw other layers while loading and propagate failures to window shutdown.
    pub fn upload(
        &mut self,
        update: impl FnOnce(Option<Arc<Library>>, &Facility, bool) -> Result<EquipmentUploads>,
    ) -> Result<Option<EquipmentUploads>> {
        let Some(library) = &self.library else {
            return Ok(None);
        };
        let install = !self.installed;
        let work = update(install.then(|| library.clone()), &self.facility, self.v5)
            .context("Industrial scene handoff failed")?;
        ensure!(
            work.devices == self.facility.devices().len(),
            "Industrial device count differs from current publication"
        );
        if install {
            eprintln!(
                "Installed {} industrial components, V5 {}",
                library.components.len(),
                self.v5
            );
            self.installed = true;
        }
        Ok(Some(work))
    }
}
