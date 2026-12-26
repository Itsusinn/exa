//! Decode industrial parts once per application. The renderer owns instance versions and receives updates after texture acquisition.
use anyhow::{ensure, Context, Result};
use exa_client_runtime::Controller;
use exa_renderer::{components::Library, facility::Facility, gpu::EquipmentUploads};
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
    parts: Parts,
}

// Decoding is per application. Installation is per device.
enum Parts {
    Decoding(Receiver<Result<Library>>),
    Ready(Arc<Library>),
    Installed(Arc<Library>),
    Failed,
}

impl Equipment {
    pub fn new() -> Result<Self> {
        Self::start(Library::load)
    }

    fn start(load: impl FnOnce() -> Result<Library> + Send + 'static) -> Result<Self> {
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
            parts: Parts::Decoding(receive),
        })
    }

    pub fn new_device(&mut self) {
        if let Parts::Installed(library) = &self.parts {
            self.parts = Parts::Ready(Arc::clone(library));
        }
    }

    pub fn tick(&mut self, game: &Controller) -> Result<()> {
        self.facility
            .update(game)
            .context("Industrial scene synchronization failed")?;
        if let Parts::Decoding(job) = &self.parts {
            let result = match job.try_recv() {
                Err(TryRecvError::Empty) => return Ok(()),
                result => result,
            };
            self.parts = Parts::Failed;
            let library = result
                .context("Industrial component decoder thread exited early")?
                .context("Failed to decode embedded industrial components")?;
            self.parts = Parts::Ready(Arc::new(library));
        }
        Ok(())
    }

    /// Call after surface acquisition. Draw other layers while loading and propagate failures to window shutdown.
    pub fn upload(
        &mut self,
        update: impl FnOnce(Option<Arc<Library>>, &Facility) -> Result<EquipmentUploads>,
    ) -> Result<Option<EquipmentUploads>> {
        let install = match &self.parts {
            Parts::Decoding(_) | Parts::Failed => return Ok(None),
            Parts::Ready(library) => Some(Arc::clone(library)),
            Parts::Installed(_) => None,
        };
        let work = update(install, &self.facility).context("Industrial scene handoff failed")?;
        ensure!(
            work.devices == self.facility.devices().len(),
            "Industrial device count differs from current publication"
        );
        if let Parts::Ready(library) = &self.parts {
            eprintln!(
                "Installed {} industrial components",
                library.components.len()
            );
            self.parts = Parts::Installed(Arc::clone(library));
        }
        Ok(Some(work))
    }
}
