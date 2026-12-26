#!/usr/bin/env -S cargo +nightly -Zscript
---cargo
[package]
edition = "2024"
[dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
---
mod support;

use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    path::Path,
    process::Command,
};
use support::Result;

// A package may use only explicitly listed packages from earlier layers.
// Client packages must also remain isolated through third-party dependencies.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    Domain,
    Data,
    Protocol,
    Rules,
    Authority,
    State,
    Session,
    Controller,
    View,
    Loopback,
    Desktop,
    Replay,
    Capture,
    // Retain old layer names for policies read from a merge base.
    Scene,
    Comparison,
    // Only development dependencies may point here.
    TestSupport,
}

impl Layer {
    fn client(self) -> bool {
        matches!(
            self,
            Self::State | Self::Session | Self::Controller | Self::View
        )
    }
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    layer: Layer,
    #[serde(default)]
    normal: Vec<String>,
    #[serde(default)]
    optional: Vec<String>,
    #[serde(default)]
    build: Vec<String>,
    #[serde(default)]
    optional_build: Vec<String>,
}

type Policy = BTreeMap<String, Rule>;

#[derive(Deserialize)]
struct Metadata {
    workspace_members: BTreeSet<String>,
    packages: Vec<Package>,
    resolve: Resolve,
}
#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    source: Option<String>,
    dependencies: Vec<Declaration>,
}
#[derive(Deserialize)]
struct Declaration {
    name: String,
    path: Option<String>,
    kind: Option<String>,
    target: Option<String>,
    optional: bool,
}
#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}
#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Edge>,
}
#[derive(Deserialize)]
struct Edge {
    pkg: String,
    dep_kinds: Vec<Kind>,
}
#[derive(Deserialize)]
struct Kind {
    kind: Option<String>,
}

impl Rule {
    fn edges(&self) -> impl Iterator<Item = (&'static str, &String)> {
        [
            ("normal", &self.normal),
            ("optional", &self.optional),
            ("build", &self.build),
            ("optional_build", &self.optional_build),
        ]
        .into_iter()
        .flat_map(|(kind, deps)| deps.iter().map(move |name| (kind, name)))
    }
}

fn check(meta: &Metadata, policy: &Policy, base: Option<&Policy>) -> Vec<String> {
    let mut errors = Vec::new();
    let by_id: BTreeMap<_, _> = meta.packages.iter().map(|p| (&p.id, p)).collect();
    let members: BTreeSet<_> = meta
        .workspace_members
        .iter()
        .map(|id| &by_id[id].name)
        .collect();
    for name in &members {
        if !policy.contains_key(*name) {
            errors.push(format!("{name}: missing layer"));
        }
    }
    for (name, rule) in policy {
        if !members.contains(name) {
            errors.push(format!("{name}: stale layer entry"));
        }
        let old = base.and_then(|b| b.get(name));
        if old.is_some_and(|r| r.layer != rule.layer) {
            errors.push(format!("{name}: layer changed from base"));
        }
        let mut seen = BTreeSet::new();
        for (kind, dep) in rule.edges() {
            if !seen.insert((kind, dep)) || !policy.get(dep).is_some_and(|r| r.layer < rule.layer) {
                errors.push(format!(
                    "{name} -> {dep}: duplicate, unknown or non-lower {kind} rule"
                ));
            }
            if old.is_some_and(|r| !r.edges().any(|edge| edge == (kind, dep))) {
                errors.push(format!("{name} -> {dep}: new {kind} permission since base"));
            }
        }
    }
    // Cargo reports the package name even when the manifest renames the import.
    // Check every declaration separately, including inactive target predicates.
    for id in &meta.workspace_members {
        let p = by_id[id];
        let Some(rule) = policy.get(&p.name) else {
            continue;
        };
        let mut used = BTreeSet::new();
        for d in &p.dependencies {
            if d.kind.as_deref() == Some("dev") || (d.path.is_none() && !members.contains(&d.name))
            {
                continue;
            }
            let kind = match d.kind.as_deref() {
                Some("build") if d.optional => "optional_build",
                Some("build") => "build",
                None if d.optional => "optional",
                None => "normal",
                Some(other) => other,
            };
            if !rule.edges().any(|edge| edge == (kind, &d.name)) {
                errors.push(format!(
                    "{} -> {}: forbidden {kind} dependency (target {}, optional {})",
                    p.name,
                    d.name,
                    d.target.as_deref().unwrap_or("all"),
                    d.optional
                ));
            }
            used.insert((kind, &d.name));
        }
        for (kind, dep) in rule.edges() {
            if !used.contains(&(kind, dep)) {
                errors.push(format!("{} -> {dep}: stale {kind} permission", p.name));
            }
        }
    }
    // Check resolved paths too, including build dependencies and registry patches.
    let graph: BTreeMap<_, _> = meta
        .resolve
        .nodes
        .iter()
        .map(|n| (&n.id, &n.deps))
        .collect();
    for id in &meta.workspace_members {
        let name = &by_id[id].name;
        let source = policy.get(name).map(|r| r.layer);
        let isolated = source.is_some_and(Layer::client);
        let runtime = source.is_some_and(|l| l <= Layer::Desktop);
        let mut stack = vec![id];
        let mut visited = BTreeSet::new();
        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            let package = by_id[current];
            if package.source.is_none() && !meta.workspace_members.contains(current) {
                errors.push(format!(
                    "{name}: unclassified local dependency {}",
                    package.name
                ));
            }
            if current != id {
                let layer = policy.get(&package.name).map(|r| r.layer);
                let authority = matches!(package.name.as_str(), "exa-server" | "exa-local-server")
                    || matches!(layer, Some(Layer::Authority | Layer::Loopback));
                if layer == Some(Layer::TestSupport)
                    || (runtime && layer.is_some_and(|l| l > Layer::Desktop))
                    || (isolated && authority)
                {
                    errors.push(format!("{name}: production tree reaches {}", package.name));
                }
            }
            for edge in graph[current] {
                if edge
                    .dep_kinds
                    .iter()
                    .any(|k| k.kind.as_deref() != Some("dev"))
                {
                    stack.push(&edge.pkg);
                }
            }
        }
    }
    errors
}

// Before the split the controller used only the display portion of replay.
// Translate that specific historical edge, never the policy under review.
fn split_legacy_replay(base: &mut Policy) {
    const REPLAY: &str = "exa-render-replay";
    const DISPLAY: &str = "exa-terrain-display";
    if base.contains_key(DISPLAY)
        || !base.get(REPLAY).is_some_and(|r| {
            r.layer == Layer::Rules && r.normal == ["exa-protocol"] && r.edges().count() == 1
        })
    {
        return;
    }
    let Some(edge) = base
        .get_mut("exa-native-client")
        .filter(|r| r.layer == Layer::Controller)
        .and_then(|r| r.normal.iter_mut().find(|dep| *dep == REPLAY))
    else {
        return;
    };
    *edge = DISPLAY.into();
    let replay = base.get_mut(REPLAY).unwrap();
    let display = replay.clone();
    replay.layer = Layer::Replay;
    replay.normal.push(DISPLAY.into());
    base.insert(DISPLAY.into(), display);
}

fn base_policy(root: &Path, revision: &str) -> Result<Option<Policy>> {
    let git = |args: &[&str]| support::capture(Command::new("git").current_dir(root).args(args));
    let commit = git(&["merge-base", revision, "HEAD"])?;
    let commit = std::str::from_utf8(&commit)?.trim();
    if git(&[
        "ls-tree",
        "--name-only",
        commit,
        "--",
        "scripts/layers.json",
    ])?
    .is_empty()
    {
        eprintln!("No layer policy at {commit}; checking initial policy");
        return Ok(None);
    }
    let data = git(&["show", &format!("{commit}:scripts/layers.json")])?;
    let mut base = serde_json::from_slice(&data)?;
    split_legacy_replay(&mut base);
    Ok(Some(base))
}

fn main() -> Result {
    let root = support::workspace_root(env!("CARGO_MANIFEST_PATH"))?;
    let args: Vec<_> = env::args().skip(1).collect();
    let base = match args.as_slice() {
        [] => None,
        [flag, revision] if flag == "--base" => base_policy(&root, revision)?,
        _ => return Err("Usage: check_layers.rs [--base REVISION]".into()),
    };
    let policy: Policy = serde_json::from_slice(&std::fs::read(root.join("scripts/layers.json"))?)?;
    let data = support::capture(support::cargo(&root).args([
        "metadata",
        "--locked",
        "--format-version",
        "1",
        "--all-features",
    ]))?;
    let meta = serde_json::from_slice(&data)?;
    let errors = check(&meta, &policy, base.as_ref());
    if !errors.is_empty() {
        return Err(errors.join("\n").into());
    }
    println!(
        "Checked {} workspace packages and their production trees",
        policy.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> (Metadata, Policy) {
        let meta = serde_json::from_value(json!({
            "workspace_members": ["client", "server", "model"],
            "packages": [
                {"id":"client","name":"exa-client","dependencies":[
                    {"name":"exa-model","path":"model","optional":false},
                    {"name":"exa-server","kind":"dev","path":"server","optional":false}
                ]},
                {"id":"model","name":"exa-model","dependencies":[]},
                {"id":"server","name":"exa-server","dependencies":[]}
            ],
            "resolve":{"nodes":[
                {"id":"client","deps":[
                    {"pkg":"server","dep_kinds":[{"kind":"dev"}]},
                    {"pkg":"model","dep_kinds":[{"kind":null}]}
                ]},
                {"id":"model","deps":[]},{"id":"server","deps":[]}
            ]}
        }))
        .unwrap();
        let policy = serde_json::from_value(json!({
            "exa-client":{"layer":"Session","normal":["exa-model"]},
            "exa-server":{"layer":"Authority"},
            "exa-model":{"layer":"Domain"}
        }))
        .unwrap();
        (meta, policy)
    }

    #[test]
    fn production_and_dev_are_independent() {
        let (meta, policy) = fixture();
        assert!(check(&meta, &policy, Some(&policy)).is_empty());
    }

    #[test]
    fn renamed_build_optional_and_foreign_targets_cannot_hide_crossings() {
        for (kind, optional) in [
            (None, false),
            (None, true),
            (Some("build"), false),
            (Some("build"), true),
        ] {
            let (mut meta, policy) = fixture();
            meta.packages[0].dependencies.push(
                serde_json::from_value(json!({
                    "name":"exa-server","rename":"alias","path":"server","target":"cfg(windows)",
                    "kind":kind,"optional":optional
                }))
                .unwrap(),
            );
            let errors = check(&meta, &policy, None);
            assert!(
                errors
                    .iter()
                    .any(|e| e.contains("exa-client -> exa-server") && e.contains("cfg(windows)"))
            );
        }
    }

    #[test]
    fn optional_permission_cannot_cover_a_mandatory_declaration() {
        let (mut meta, mut policy) = fixture();
        let rule = policy.get_mut("exa-client").unwrap();
        rule.optional = std::mem::take(&mut rule.normal);
        meta.packages[0].dependencies[0].optional = true;
        assert!(check(&meta, &policy, None).is_empty());
        meta.packages[0].dependencies[0].optional = false;
        assert!(
            check(&meta, &policy, None)
                .iter()
                .any(|e| e.contains("forbidden normal"))
        );
    }

    #[test]
    fn platform_build_permissions_do_not_cover_mandatory_or_runtime_edges() {
        let (mut meta, mut policy) = fixture();
        let rule = policy.get_mut("exa-client").unwrap();
        rule.optional_build = std::mem::take(&mut rule.normal);
        let dep = &mut meta.packages[0].dependencies[0];
        dep.kind = Some("build".into());
        dep.target = Some("cfg(unix)".into());
        dep.optional = true;
        assert!(check(&meta, &policy, None).is_empty());
        meta.packages[0].dependencies[0].optional = false;
        assert!(
            check(&meta, &policy, None)
                .join("\n")
                .contains("forbidden build")
        );
        meta.packages[0].dependencies[0].kind = None;
        assert!(
            check(&meta, &policy, None)
                .join("\n")
                .contains("forbidden normal")
        );
    }

    #[test]
    fn base_rejects_widening_even_if_the_new_edge_is_used_and_points_down() {
        let (meta, policy) = fixture();
        let (_, mut base) = fixture();
        let old = base.get_mut("exa-client").unwrap();
        old.optional = std::mem::take(&mut old.normal);
        assert_eq!(
            check(&meta, &policy, Some(&base)),
            ["exa-client -> exa-model: new normal permission since base"]
        );
    }

    #[test]
    fn reject_missing_stale_or_expanded_permissions() {
        let (meta, mut policy) = fixture();
        let (_, base) = fixture();
        policy
            .get_mut("exa-client")
            .unwrap()
            .build
            .push("exa-server".into());
        policy.remove("exa-model");
        let errors = check(&meta, &policy, Some(&base)).join("\n");
        for problem in [
            "missing layer",
            "stale build",
            "new build permission",
            "non-lower",
        ] {
            assert!(errors.contains(problem), "{errors}");
        }
        assert!(
            serde_json::from_str::<Rule>(r#"{"layer":"Domain","exceptions":["exa-server"]}"#)
                .is_err()
        );
    }

    #[test]
    fn indirect_production_path_overrides_dev_only_direct_edge() {
        let (mut meta, policy) = fixture();
        meta.resolve.nodes[1].deps.push(Edge {
            pkg: "server".into(),
            dep_kinds: vec![
                Kind {
                    kind: Some("dev".into()),
                },
                Kind {
                    kind: Some("build".into()),
                },
            ],
        });
        assert!(
            check(&meta, &policy, None)
                .iter()
                .any(|e| e.contains("exa-client: production tree reaches exa-server"))
        );
    }

    #[test]
    fn new_client_and_authority_packages_inherit_layer_isolation() {
        let (mut meta, mut policy) = fixture();
        for (index, name) in [(0, "exa-viewer"), (2, "exa-world")] {
            let old = std::mem::replace(&mut meta.packages[index].name, name.into());
            let rule = policy.remove(&old).unwrap();
            policy.insert(name.into(), rule);
        }
        meta.packages[0].dependencies[1].name = "exa-world".into();
        let rule = policy.get_mut("exa-viewer").unwrap();
        rule.layer = Layer::View;
        rule.normal.push("exa-world".into());
        meta.packages[0].dependencies[1].kind = None;
        meta.resolve.nodes[0].deps[0].dep_kinds[0].kind = None;
        assert_eq!(
            check(&meta, &policy, None),
            ["exa-viewer: production tree reaches exa-world"]
        );
    }

    #[test]
    fn fixtures_cannot_leak_through_transitive_build_dependencies() {
        let (mut meta, mut policy) = fixture();
        let mut rule = policy.remove("exa-server").unwrap();
        rule.layer = Layer::TestSupport;
        policy.insert("exa-fixture".into(), rule);
        meta.packages[2].name = "exa-fixture".into();
        meta.packages[0].dependencies[1].name = "exa-fixture".into();
        assert!(check(&meta, &policy, None).is_empty());
        meta.resolve.nodes[1].deps.push(Edge {
            pkg: "server".into(),
            dep_kinds: vec![Kind {
                kind: Some("build".into()),
            }],
        });
        for layer in [
            Layer::TestSupport,
            Layer::Replay,
            Layer::Capture,
            Layer::Scene,
            Layer::Comparison,
        ] {
            policy.get_mut("exa-fixture").unwrap().layer = layer;
            assert_eq!(
                check(&meta, &policy, None),
                [
                    "exa-client: production tree reaches exa-fixture",
                    "exa-model: production tree reaches exa-fixture",
                ]
            );
        }
    }
}
