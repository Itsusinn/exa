//! Compact page tuple and explicit update variants. Array declarations and
//! actual counts are bounded by the same visitor used for the public scene.

use super::{
    super::wire::Rows, check_inline, Error, GroundItem3d, GroundPage, GroundState, GroundUpdate,
    INLINE_LIMIT, MAX_REMOVED, PAGE_SIZE,
};
use serde::{de::Error as _, ser::Error as _, Deserialize, Deserializer, Serialize, Serializer};

fn invalid(error: Error) -> String {
    format!("invalid ground data: {error:?}")
}

impl Serialize for GroundPage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.check(None).map_err(|e| S::Error::custom(invalid(e)))?;
        let GroundState {
            player_id,
            tick,
            total,
        } = self.state;
        (player_id, tick, total, self.offset, &self.rows).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for GroundPage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        type Page = (u32, u64, usize, usize, Rows<GroundItem3d, PAGE_SIZE>);
        let (player_id, tick, total, offset, Rows(rows)) = Page::deserialize(deserializer)?;
        let page = Self {
            state: GroundState {
                player_id,
                tick,
                total,
            },
            offset,
            rows,
        };
        page.check(None).map_err(|e| D::Error::custom(invalid(e)))?;
        Ok(page)
    }
}

#[derive(Serialize, Deserialize)]
enum Update<R> {
    Inline,
    Paged(usize),
    Delta(u64, usize, R),
}

impl Serialize for GroundUpdate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate().map_err(|e| S::Error::custom(invalid(e)))?;
        match self {
            Self::Inline => Update::Inline,
            Self::Paged { total } => Update::Paged(*total),
            Self::Delta {
                base_tick,
                before,
                removed,
            } => Update::Delta(*base_tick, *before, removed),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for GroundUpdate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let update = match Update::<Rows<u32, MAX_REMOVED>>::deserialize(deserializer)? {
            Update::Inline => Self::Inline,
            Update::Paged(total) => Self::Paged { total },
            Update::Delta(base_tick, before, Rows(removed)) => Self::Delta {
                base_tick,
                before,
                removed,
            },
        };
        update
            .validate()
            .map_err(|e| D::Error::custom(invalid(e)))?;
        Ok(update)
    }
}

/// For the future Snapshot3d.items field via serde(with). Encodes exactly
/// the existing row array, including an empty array for Paged and Delta.
pub mod inline {
    use super::*;

    pub fn serialize<S: Serializer>(
        rows: &[GroundItem3d],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        check_inline(rows, None).map_err(|e| S::Error::custom(invalid(e)))?;
        rows.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<GroundItem3d>, D::Error> {
        let Rows(rows) = Rows::<GroundItem3d, INLINE_LIMIT>::deserialize(deserializer)?;
        check_inline(&rows, None).map_err(|e| D::Error::custom(invalid(e)))?;
        Ok(rows)
    }
}
