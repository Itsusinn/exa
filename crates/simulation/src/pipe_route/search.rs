//! Bounded A* with one occupancy query per cell and one cost per incoming face.
use super::{
    endpoints, equipment,
    path::{self, admits, Room},
    room, Cell, CheckedRoute, Grid, PipeAnchor, MAX_PIPE_ROUTE, MAX_ROUTE_EXPANSIONS,
};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

struct Site {
    room: Room,
    best: [usize; 6],
}

impl Site {
    fn new(grid: &Grid, cell: Cell) -> Self {
        Self {
            room: room(grid, cell),
            best: [usize::MAX; 6],
        }
    }
}

// A cheaper arrival can replace a cost, but never an enqueued route's ancestry.
struct Node {
    cell: Cell,
    incoming: u8,
    len: usize,
    parent: Option<usize>,
}

fn ancestors(nodes: &[Node], index: usize) -> impl Iterator<Item = Cell> + '_ {
    std::iter::successors(Some(index), |&i| nodes[i].parent).map(|i| nodes[i].cell)
}

fn manhattan(a: Cell, b: Cell) -> usize {
    (0..3).map(|i| (a[i] - b[i]).unsigned_abs() as usize).sum()
}

pub(super) fn plan(
    grid: &Grid,
    start: PipeAnchor,
    end: PipeAnchor,
) -> Result<CheckedRoute, String> {
    let (a, enter, b, leave) = endpoints(grid, start, end)?;
    let distance = manhattan(a, b);
    if distance + 1 > MAX_PIPE_ROUTE {
        return Err("pipe route exceeds 32 new cells".into());
    }
    let mut first = Site::new(grid, a);
    first.best[usize::from(enter)] = 0;
    let mut sites = HashMap::from([(a, first)]);
    if sites[&a].room == Room::Blocked
        || sites.entry(b).or_insert_with(|| Site::new(grid, b)).room == Room::Blocked
    {
        return Err("pipe route endpoint is blocked or unknown".into());
    }

    let mut nodes = vec![Node {
        cell: a,
        incoming: enter,
        len: 1,
        parent: None,
    }];
    // Order by estimate, cost, then insertion index. Stale pops also spend the budget.
    let mut open = BinaryHeap::from([Reverse((distance * 10, 0, 0))]);
    for _ in 0..MAX_ROUTE_EXPANSIONS {
        let Some(Reverse((_, g, index))) = open.pop() else {
            return Err("no pipe route through known free cells".into());
        };
        let Node {
            cell,
            incoming,
            len,
            ..
        } = nodes[index];
        let site = &sites[&cell];
        if site.best[usize::from(incoming)] != g {
            continue;
        }
        let current = site.room;
        if cell == b && incoming != leave && admits(current, [incoming, leave]) {
            let mut cells = Vec::with_capacity(len);
            cells.extend(ancestors(&nodes, index));
            cells.reverse();
            let rooms: Vec<_> = cells.iter().map(|c| Some(sites[c].room)).collect();
            let faces = path::check(&cells, &rooms, a, enter, b, leave)?;
            return Ok(CheckedRoute { cells, faces });
        }
        if len == MAX_PIPE_ROUTE {
            continue;
        }

        for outgoing in 0..6 {
            if outgoing == incoming || !admits(current, [incoming, outgoing]) {
                continue;
            }
            let normal = equipment::face_normal(outgoing).expect("six route faces");
            let next = std::array::from_fn(|i| cell[i] + normal[i]);
            let remaining = manhattan(next, b);
            if len + 1 + remaining > MAX_PIPE_ROUTE {
                continue;
            }
            let site = sites.entry(next).or_insert_with(|| Site::new(grid, next));
            let next_incoming = outgoing ^ 1;
            if site.room == Room::Blocked
                || (site.room == Room::Rack && matches!(next_incoming, 2 | 3))
            {
                continue;
            }
            let cost = g + 10 + usize::from((incoming ^ 1) != outgoing);
            let best = &mut site.best[usize::from(next_incoming)];
            if *best <= cost || ancestors(&nodes, index).any(|cell| cell == next) {
                continue;
            }
            *best = cost;
            open.push(Reverse((cost + remaining * 10, cost, nodes.len())));
            nodes.push(Node {
                cell: next,
                incoming: next_incoming,
                len: len + 1,
                parent: Some(index),
            });
        }
    }
    Err("pipe route search reached its 8192 expansion limit".into())
}
