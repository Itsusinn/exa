use super::{PublicScene, Resident, VehicleSnapshot, MAX_RESIDENTS, MAX_VEHICLES};
use serde::{
    de::{Error, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize, Serializer,
};
use std::fmt;

impl Serialize for PublicScene {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate().map_err(|e| {
            <S::Error as serde::ser::Error>::custom(format_args!("invalid public scene: {e:?}"))
        })?;
        (&self.vehicles, &self.residents).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PublicScene {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        type SceneRows = (
            Rows<VehicleSnapshot, MAX_VEHICLES>,
            Rows<Resident, MAX_RESIDENTS>,
        );
        let (Rows(vehicles), Rows(residents)) = SceneRows::deserialize(deserializer)?;
        Self::new(vehicles, residents)
            .map_err(|e| D::Error::custom(format_args!("invalid public scene: {e:?}")))
    }
}

// Check MessagePack array declarations before reserving. Count actual rows
// independently so absent or understated hints cannot bypass the bound.
pub(super) struct Rows<T, const LIMIT: usize, const PRIVATE: bool = false>(pub(super) Vec<T>);

impl<'de, T: Deserialize<'de>, const LIMIT: usize, const PRIVATE: bool> Deserialize<'de>
    for Rows<T, LIMIT, PRIVATE>
{
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(Self(Vec::new()))
    }
}

impl<'de, T: Deserialize<'de>, const LIMIT: usize, const PRIVATE: bool> Visitor<'de>
    for Rows<T, LIMIT, PRIVATE>
{
    type Value = Self;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = if PRIVATE { "private" } else { "public" };
        write!(f, "at most {LIMIT} {kind} rows")
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<Self, A::Error> {
        let hint = seq.size_hint().unwrap_or_default();
        if hint > LIMIT {
            return Err(A::Error::invalid_length(hint, &self));
        }
        self.0.reserve_exact(hint);
        while let Some(row) = seq.next_element()? {
            if self.0.len() == LIMIT {
                return Err(A::Error::invalid_length(LIMIT + 1, &self));
            }
            self.0.push(row);
        }
        Ok(self)
    }
}

#[cfg(test)]
#[test]
fn unknown_length_still_enforces_actual_count() {
    use serde::de::value::{Error as ValueError, SeqDeserializer};
    let rows = (0..3u8).filter(|_| true);
    let seq = SeqDeserializer::<_, ValueError>::new(rows);
    assert!(Rows::<u8, 2>::deserialize(seq).is_err());
}
