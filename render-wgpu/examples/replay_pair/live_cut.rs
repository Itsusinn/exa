//! Independent cut audit in 16 m column units. A tile is not a draw call:
//! empty, current results carry coverage too. An unreceived tile never does.
use super::*;
use records::{fields, number};
use std::collections::BTreeSet;
type Key = [i32; 3];

fn rows<'a>(v: &'a Value, k: &str) -> Result<&'a [Value]> {
    Ok(v[k].as_array().context("missing set")?)
}
fn int(v: &Value) -> Result<i32> {
    let n = i32::try_from(v.as_i64().context("coordinate")?)?;
    ensure!(n.abs_diff(0) <= 32768, "coordinate out of range");
    Ok(n)
}
fn key(v: &Value) -> Result<Key> {
    let [x, y, z] = [int(&v[0])?, int(&v[1])?, int(&v[2])?];
    ensure!(x % 16 == 0 && z % 16 == 0, "unaligned");
    Ok([x / 16, y, z / 16])
}
fn guard([x, n, z]: Key, [a, b]: [i32; 2]) -> bool {
    x <= a + 4 && x + n > a - 4 && z <= b + 4 && z + n > b - 4
}
fn plan(k: Key, c: [i32; 2], want: &mut BTreeSet<Key>) {
    want.insert(k);
    let [x, n, z] = k;
    let [a, b] = c;
    let dist = (x - a).max(a - x - n + 1).max(z - b).max(b - z - n + 1);
    if n > 1 && (guard(k, c) || dist <= 2 * n) {
        for i in [x, x + n / 2] {
            for j in [z, z + n / 2] {
                plan([i, n / 2, j], c, want);
            }
        }
    }
}
fn expected(c: [i32; 2]) -> (BTreeSet<Key>, BTreeSet<Key>) {
    let [x, z] = c.map(|v| v.div_euclid(32));
    let mut roots = BTreeSet::new();
    let mut want = BTreeSet::new();
    for i in x - 4..=x + 4 {
        for j in z - 4..=z + 4 {
            let k = [i * 32, 32, j * 32];
            roots.insert(k);
            plan(k, c, &mut want);
        }
    }
    (roots, want)
}
fn valid(k: Key, roots: &BTreeSet<Key>) -> Result<()> {
    let [x, n, z] = k;
    ensure!(
        matches!(n, 1 | 2 | 4 | 8 | 16 | 32)
            && x % n == 0
            && z % n == 0
            && roots.contains(&[x.div_euclid(32) * 32, 32, z.div_euclid(32) * 32]),
        "invalid tile {k:?}"
    );
    Ok(())
}

pub(super) fn verify(v: &Value, r: &Value) -> Result<Value> {
    fields(
        v,
        &json!({"epoch":r["epoch"],"generation":r["generation"],"center":r["center"],
        "fallback":r["fallback"],"active":r["active"],"error":""}),
    )?;
    ensure!(
        number(v, "epoch")? > 0
            && r["epoch"] == r["bridge_epoch"]
            && r["generation"] == r["plan_generation"]
            && number(r, "post_us")? <= number(v, "begin_us")?
            && number(v, "begin_us")? <= number(v, "checked_us")?,
        "plan clock"
    );
    let c = [int(&v["center"][0])?, int(&v["center"][1])?];
    let (roots, mut want) = expected(c);
    ensure!(
        rows(v, "roots")?.len() == 81
            && rows(v, "roots")?
                .iter()
                .map(key)
                .collect::<Result<BTreeSet<_>>>()?
                == roots,
        "root extent"
    );
    let mut sections = BTreeSet::new();
    let mut cols = BTreeMap::new();
    for p in rows(v, "sections")? {
        let k @ [x, y, z] = key(p)?;
        ensure!(
            (0..128).contains(&y) && y % 16 == 0 && sections.insert(k),
            "bad near section"
        );
        *cols.entry([x, 1, z]).or_insert(0) += 1;
    }
    let mut active = BTreeSet::new();
    let mut nodes = BTreeMap::new();
    for n in rows(v, "nodes")? {
        let k = key(n)?;
        valid(k, &roots)?;
        let rev = (
            n[3].as_u64().context("source")?,
            n[4].as_u64().context("mesh")?,
        );
        ensure!(
            nodes.insert(k, rev).is_none() && n[5].is_u64(),
            "duplicate mesh"
        );
        if n[6].as_bool().context("visibility")? {
            ensure!(k[1] == 1 || !guard(k, c), "coarse guard");
            active.insert(k);
        }
    }
    ensure!(active.len() as u64 == number(v, "active")?, "visibility");
    let mut near_nodes = BTreeSet::new();
    for (field, hidden) in [("near_visible", false), ("near_hidden", true)] {
        for p in rows(v, field)? {
            let k @ [x, _, z] = key(p)?;
            ensure!(
                near_nodes.insert(k) && active.contains(&[x, 1, z]) == hidden,
                "near/far handoff"
            );
        }
    }
    let mut received = 0;
    let mut current = 0;
    ensure!(want.len() as u64 == number(r, "wanted")?, "plan size");
    for t in rows(v, "wanted")? {
        let k = key(t)?;
        ensure!(want.remove(&k), "unexpected target");
        if t[4] == -1 {
            continue;
        }
        received += 1;
        let rev = (
            t[3].as_u64().context("revision")?,
            t[4].as_u64().context("version")?,
        );
        if t[3] == t[5] && t[4] == t[6] && nodes.get(&k) == Some(&rev) {
            current += 1;
        }
    }
    ensure!(
        want.is_empty() && v["current"] == current && v["received"] == received,
        "target accounting"
    );
    for (k, &n) in &cols {
        if n == 8 {
            valid(*k, &roots)?;
            ensure!(active.insert(*k), "near overlap");
        }
    }
    // Aligned dyadic squares are disjoint unless one contains the other.
    let mut totals = BTreeMap::new();
    for &[x, n, z] in &active {
        let mut p = n * 2;
        while p <= 32 {
            ensure!(
                !active.contains(&[x.div_euclid(p) * p, p, z.div_euclid(p) * p]),
                "parent overlap"
            );
            p *= 2;
        }
        *totals
            .entry((x.div_euclid(32), z.div_euclid(32)))
            .or_insert(0) += n * n;
    }
    let covered = totals.values().filter(|&&n| n == 1024).count();
    ensure!(v["covered"] == covered, "false coverage");
    let [a, b] = c;
    let mut near =
        sections.len() == 392 && r["pending"] == 0 && r["loaded"] == 392 && r["uploaded"] == 392;
    let mut fine = true;
    for x in a - 4..=a + 4 {
        for z in b - 4..=b + 4 {
            if (x - a).abs().max((z - b).abs()) <= 3 {
                near &= cols.get(&[x, 1, z]) == Some(&8);
            }
            fine &= active.contains(&[x, 1, z]);
        }
    }
    let full = near
        && fine
        && covered == 81
        && current == rows(v, "wanted")?.len()
        && ["pending", "ready", "in_flight", "fallback"]
            .iter()
            .all(|k| v[*k] == 0);
    ensure!(v["full"] == full, "false readiness");
    let label = v["label"].as_str().context("cut label")?;
    if label != "cross" {
        ensure!(near && fine, "incomplete guard");
        if label.ends_with("_coverage") {
            ensure!(covered == 81, "coverage gap");
        }
        if matches!(label, "forest" | "landing") {
            ensure!(full, "incomplete hold");
        }
    }
    Ok(
        json!({"label":label,"frame":r["frame"],"epoch":v["epoch"],"center":c,"near":near,"guard":fine,
        "covered":covered,"full":full,"current":current,"received":received,"wanted":r["wanted"],
        "zero_vertices":rows(v,"nodes")?.iter().filter(|n|n[5]==0).count()}),
    )
}

#[test]
fn negative_extent() {
    let (roots, want) = expected([-12, 0]);
    assert_eq!((roots.len(), want.len()), (81, 581));
    assert!(roots.contains(&[-160, 32, -128]));
    assert!(valid([-11, 2, 0], &roots).is_err());
    assert!(valid([128, 32, 0], &roots).is_err());
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Value, Value) {
        let center = [-12, 0];
        let (roots, plan) = expected(center);
        let mut nodes = vec![];
        let mut wanted = vec![];
        let mut sections = vec![];
        let mut count = 0;
        for &[x, n, z] in &plan {
            let near = n == 1 && (x + 12).abs() <= 3 && z.abs() <= 3;
            if near {
                for i in 0..8 {
                    sections.push([x * 16, i * 16, z * 16]);
                }
            }
            let visible = !near && !plan.contains(&[x, n / 2, z]);
            count += usize::from(visible);
            nodes.push(json!([x * 16, n, z * 16, 0, 1, 0, visible]));
            wanted.push([x * 16, n, z * 16, 0, 1, 0, 1]);
        }
        let roots = roots
            .iter()
            .map(|[x, n, z]| [x * 16, *n, z * 16])
            .collect::<Vec<_>>();
        let v = json!({"label":"forest","epoch":1,"generation":2,"center":center,"active":count,"fallback":0,"error":"",
            "begin_us":5,"checked_us":6,"roots":roots,"sections":sections,"nodes":nodes,"wanted":wanted,"near_visible":[],"near_hidden":[],
            "covered":81,"current":plan.len(),"received":plan.len(),"pending":0,"in_flight":0,"ready":0,"full":true});
        let row = json!({"post_us":4,"epoch":1,"bridge_epoch":1,"generation":2,"plan_generation":2,"center":center,"fallback":0,
            "active":count,"wanted":plan.len(),"pending":0,"loaded":392,"uploaded":392});
        (v, row)
    }
    #[test]
    fn reject_false_completion() -> Result<()> {
        let (v, row) = fixture();
        verify(&v, &row)?;
        for path in [
            "/roots/0/0",
            "/wanted/0/4",
            "/nodes/0/4",
            "/sections/0/1",
            "/epoch",
            "/pending",
            "/ready",
            "/fallback",
            "/in_flight",
        ] {
            let mut bad = v.clone();
            let value = bad.pointer_mut(path).unwrap();
            *value = json!(value.as_i64().unwrap() + 1);
            assert!(verify(&bad, &row).is_err(), "{path}");
        }
        for visible in [true, false] {
            let mut bad = v.clone();
            let mut row = row.clone();
            let n = bad["nodes"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|n| n[6] == visible && n[1] == 32)
                .unwrap();
            n[6] = json!(!visible);
            let count = bad["active"].as_i64().unwrap() + if visible { -1 } else { 1 };
            bad["active"] = json!(count);
            row["active"] = json!(count);
            assert!(verify(&bad, &row).is_err());
        }
        Ok(())
    }
}
