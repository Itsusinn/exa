use super::super::wire::Rows;
use super::{
    PageRequest, PrivateSnapshot, Receipt, Scores, Selection, Tracking, TrackingPage,
    VehicleResult, TRACKING_PAGE_SIZE,
};
use serde::{de::Error as _, ser::Error as _, Deserialize, Deserializer, Serialize, Serializer};

impl Serialize for PageRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate()
            .map_err(|e| S::Error::custom(format_args!("invalid page request: {e:?}")))?;
        (self.player_id, self.generation, self.request_id, self.after).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PageRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (player_id, generation, request_id, after) = Deserialize::deserialize(deserializer)?;
        let request = Self {
            player_id,
            generation,
            request_id,
            after,
        };
        request
            .validate()
            .map_err(|e| D::Error::custom(format_args!("invalid page request: {e:?}")))?;
        Ok(request)
    }
}

impl Serialize for PrivateSnapshot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate()
            .map_err(|e| S::Error::custom(format_args!("invalid private snapshot: {e:?}")))?;
        let page = &self.tracking;
        (
            self.player_id,
            self.generation,
            self.elapsed_ticks,
            self.scores,
            (
                page.request_id,
                page.after,
                page.total,
                &page.rows,
                page.next_after,
            ),
            &self.selection,
            &self.receipt,
            &self.vehicle_result,
        )
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PrivateSnapshot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        type Page = (
            u64,
            Option<u32>,
            u32,
            Rows<Tracking, TRACKING_PAGE_SIZE, true>,
            Option<u32>,
        );
        type Fields = (
            u32,
            u32,
            u64,
            Scores,
            Page,
            Option<Selection>,
            Option<Receipt>,
            Option<VehicleResult>,
        );
        let (
            player_id,
            generation,
            elapsed_ticks,
            scores,
            (request_id, after, total, Rows(rows), next_after),
            selection,
            receipt,
            vehicle_result,
        ) = Fields::deserialize(deserializer)?;
        let snapshot = Self {
            player_id,
            generation,
            elapsed_ticks,
            scores,
            tracking: TrackingPage {
                request_id,
                after,
                total,
                rows,
                next_after,
            },
            selection,
            receipt,
            vehicle_result,
        };
        snapshot
            .validate()
            .map_err(|e| D::Error::custom(format_args!("invalid private snapshot: {e:?}")))?;
        Ok(snapshot)
    }
}
