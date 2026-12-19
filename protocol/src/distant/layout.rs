#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use crate::{valid_block, valid_column, WORLD_HEIGHT, WORLD_LIMIT};
#[cfg(not(verus_keep_ghost))]
use serde::{Deserialize, Serialize};

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const FAR_FINE_RADIUS: i32 = 4;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy)]
#[cfg_attr(
    not(verus_keep_ghost),
    derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)
)]
pub struct DistantTileKey {
    /// Minimum X/Z world coordinates in metres, aligned to span().
    pub origin: [i32; 2],
    pub stride: u8,
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn level(s: int) -> bool {
        s == 1 || s == 2 || s == 4 || s == 8 || s == 16 || s == 32
    }
    pub open spec fn fits(v: int, width: int) -> bool {
        -32768 <= v && v + width <= 32768 && v % width == 0
    }
    pub open spec fn legal(k: DistantTileKey) -> bool {
        &&& level(k.stride as int)
        &&& fits(k.origin[0] as int, 16 * k.stride)
        &&& fits(k.origin[1] as int, 16 * k.stride)
    }
    pub open spec fn covers(k: DistantTileKey, c: [i32;2]) -> bool {
        &&& crate::column::column_in_world(c)
        &&& k.origin[0] <= 16 * c[0] < k.origin[0] + 16 * k.stride
        &&& k.origin[1] <= 16 * c[1] < k.origin[1] + 16 * k.stride
    }

    pub open spec fn quadrants(p: DistantTileKey, a: [DistantTileKey;4]) -> bool {
        let x = p.origin[0];
        let z = p.origin[1];
        let h = 8 * p.stride;
        &&& forall|i:int| 0 <= i < 4 ==> 2 * (#[trigger] a[i]).stride == p.stride && legal(a[i])
        &&& a[0].origin[0] == x && a[0].origin[1] == z
        &&& a[1].origin[0] == x + h && a[1].origin[1] == z
        &&& a[2].origin[0] == x && a[2].origin[1] == z + h
        &&& a[3].origin[0] == x + h && a[3].origin[1] == z + h
    }

    pub(super) open spec fn guarded(k: DistantTileKey, center:[i32;2]) -> bool {
        &&& k.origin[0] < (center[0] + 5) * 16
        &&& k.origin[0] + 16*k.stride > (center[0] - 4) * 16
        &&& k.origin[1] < (center[1] + 5) * 16
        &&& k.origin[1] + 16*k.stride > (center[1] - 4) * 16
    }

    // Counting memberships proves both coverage and pairwise exclusion.
    pub proof fn partition(p: DistantTileKey, a: [DistantTileKey;4], c: [i32;2])
        requires legal(p), quadrants(p,a),
        ensures (covers(a[0],c) as int) + (covers(a[1],c) as int)
              + (covers(a[2],c) as int) + (covers(a[3],c) as int)
              == (covers(p,c) as int),
    {}

    proof fn halves(v:int, s:int)
        requires level(s), s > 1, fits(v, 16*s),
        ensures fits(v, 8*s), fits(v + 8*s, 8*s),
    {
        if s == 2 { assert(v % 32 == 0); assert(v % 16 == 0); assert((v + 16) % 16 == 0); }
        if s == 4 { assert(v % 64 == 0); assert(v % 32 == 0); assert((v + 32) % 32 == 0); }
        if s == 8 { assert(v % 128 == 0); assert(v % 64 == 0); assert((v + 64) % 64 == 0); }
        if s == 16 { assert(v % 256 == 0); assert(v % 128 == 0); assert((v + 128) % 128 == 0); }
        if s == 32 { assert(v % 512 == 0); assert(v % 256 == 0); assert((v + 256) % 256 == 0); }
    }
}

impl DistantTileKey {
    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == 16 * self.stride))]
    pub fn span(self) -> i32 {
        16 * self.stride as i32
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == if self.stride < 4 { self.stride } else { 4 }))]
    pub fn y_stride(self) -> u8 {
        self.stride.min(4)
    }

    /* Expand from_fn in x-fast order to expose each origin.
     * Origin Rust: pub fn children(self) -> Option<[Self; 4]> {
     *         if !matches!(self.stride, 2 | 4 | 8 | 16 | 32) || distant_tile_block_count(self).is_none() {
     *             return None;
     *         }
     *         let stride = self.stride / 2;
     *         let half = 16 * i32::from(stride);
     *         Some(std::array::from_fn(|i| Self {
     *             origin: [
     *                 self.origin[0] + (i as i32 % 2) * half,
     *                 self.origin[1] + (i as i32 / 2) * half,
     *             ],
     *             stride,
     *         }))
     *     }
     */

    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        ensures r.is_some() == (legal(self) && self.stride > 1),
            r matches Some(a) ==> quadrants(self,a),
    ))]
    pub fn children(self) -> Option<[Self; 4]> {
        if !matches!(self.stride, 2 | 4 | 8 | 16 | 32) || distant_tile_block_count(self).is_none() {
            return None;
        }
        let stride = self.stride / 2;
        let half = 16 * stride as i32;
        let [x, z] = self.origin;
        #[cfg(verus_keep_ghost)]
        proof! {
            halves(x as int, self.stride as int);
            halves(z as int, self.stride as int);
        }
        Some([
            Self {
                origin: [x, z],
                stride,
            },
            Self {
                origin: [x + half, z],
                stride,
            },
            Self {
                origin: [x, z + half],
                stride,
            },
            Self {
                origin: [x + half, z + half],
                stride,
            },
        ])
    }

    /* Expose the protected square and the strict distance threshold to Verus.
     * Origin Rust: let guard = (0..2).all(|i| {
     *         key.origin[i] < (center[i] + FAR_FINE_RADIUS + 1) * 16
     *             && key.origin[i] + key.span() > (center[i] - FAR_FINE_RADIUS) * 16
     *     });
     *     if let Some(children) = key
     *         .children()
     *         .filter(|_| guard || distance < 2 * key.span())
     *     {
     */

    #[cfg_attr(verus_keep_ghost, verus_spec(r =>
        requires legal(self), crate::column::column_in_world(center),
        ensures
            r.is_some() == (self.stride > 1 && (guarded(self,center) || distance < 32*self.stride)),
            r matches Some(a) ==> quadrants(self,a),
            forall|c:[i32;2]| self.stride > 1 && #[trigger] covers(self,c)
                && center[0]-4 <= c[0] <= center[0]+4
                && center[1]-4 <= c[1] <= center[1]+4 ==> r.is_some(),
    ))]
    pub(super) fn refine(self, center: [i32; 2], distance: i32) -> Option<[Self; 4]> {
        let guard = self.origin[0] < (center[0] + FAR_FINE_RADIUS + 1) * 16
            && self.origin[0] + self.span() > (center[0] - FAR_FINE_RADIUS) * 16
            && self.origin[1] < (center[1] + FAR_FINE_RADIUS + 1) * 16
            && self.origin[1] + self.span() > (center[1] - FAR_FINE_RADIUS) * 16;
        if guard || distance < 2 * self.span() {
            self.children()
        } else {
            None
        }
    }

    /* Check both axes explicitly, including for malformed keys.
     * Origin Rust: pub fn contains_column(self, column: [i32; 2]) -> bool {
     *         valid_column(column)
     *             && self.origin.iter().zip(column).all(|(&lo, c)| {
     *                 let pos = i64::from(c) * 16;
     *                 i64::from(lo) <= pos && pos < i64::from(lo) + i64::from(self.span())
     *             })
     *     }
     */

    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == covers(self,column)))]
    pub fn contains_column(self, column: [i32; 2]) -> bool {
        let x = column[0] as i64 * 16;
        let z = column[1] as i64 * 16;
        let width = self.span() as i64;
        valid_column(column)
            && self.origin[0] as i64 <= x
            && x < self.origin[0] as i64 + width
            && self.origin[1] as i64 <= z
            && z < self.origin[1] as i64 + width
    }
}

/* After bounds checks translate by a multiple of every valid span to use unsigned remainder.
 * Origin Rust: pub fn distant_tile_block_count(key: DistantTileKey) -> Option<usize> {
 *     if !matches!(key.stride, 1 | 2 | 4 | 8 | 16 | 32) {
 *         return None;
 *     }
 *     let span = key.span();
 *     if key
 *         .origin
 *         .iter()
 *         .any(|&v| v.rem_euclid(span) != 0 || v < -WORLD_LIMIT || v > WORLD_LIMIT - span)
 *     {
 *         return None;
 *     }
 *     Some(16 * 16 * WORLD_HEIGHT as usize / usize::from(key.y_stride()))
 * }
 */

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires level(s as int),
    ensures r == fits(v as int,16*s),
))]
fn aligned(v: i32, s: u8) -> bool {
    let width = 16 * s as i32;
    #[cfg(verus_keep_ghost)]
    proof! {
        assert(WORLD_LIMIT == 32768);
        if s == 1 { assert((v + 32768) % 16 == v as int % 16); }
        if s == 2 { assert((v + 32768) % 32 == v as int % 32); }
        if s == 4 { assert((v + 32768) % 64 == v as int % 64); }
        if s == 8 { assert((v + 32768) % 128 == v as int % 128); }
        if s == 16 { assert((v + 32768) % 256 == v as int % 256); }
        if s == 32 { assert((v + 32768) % 512 == v as int % 512); }
    }
    if v < -WORLD_LIMIT || v > WORLD_LIMIT - width {
        return false;
    }
    let remainder = (v + WORLD_LIMIT) as u32 % width as u32;
    remainder == 0
}

#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r.is_some() == legal(key),
        r matches Some(n) ==> n == if key.stride == 1 { 32768usize } else if key.stride == 2 { 16384 } else { 8192 },
))]
pub fn distant_tile_block_count(key: DistantTileKey) -> Option<usize> {
    if !matches!(key.stride, 1 | 2 | 4 | 8 | 16 | 32) {
        return None;
    }
    if !aligned(key.origin[0], key.stride) || !aligned(key.origin[1], key.stride) {
        return None;
    }
    let cells = 256 * WORLD_HEIGHT as u32;
    let count = match key.y_stride() {
        1 => cells,
        2 => cells / 2,
        _ => cells / 4,
    };
    Some(count as usize)
}

#[cfg(verus_keep_ghost)]
verus! {
    pub open spec fn payload(key: DistantTileKey, blocks: Seq<u8>) -> bool {
        &&& legal(key)
        &&& blocks.len() == if key.stride == 1 { 32768nat } else if key.stride == 2 { 16384 } else { 8192 }
        &&& forall|i:int| 0 <= i < blocks.len() ==> #[trigger] blocks[i] < 24
    }
}

/* Expose the validated prefix and the exact rejection point.
 * Origin Rust: distant_tile_block_count(key) == Some(blocks.len()) && blocks.iter().all(|&b| valid_block(b))
 */
/// Native tile layout: x + 16 * (z + 16 * y). Never expand it to 1m voxels.
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == payload(key,blocks@)))]
pub fn valid_distant_tile(key: DistantTileKey, blocks: &[u8]) -> bool {
    if distant_tile_block_count(key) != Some(blocks.len()) {
        return false;
    }
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= blocks.len(), forall|j:int| 0 <= j < i ==> #[trigger] blocks@[j] < 24,
        decreases blocks.len() - i,
    ))]
    while i < blocks.len() {
        if !valid_block(blocks[i]) {
            return false;
        }
        i += 1;
    }
    true
}
