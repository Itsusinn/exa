//! Survival maps must be unambiguous before validating references between them.
//! The default BTreeMap decoder silently keeps the last value for a repeated key.
use super::Profiles;
use serde::de::{Deserialize, Deserializer, Error, MapAccess, Visitor};
use std::{collections::BTreeMap, fmt, marker::PhantomData};

pub(super) fn profiles<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Profiles<T>, D::Error> {
    d.deserialize_map(Unique("duplicate profile UUID", PhantomData))
}

pub(super) fn required_profiles<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<Profiles<T>>, D::Error> {
    profiles(d).map(Some)
}

pub(super) fn coordinates<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<BTreeMap<[i32; 2], T>, D::Error> {
    d.deserialize_map(Unique("duplicate survival coordinates", PhantomData))
}

struct Unique<K, V>(&'static str, PhantomData<(K, V)>);

impl<'de, K: Ord + Deserialize<'de>, V: Deserialize<'de>> Visitor<'de> for Unique<K, V> {
    type Value = BTreeMap<K, V>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a map with unique keys")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut records = BTreeMap::new();
        while let Some((key, value)) = map.next_entry()? {
            if records.insert(key, value).is_some() {
                return Err(M::Error::custom(self.0));
            }
        }
        Ok(records)
    }
}
