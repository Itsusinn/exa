//! Structural validation after resolving the two anchors and querying occupancy.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

use exa_protocol::MAX_PIPE_ROUTE;
type Cell = [i32; 3];

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Room {
    Free,
    Rack,
    Blocked,
}

#[cfg(verus_keep_ghost)]
verus! {
    // Face numbers are -X, +X, -Y, +Y, -Z, +Z. 6 denotes a non - unit step.
    pub(super) open spec fn face(a: Cell, b: Cell) -> u8 {
        let x = b[0] - a[0];
        let y = b[1] - a[1];
        let z = b[2] - a[2];
        if x == -1 && y == 0 && z == 0 { 0 }
        else if x == 1 && y == 0 && z == 0 { 1 }
        else if x == 0 && y == -1 && z == 0 { 2 }
        else if x == 0 && y == 1 && z == 0 { 3 }
        else if x == 0 && y == 0 && z == -1 { 4 }
        else if x == 0 && y == 0 && z == 1 { 5 }
        else { 6 }
    }

    pub(super) open spec fn fits(r: Room, x: u8, y: u8) -> bool {
        r == Room::Free || r == Room::Rack && x != 2 && x != 3 && y != 2 && y != 3
    }
    pub(super) open spec fn incoming(c: Seq<Cell>, i: int, enter: u8) -> u8 {
        if i == 0 { enter } else { face(c[i], c[i - 1]) }
    }
    pub(super) open spec fn outgoing(c: Seq<Cell>, i: int, leave: u8) -> u8 {
        if i + 1 == c.len() { leave } else { face(c[i], c[i + 1]) }
    }
    pub(super) open spec fn legal(c: Seq<Cell>, rooms: Seq<Option<Room>>, i: int, enter: u8, leave: u8) -> bool {
        let x = incoming(c, i, enter);
        let y = outgoing(c, i, leave);
        &&& forall|j: int| 0 <= j < i ==> #[trigger] c[j] != c[i]
        &&& x < 6 && y < 6 && x != y
        &&& rooms[i] matches Some(r) && fits(r, x, y)
    }
    pub(super) open spec fn pair(c: Seq<Cell>, i: int, enter: u8, leave: u8, p: [u8;2]) -> bool {
        let x = incoming(c, i, enter);
        let y = outgoing(c, i, leave);
        p[0] < p[1] < 6 && (p == [x, y] || p == [y, x])
    }
}

/* Allow Verus to reason about both faces without an iterator.
 * Origin Rust: fn admits(room: Room, ends: [u8; 2]) -> bool {
 *     room == Room::Free || (room == Room::Rack && ends.iter().all(|f| *f != 2 && *f != 3))
 * }
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == fits(room, ends[0], ends[1])))]
pub(super) fn admits(room: Room, ends: [u8; 2]) -> bool {
    match room {
        Room::Free => true,
        Room::Rack => ends[0] != 2 && ends[0] != 3 && ends[1] != 2 && ends[1] != 3,
        Room::Blocked => false,
    }
}

/* Use mathematical deltas without i32 overflow, preserving the special overflow error.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    ensures r.is_ok() == (face(a, b) < 6), r matches Ok(f) ==> f == face(a, b),
))]
fn direction(a: Cell, b: Cell) -> Result<u8, &'static str> {
    let x = i64::from(b[0]) - i64::from(a[0]);
    let y = i64::from(b[1]) - i64::from(a[1]);
    let z = i64::from(b[2]) - i64::from(a[2]);
    match (x, y, z) {
        (-1, 0, 0) => Ok(0),
        (1, 0, 0) => Ok(1),
        (0, -1, 0) => Ok(2),
        (0, 1, 0) => Ok(3),
        (0, 0, -1) => Ok(4),
        (0, 0, 1) => Ok(5),
        _ if x < i32::MIN as i64
            || x > i32::MAX as i64
            || y < i32::MIN as i64
            || y > i32::MAX as i64
            || z < i32::MIN as i64
            || z > i32::MAX as i64 =>
        {
            Err("pipe route step overflows coordinates")
        }
        _ => Err("pipe route has an invalid face"),
    }
}

/* Compare coordinates explicitly to expose array equality to Verus.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == (a == b)))]
fn same(a: Cell, b: Cell) -> bool {
    #[cfg(verus_keep_ghost)]
    proof! {
        if a[0] == b[0] && a[1] == b[1] && a[2] == b[2] {
            assert forall|i: int| 0 <= i < 3 implies a[i] == b[i] by {
                assert(i == 0 || i == 1 || i == 2);
            }
            assert(a =~= b);
        }
    }
    a[0] == b[0] && a[1] == b[1] && a[2] == b[2]
}

/* A bounded prefix scan replaces the set and canonicalizes both faces in one pass.
 * Origin Rust: <none; new executable code>
 */
#[cfg_attr(verus_keep_ghost, verus_spec(r =>
    requires rooms@.len() == cells@.len(), enter < 6, leave < 6,
    ensures r.is_ok() == (1 <= cells@.len() <= 32 && cells@[0] == a && cells@[cells@.len() - 1] == b
        && forall|i: int| 0 <= i < cells@.len() ==> #[trigger] legal(cells@, rooms@, i, enter, leave)),
        r matches Ok(v) ==> v@.len() == cells@.len() &&
            forall|i: int| 0 <= i < v@.len() ==> pair(cells@, i, enter, leave,#[trigger] v@[i]),
))]
pub(super) fn check(
    cells: &[Cell],
    rooms: &[Option<Room>],
    a: Cell,
    enter: u8,
    b: Cell,
    leave: u8,
) -> Result<Vec<[u8; 2]>, &'static str> {
    if cells.is_empty() || cells.len() > MAX_PIPE_ROUTE {
        return Err("pipe route must contain 1 to 32 new pipe cells");
    }
    if !same(cells[0], a) || !same(cells[cells.len() - 1], b) {
        return Err("pipe route no longer matches its endpoints");
    }
    let mut result = Vec::with_capacity(cells.len());
    let mut i = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= cells@.len() <= 32, rooms@.len() == cells@.len(), enter < 6, leave < 6,
            result@.len() == i,
            forall|k: int| 0 <= k < i ==> #[trigger] legal(cells@, rooms@, k, enter, leave),
            forall|k: int| 0 <= k < i ==> pair(cells@, k, enter, leave,#[trigger] result@[k]),
        decreases cells@.len() - i,
    ))]
    while i < cells.len() {
        let cell = cells[i];
        let Some(room) = rooms[i] else {
            #[cfg(verus_keep_ghost)]
            proof! { assert(!legal(cells@, rooms@, i as int, enter, leave)); }
            return Err("pipe route repeats a cell or exceeds world bounds");
        };
        let mut j = 0;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant j <= i < cells@.len(), cell == cells@[i as int],
                forall|k: int| 0 <= k < j ==> #[trigger] cells@[k] != cell,
            decreases i - j,
        ))]
        while j < i {
            if same(cell, cells[j]) {
                #[cfg(verus_keep_ghost)]
                proof! { assert(!legal(cells@, rooms@, i as int, enter, leave)); }
                return Err("pipe route repeats a cell or exceeds world bounds");
            }
            j += 1;
        }
        let x = if i == 0 {
            enter
        } else {
            match direction(cell, cells[i - 1]) {
                Ok(f) => f,
                Err(e) => {
                    #[cfg(verus_keep_ghost)]
                    proof! { assert(!legal(cells@, rooms@, i as int, enter, leave)); }
                    return Err(e);
                }
            }
        };
        let y = if i + 1 == cells.len() {
            leave
        } else {
            match direction(cell, cells[i + 1]) {
                Ok(f) => f,
                Err(e) => {
                    #[cfg(verus_keep_ghost)]
                    proof! { assert(!legal(cells@, rooms@, i as int, enter, leave)); }
                    return Err(e);
                }
            }
        };
        if x == y {
            #[cfg(verus_keep_ghost)]
            proof! { assert(!legal(cells@, rooms@, i as int, enter, leave)); }
            return Err("pipe route folds back through the same face");
        }
        let ends = if x < y { [x, y] } else { [y, x] };
        if !admits(room, ends) {
            #[cfg(verus_keep_ghost)]
            proof! { assert(!legal(cells@, rooms@, i as int, enter, leave)); }
            return Err("pipe route is blocked, unknown, or crosses a rack vertically");
        }
        #[cfg(verus_keep_ghost)]
        proof! { assert(legal(cells@, rooms@, i as int, enter, leave)); assert(pair(cells@, i as int, enter, leave, ends)); }
        result.push(ends);
        i += 1;
    }
    Ok(result)
}
