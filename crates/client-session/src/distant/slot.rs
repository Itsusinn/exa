#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use crate::mesh::TerrainMesh;
use exa_protocol::DistantTileKey;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy)]
#[cfg_attr(not(verus_keep_ghost), derive(Debug, PartialEq, Eq))]
pub struct Key {
    pub generation: u64,
    pub epoch: u64,
    pub tile: DistantTileKey,
    pub revision: u64,
    pub mesh_revision: u64,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct ReadyMesh {
    pub key: Key,
    pub effective_stride: u16,
    pub mesh: TerrainMesh,
}

/// The single CPU slot is retained through cancellation until the worker replies.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(not(verus_keep_ghost), derive(Default))]
pub(super) enum MeshSlot {
    #[cfg_attr(not(verus_keep_ghost), default)]
    Idle,
    Building(Key),
    Cancelling,
    Ready(ReadyMesh),
    Failed(String),
}

// From get_key_value, only for desired tiles. View epoch is intentionally absent.
pub(super) type Resident = Option<(DistantTileKey, u64, u64)>;

#[cfg(verus_keep_ghost)]
verus! {
    pub(super) open spec fn live(k: Key, generation:u64, resident: Resident) -> bool {
        k.generation == generation && resident == Some((k.tile,k.revision,k.mesh_revision))
    }
    pub(super) open spec fn accepts(slot: MeshSlot, result: Option<ReadyMesh>, generation:u64, resident: Resident) -> bool {
        match (slot,result) {
            (MeshSlot::Building(k), Some(r)) => k == r.key && live(k,generation,resident),
            _ => false,
        }
    }
}

/* Compare all fields explicitly, including the job's original view only for worker identity.
 * Origin Rust: <none; new executable code>
 */

#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (a == b)))]
fn same_tile(a: DistantTileKey, b: DistantTileKey) -> bool {
    #[cfg(verus_keep_ghost)]
    proof! {
        if a.origin[0] == b.origin[0] && a.origin[1] == b.origin[1] {
            assert(a.origin =~= b.origin);
        }
    }
    a.origin[0] == b.origin[0] && a.origin[1] == b.origin[1] && a.stride == b.stride
}

impl Key {
    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (self == other)))]
    fn same_job(self, other: Key) -> bool {
        self.generation == other.generation
            && self.epoch == other.epoch
            && same_tile(self.tile, other.tile)
            && self.revision == other.revision
            && self.mesh_revision == other.mesh_revision
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == live(self,generation,resident)))]
    pub(super) fn live(self, generation: u64, resident: Resident) -> bool {
        let Some((tile, revision, stamp)) = resident else {
            return false;
        };
        self.generation == generation
            && same_tile(self.tile, tile)
            && self.revision == revision
            && self.mesh_revision == stamp
    }
}

/* The channel and atomic signal stay native. The slot owns the complete returned mesh.
 * Origin Rust: <none; new executable code>
 */

impl MeshSlot {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ensures *final(self) == if *old(self) is Building || *old(self) is Cancelling { Self::Cancelling } else { Self::Idle },
    ))]
    pub(super) fn reset(&mut self) {
        *self = if matches!(self, Self::Building(_) | Self::Cancelling) {
            Self::Cancelling
        } else {
            Self::Idle
        };
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(ok =>
        ensures
            ok == accepts(*old(self),result,generation,resident),
            ok ==> *final(self) == Self::Ready(result.unwrap()),
            !ok ==> *final(self) == Self::Idle,
    ))]
    pub(super) fn receive(
        &mut self,
        result: Option<ReadyMesh>,
        generation: u64,
        resident: Resident,
    ) -> bool {
        if let (Self::Building(key), Some(done)) = (&*self, result) {
            if done.key.same_job(*key) && key.live(generation, resident) {
                *self = Self::Ready(done);
                return true;
            }
        }
        *self = Self::Idle;
        false
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        ensures
            *old(self) matches Self::Ready(done) ==> {
                &&& *final(self) == Self::Idle
                &&& r.is_some() == live(done.key,generation,resident)
                &&& r matches Some(m) ==> {
                    &&& m.mesh == done.mesh
                    &&& m.effective_stride == done.effective_stride
                    &&& m.key == Key {epoch, ..done.key}
                }
            },
            !(*old(self) is Ready) ==> *final(self) == *old(self) && r.is_none(),
    ))]
    pub(super) fn take(
        &mut self,
        generation: u64,
        resident: Resident,
        epoch: u64,
    ) -> Option<ReadyMesh> {
        if !matches!(self, Self::Ready(_)) {
            return None;
        }
        let mut slot = Self::Idle;
        std::mem::swap(self, &mut slot);
        let Self::Ready(mut done) = slot else {
            return None;
        };
        if !done.key.live(generation, resident) {
            return None;
        }
        done.key.epoch = epoch;
        Some(done)
    }
}
