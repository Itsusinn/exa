#!/usr/bin/env -S cargo +nightly -Zscript
---cargo
[package]
edition = "2024"
[dependencies]
cargo_metadata = "0.23"
clap = { version = "4.6", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
---
mod support;

use cargo_metadata::{DependencyKind, Metadata};
use clap::Parser;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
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

#[derive(Deserialize)]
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
        .map(|id| by_id[id].name.as_str())
        .collect();
    for name in &members {
        if !policy.contains_key(*name) {
            errors.push(format!("{name}: missing layer"));
        }
    }
    for (name, rule) in policy {
        if !members.contains(name.as_str()) {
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
        let Some(rule) = policy.get(p.name.as_str()) else {
            continue;
        };
        let mut used = BTreeSet::new();
        for d in &p.dependencies {
            if d.kind == DependencyKind::Development
                || (d.path.is_none() && !members.contains(d.name.as_str()))
            {
                continue;
            }
            let kind = match d.kind {
                DependencyKind::Build if d.optional => "optional_build",
                DependencyKind::Build => "build",
                DependencyKind::Normal if d.optional => "optional",
                DependencyKind::Normal => "normal",
                _ => "unknown",
            };
            if !rule.edges().any(|edge| edge == (kind, &d.name)) {
                errors.push(format!(
                    "{} -> {}: forbidden {kind} dependency (target {}, optional {})",
                    p.name,
                    d.name,
                    d.target
                        .as_ref()
                        .map_or_else(|| "all".into(), ToString::to_string),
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
    let Some(resolve) = &meta.resolve else {
        errors.push("cargo metadata omitted the dependency graph".into());
        return errors;
    };
    let graph: BTreeMap<_, _> = resolve.nodes.iter().map(|n| (&n.id, &n.deps)).collect();
    for id in &meta.workspace_members {
        let name = by_id[id].name.as_str();
        let source = policy.get(name).map(|r| r.layer);
        let isolated = source.is_some_and(Layer::client);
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
                let layer = policy.get(package.name.as_str()).map(|r| r.layer);
                let authority = matches!(package.name.as_str(), "exa-server" | "exa-local-server")
                    || matches!(layer, Some(Layer::Authority | Layer::Loopback));
                if layer == Some(Layer::TestSupport) || (isolated && authority) {
                    errors.push(format!("{name}: production tree reaches {}", package.name));
                }
            }
            for edge in graph[current] {
                if edge
                    .dep_kinds
                    .iter()
                    .any(|k| k.kind != DependencyKind::Development)
                {
                    stack.push(&edge.pkg);
                }
            }
        }
    }
    errors
}

fn base_policy(root: &Path, revision: &str, policy: &Policy) -> Result<Option<Policy>> {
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
    Ok(Some(parse_base(&data, policy)?))
}

fn parse_base(data: &[u8], policy: &Policy) -> Result<Policy> {
    // Dropped packages may use layers that no longer exist. Parse every surviving rule strictly.
    let mut previous: BTreeMap<String, serde_json::Value> = serde_json::from_slice(data)?;
    // Keep both ends of each permission comparable across the workspace rename.
    let mut renamed = BTreeMap::new();
    for (old, new) in [
        ("exa-catalog", "exa-item-catalog"),
        ("exa-process", "exa-industry"),
        ("exa-client-core", "exa-client-state"),
        ("exa-client", "exa-client-session"),
        ("exa-native-client", "exa-client-runtime"),
        ("exa-native-renderer", "exa-renderer"),
        ("exa-native-ui", "exa-ui"),
    ] {
        if policy.contains_key(new)
            && !policy.contains_key(old)
            && !previous.contains_key(new)
            && let Some(rule) = previous.remove(old)
        {
            previous.insert(new.into(), rule);
            renamed.insert(old, new);
        }
    }
    let mut base = Policy::new();
    for name in policy.keys() {
        if let Some(rule) = previous.remove(name) {
            let mut rule: Rule = serde_json::from_value(rule)?;
            for dep in [
                &mut rule.normal,
                &mut rule.optional,
                &mut rule.build,
                &mut rule.optional_build,
            ]
            .into_iter()
            .flatten()
            {
                if let Some(&new) = renamed.get(dep.as_str()) {
                    *dep = new.into();
                }
            }
            base.insert(name.clone(), rule);
        }
    }
    Ok(base)
}

#[derive(Parser)]
#[command(name = "check_layers.rs")]
struct Args {
    /// Compare layer permissions with the merge base of HEAD and REVISION.
    #[arg(long, value_name = "REVISION")]
    base: Option<String>,
}

fn main() -> Result {
    let args = Args::parse();
    let root = support::workspace_root(env!("CARGO_MANIFEST_PATH"))?;
    let policy: Policy = serde_json::from_slice(&std::fs::read(root.join("scripts/layers.json"))?)?;
    let base = match args.base {
        Some(revision) => base_policy(&root, &revision, &policy)?,
        None => None,
    };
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
        let package = |id: &str, name: &str| {
            json!({
                "id":id,"name":name,"version":"0.1.0","manifest_path":"Cargo.toml",
                "features":{},"targets":[],"dependencies":[]
            })
        };
        let mut client = package("client", "exa-client-session");
        client["dependencies"] = json!([
            {"name":"exa-model","path":"model","kind":null,"optional":false,
             "req":"*","features":[],"uses_default_features":true},
            {"name":"exa-server","path":"server","kind":"dev","optional":false,
             "req":"*","features":[],"uses_default_features":true}
        ]);
        let meta = serde_json::from_value(json!({
            "version":1,"workspace_root":".","target_directory":"target",
            "workspace_members": ["client", "server", "model"],
            "packages": [client, package("model","exa-model"), package("server","exa-server")],
            "resolve":{"nodes":[
                {"id":"client","dependencies":["server","model"],"deps":[
                    {"name":"exa_server","pkg":"server","dep_kinds":[{"kind":"dev"}]},
                    {"name":"exa_model","pkg":"model","dep_kinds":[{"kind":null}]}
                ]},
                {"id":"model","dependencies":[]},{"id":"server","dependencies":[]}
            ]}
        }))
        .unwrap();
        let policy = serde_json::from_value(json!({
            "exa-client-session":{"layer":"Session","normal":["exa-model"]},
            "exa-server":{"layer":"Authority"},
            "exa-model":{"layer":"Domain"}
        }))
        .unwrap();
        (meta, policy)
    }

    #[test]
    fn production_and_dev_are_independent() {
        let (mut meta, policy) = fixture();
        assert!(check(&meta, &policy, Some(&policy)).is_empty());
        meta.resolve = None;
        assert_eq!(
            check(&meta, &policy, None),
            ["cargo metadata omitted the dependency graph"]
        );
    }

    #[test]
    fn renamed_packages_retain_their_layer_and_permission_kinds() {
        let policy = serde_json::from_value(json!({
            "exa-desktop": {"layer":"Desktop", "optional":["exa-ui"]},
            "exa-ui": {"layer":"View", "normal":["exa-client-runtime"]},
            "exa-client-runtime": {"layer":"Controller"}
        }))
        .unwrap();
        let base = parse_base(
            br#"{
                "exa-desktop": {"layer":"Desktop", "optional":["exa-native-ui"]},
                "exa-native-ui": {"layer":"View", "normal":["exa-native-client"]},
                "exa-native-client": {"layer":"Controller"}
            }"#,
            &policy,
        )
        .unwrap();
        assert_eq!(base["exa-desktop"].optional, ["exa-ui"]);
        assert_eq!(base["exa-ui"].normal, ["exa-client-runtime"]);
        assert_eq!(base["exa-client-runtime"].layer, Layer::Controller);
    }

    #[test]
    fn renamed_build_optional_and_foreign_targets_cannot_hide_crossings() {
        for (kind, optional) in [
            (DependencyKind::Normal, false),
            (DependencyKind::Normal, true),
            (DependencyKind::Build, false),
            (DependencyKind::Build, true),
        ] {
            let (mut meta, policy) = fixture();
            let mut dep = meta.packages[0].dependencies[1].clone();
            dep.kind = kind;
            dep.optional = optional;
            dep.rename = Some("alias".into());
            dep.target = Some("cfg(windows)".parse().unwrap());
            meta.packages[0].dependencies.push(dep);
            let errors = check(&meta, &policy, None);
            assert!(
                errors
                    .iter()
                    .any(|e| e.contains("exa-client-session -> exa-server")
                        && e.contains("cfg(windows)"))
            );
        }
    }

    #[test]
    fn optional_permission_cannot_cover_a_mandatory_declaration() {
        let (mut meta, mut policy) = fixture();
        let rule = policy.get_mut("exa-client-session").unwrap();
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
        let rule = policy.get_mut("exa-client-session").unwrap();
        rule.optional_build = std::mem::take(&mut rule.normal);
        let dep = &mut meta.packages[0].dependencies[0];
        dep.kind = DependencyKind::Build;
        dep.target = Some("cfg(unix)".parse().unwrap());
        dep.optional = true;
        assert!(check(&meta, &policy, None).is_empty());
        meta.packages[0].dependencies[0].optional = false;
        assert!(
            check(&meta, &policy, None)
                .join("\n")
                .contains("forbidden build")
        );
        meta.packages[0].dependencies[0].kind = DependencyKind::Normal;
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
        let old = base.get_mut("exa-client-session").unwrap();
        old.optional = std::mem::take(&mut old.normal);
        assert_eq!(
            check(&meta, &policy, Some(&base)),
            ["exa-client-session -> exa-model: new normal permission since base"]
        );
    }

    #[test]
    fn reject_missing_stale_or_expanded_permissions() {
        let (meta, mut policy) = fixture();
        let (_, base) = fixture();
        policy
            .get_mut("exa-client-session")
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
        let nodes = &mut meta.resolve.as_mut().unwrap().nodes;
        let mut edge = nodes[0].deps[0].clone();
        edge.dep_kinds.push(edge.dep_kinds[0].clone());
        edge.dep_kinds[1].kind = DependencyKind::Build;
        nodes[1].deps.push(edge);
        assert!(
            check(&meta, &policy, None)
                .iter()
                .any(|e| e.contains("exa-client-session: production tree reaches exa-server"))
        );
    }

    #[test]
    fn new_client_and_authority_packages_inherit_layer_isolation() {
        let (mut meta, mut policy) = fixture();
        for (index, name) in [(0, "exa-viewer"), (2, "exa-world")] {
            let old = std::mem::replace(&mut meta.packages[index].name, name.parse().unwrap());
            let rule = policy.remove(old.as_str()).unwrap();
            policy.insert(name.into(), rule);
        }
        meta.packages[0].dependencies[1].name = "exa-world".into();
        let rule = policy.get_mut("exa-viewer").unwrap();
        rule.layer = Layer::View;
        rule.normal.push("exa-world".into());
        meta.packages[0].dependencies[1].kind = DependencyKind::Normal;
        meta.resolve.as_mut().unwrap().nodes[0].deps[0].dep_kinds[0].kind = DependencyKind::Normal;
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
        meta.packages[2].name = "exa-fixture".parse().unwrap();
        meta.packages[0].dependencies[1].name = "exa-fixture".into();
        assert!(check(&meta, &policy, None).is_empty());
        let nodes = &mut meta.resolve.as_mut().unwrap().nodes;
        let mut edge = nodes[0].deps[0].clone();
        edge.dep_kinds[0].kind = DependencyKind::Build;
        nodes[1].deps.push(edge);
        assert_eq!(
            check(&meta, &policy, None),
            [
                "exa-client-session: production tree reaches exa-fixture",
                "exa-model: production tree reaches exa-fixture",
            ]
        );
    }
}
