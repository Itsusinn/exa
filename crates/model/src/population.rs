//! Network slots derived from a settlement's immutable home column.
//! Player IDs and starter zombies use separate ranges. The world seed
//! affects persistent UUIDs but never these IDs or their iteration order.
use crate::{community::Faction, valid_column, CHUNK_EDGE, WORLD_LIMIT};

const HALF: i32 = WORLD_LIMIT / CHUNK_EDGE;
const _: () = assert!(HALF == 2048);
const ZOMBIE: u32 = 0x8100_0000;
const VALLEY: u32 = 0x8200_0000;
const ROAD: u32 = 0x8300_0000;

fn slot(prefix: u32, home: [i32; 2]) -> Option<u32> {
    if !valid_column(home) {
        return None;
    }
    let [x, z] = home.map(|v| (v + HALF) as u32);
    Some(prefix | (x << 12) | z)
}

pub fn zombie_id(home: [i32; 2]) -> Option<u32> {
    slot(ZOMBIE, home)
}

/// One slot per faction and column, ordered by faction, X and then Z.
/// A valid slot does not imply that its resident has been generated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResidentId(u32);

impl ResidentId {
    pub const FIRST: u32 = VALLEY;
    pub const LAST: u32 = ROAD | 0x00ff_ffff;

    pub fn for_home(home: [i32; 2], faction: Faction) -> Option<Self> {
        let prefix = match faction {
            Faction::ValleyAid => VALLEY,
            Faction::RoadCrew => ROAD,
        };
        slot(prefix, home).map(Self)
    }

    pub fn from_raw(id: u32) -> Option<Self> {
        (Self::FIRST..=Self::LAST).contains(&id).then_some(Self(id))
    }

    pub fn get(self) -> u32 {
        self.0
    }

    pub fn faction(self) -> Faction {
        if self.0 < ROAD {
            Faction::ValleyAid
        } else {
            Faction::RoadCrew
        }
    }

    pub fn home(self) -> [i32; 2] {
        [self.0 >> 12, self.0].map(|v| (v & 0xfff) as i32 - HALF)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_retain_wire_values_and_sort_by_faction_then_column() {
        for (home, low) in [
            ([-2048, -2048], 0),
            ([-2048, 2047], 0xfff),
            ([-2047, -2048], 0x1000),
            ([-1, 0], 0x7ff800),
            ([0, -1], 0x8007ff),
            ([2047, 2047], 0xffffff),
        ] {
            assert_eq!(zombie_id(home), Some(0x8100_0000 | low));
            for (faction, prefix) in [
                (Faction::ValleyAid, 0x8200_0000),
                (Faction::RoadCrew, 0x8300_0000),
            ] {
                let raw = prefix | low;
                let id = ResidentId::from_raw(raw).unwrap();
                assert_eq!(id.faction(), faction);
                assert_eq!(id.home(), home);
                assert_eq!(ResidentId::for_home(home, faction).unwrap().get(), raw);
            }
        }
    }

    #[test]
    fn out_of_world_columns_and_nonresident_prefixes_never_alias() {
        for v in [i32::MIN, -2049, 2048, i32::MAX] {
            for home in [[v, 0], [0, v]] {
                assert_eq!(zombie_id(home), None);
                for faction in Faction::ALL {
                    assert_eq!(ResidentId::for_home(home, faction), None);
                }
            }
        }
        for raw in [0, 0x8000_0000, 0x81ff_ffff, 0x8400_0000, u32::MAX] {
            assert_eq!(ResidentId::from_raw(raw), None);
        }
    }
}
