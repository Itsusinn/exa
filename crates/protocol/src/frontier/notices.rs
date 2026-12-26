//! Public relief notices for the residents in one frame. Neither an open
//! panel nor membership in the recipient's tracking page controls visibility.

use super::{
    private::{self, PrivateSnapshot, Selection},
    wire::Rows,
    PublicScene, MAX_RESIDENTS,
};
use crate::{
    column_at,
    community::{self, Notice, Tracking},
    NearColumns,
};
use serde::{de::Error as _, ser::Error as _, Deserialize, Deserializer, Serialize, Serializer};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    TooManyNotices,
    NoticeOrder,
    InvalidReceiver,
    Clock,
    ResidentMismatch,
    Private(private::Error),
    Notice(community::Error),
}

/// One compact array in strictly increasing resident ID order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notices {
    rows: Vec<Notice>,
}

impl Notices {
    pub fn new(rows: Vec<Notice>) -> Result<Self, Error> {
        let notices = Self { rows };
        notices.check_collection()?;
        for row in &notices.rows {
            row.validate().map_err(Error::Notice)?;
        }
        Ok(notices)
    }

    pub fn rows(&self) -> &[Notice] {
        &self.rows
    }

    pub fn get(&self, id: u32) -> Option<&Notice> {
        let index = self.rows.binary_search_by_key(&id, |row| row.id).ok()?;
        self.rows.get(index)
    }

    // Notice's own serde implementations check individual rows in both directions.
    fn check_collection(&self) -> Result<(), Error> {
        if self.rows.len() > MAX_RESIDENTS {
            return Err(Error::TooManyNotices);
        }
        for pair in self.rows.windows(2) {
            if pair[0].id >= pair[1].id {
                return Err(Error::NoticeOrder);
            }
            if pair[0].tick != pair[1].tick {
                return Err(Error::Clock);
            }
        }
        Ok(())
    }

    /// On both ends, first establish frame order, connection, mode, life and
    /// access. Validate the scene with the authoritative position and actors,
    /// then any private snapshot with the independent player ID, generation,
    /// calendar, scene and login item registry. Pass the same authoritative
    /// body position and WorldClock's elapsed_ticks() here, even without a
    /// private stream or visible residents. Every nearby claim on this page
    /// requires a resident and notice, including at the edges of the view.
    /// A claimed notice alone never establishes who owns the claim.
    pub fn validate_for(
        &self,
        scene: &PublicScene,
        position: [f32; 3],
        elapsed_ticks: u64,
        private: Option<&PrivateSnapshot>,
    ) -> Result<(), Error> {
        let view = NearColumns::at(position).ok_or(Error::InvalidReceiver)?;
        self.check_header(scene, elapsed_ticks, private)?;
        // Standalone callers can mutate private fields between checks.
        if let Some(snapshot) = private {
            snapshot.validate().map_err(Error::Private)?;
        }
        self.merge(scene, view, elapsed_ticks, private)
    }

    pub(super) fn check_header(
        &self,
        scene: &PublicScene,
        elapsed_ticks: u64,
        private: Option<&PrivateSnapshot>,
    ) -> Result<(), Error> {
        if elapsed_ticks > i64::MAX as u64
            || private.is_some_and(|p| p.elapsed_ticks != elapsed_ticks)
            || self
                .rows
                .first()
                .is_some_and(|row| row.tick != elapsed_ticks)
        {
            return Err(Error::Clock);
        }
        if self.rows.len() != scene.residents().len() {
            return Err(Error::ResidentMismatch);
        }
        Ok(())
    }

    /// Requires matching headers and a validated private page. Both entry
    /// points borrow the same immutable snapshot through the entire merge.
    pub(super) fn merge(
        &self,
        scene: &PublicScene,
        view: NearColumns,
        elapsed_ticks: u64,
        private: Option<&PrivateSnapshot>,
    ) -> Result<(), Error> {
        let (panel, tracking) = if let Some(snapshot) = private {
            let panel = match &snapshot.selection {
                Some(Selection::Resident(panel)) => {
                    if scene.resident(panel.key.id).is_none() {
                        return Err(Error::ResidentMismatch);
                    }
                    Some(panel)
                }
                _ => None,
            };
            (panel, snapshot.tracking.rows.as_slice())
        } else {
            (None, &[][..])
        };

        // Validated tracking feet belong to the resident's home column.
        // Only a distant claim may be absent from both public collections.
        let nearby = |hint: &Tracking| view.contains(column_at(hint.position));
        let mut page = tracking.iter().peekable();
        for (row, resident) in self.rows.iter().zip(scene.residents()) {
            if row.id != resident.id {
                return Err(Error::ResidentMismatch);
            }
            while let Some(skipped) = page.next_if(|hint| hint.id < row.id) {
                if nearby(skipped) {
                    return Err(Error::ResidentMismatch);
                }
            }
            let hint = page.next_if(|hint| hint.id == row.id);
            let selected = panel.filter(|p| p.key.id == row.id);
            row.validate_for(resident, elapsed_ticks, selected, hint)
                .map_err(Error::Notice)?;
        }
        // This also covers an empty scene and a page with a distant prefix.
        if page.any(nearby) {
            return Err(Error::ResidentMismatch);
        }
        Ok(())
    }
}

impl Serialize for Notices {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check_collection()
            .map_err(|e| S::Error::custom(format_args!("invalid notices: {e:?}")))?;
        self.rows.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Notices {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Rows(rows) = Rows::<Notice, MAX_RESIDENTS>::deserialize(deserializer)?;
        let notices = Self { rows };
        notices
            .check_collection()
            .map_err(|e| D::Error::custom(format_args!("invalid notices: {e:?}")))?;
        Ok(notices)
    }
}
