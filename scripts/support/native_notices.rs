//! Collect notices for Cargo artifacts used by either package build, including build tools.
use crate::{
    sha,
    support::{self, Result},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

fn artifacts(log: &[u8]) -> Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for line in log.split(|&b| b == b'\n').filter(|s| !s.is_empty()) {
        let row: Value = serde_json::from_slice(line)?;
        if row["reason"] == "compiler-artifact" {
            ids.insert(
                row["package_id"]
                    .as_str()
                    .ok_or("Missing package ID")?
                    .to_owned(),
            );
        }
    }
    if ids.is_empty() {
        return Err("Empty Cargo artifact list".into());
    }
    Ok(ids)
}

fn collect(folder: &Path) -> Result<BTreeSet<PathBuf>> {
    if !folder.metadata()?.is_dir() {
        return Err(format!("Invalid package directory: {}", folder.display()).into());
    }
    let mut paths = BTreeSet::new();
    // Cargo may resolve the package through a symlink, but skip links inside the package.
    for entry in walkdir::WalkDir::new(folder)
        .min_depth(1)
        .follow_root_links(true)
        .follow_links(false)
    {
        let entry = entry?;
        if entry.file_type().is_file() {
            let name = entry.file_name().to_string_lossy().to_ascii_uppercase();
            if [
                "LICENSE",
                "LICENCE",
                "NOTICE",
                "COPYING",
                "COPYRIGHT",
                "UNLICENSE",
                "AUTHORS",
            ]
            .iter()
            .any(|prefix| name.starts_with(prefix))
            {
                paths.insert(entry.into_path());
            }
        }
    }
    Ok(paths)
}

// Some archives declare a license but omit its text. Identify the source of each standard text.
fn standard(expression: &str) -> Result<(&'static str, &'static str)> {
    match expression {
        "BSL-1.0" => Ok(("error-code", "LICENSE")),
        "MIT" => Ok(("anyhow", "LICENSE-MIT")),
        "Apache-2.0" | "MIT OR Apache-2.0" | "Apache-2.0 OR MIT" => {
            Ok(("anyhow", "LICENSE-APACHE"))
        }
        _ => Err(format!("No notice text available for {expression}").into()),
    }
}

fn directory(row: &Value) -> Result<&Path> {
    let manifest = row["manifest_path"]
        .as_str()
        .ok_or("Missing manifest path")?;
    Path::new(manifest)
        .parent()
        .ok_or_else(|| "Invalid manifest path".into())
}

fn render(metadata: &Value, mut ids: BTreeSet<String>) -> Result<Vec<u8>> {
    let members = metadata["workspace_members"]
        .as_array()
        .ok_or("Missing workspace members")?;
    let mut packages = BTreeMap::new();
    for row in metadata["packages"]
        .as_array()
        .ok_or("Missing package list")?
    {
        let id = row["id"].as_str().ok_or("Missing metadata ID")?;
        if !ids.remove(id) || members.contains(&row["id"]) {
            continue;
        }
        if !row["source"]
            .as_str()
            .is_some_and(|s| s.starts_with("registry+"))
        {
            return Err(format!("Review external package source for {id}").into());
        }
        packages.insert(id, row);
    }
    if !ids.is_empty() || packages.is_empty() {
        return Err(format!("Incomplete package metadata: {ids:?}").into());
    }
    let mut index = format!(
        "exa third-party Cargo notices\nPackages: {}\nIncludes build dependencies and procedural macros.\nText references are SHA-256 of the original files.\n\n",
        packages.len()
    );
    let mut texts = BTreeMap::new();
    for (id, row) in &packages {
        let license = row["license"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("Missing license for {id}"))?;
        writeln!(index, "Package: {id}\nLicense: {license}")?;
        if let Some(source) = row["repository"].as_str() {
            writeln!(index, "Repository: {source}")?;
        }
        for author in row["authors"].as_array().into_iter().flatten() {
            writeln!(
                index,
                "Author: {}",
                author.as_str().ok_or("Invalid author")?
            )?;
        }
        let root = directory(row)?;
        let paths = collect(root)?;
        let mut append = |path: &Path, label: &str| -> Result {
            let content = fs::read_to_string(path)?;
            if content.trim().is_empty() {
                return Err(format!("Empty notice for {id}").into());
            }
            let hash = sha(content.as_bytes());
            writeln!(index, "{hash}  {label}")?;
            texts.insert(hash, content);
            Ok(())
        };
        if !paths.iter().any(|path| {
            path.parent() == Some(root)
                && !matches!(
                    path.file_name().unwrap().to_str(),
                    Some("AUTHORS" | "COPYRIGHT")
                )
        }) {
            let (name, file) = standard(license)?;
            let (provider_id, provider) = packages
                .iter()
                .find(|(_, p)| p["name"] == name)
                .ok_or("Standard text provider missing")?;
            let path = directory(provider)?.join(file);
            if !path.symlink_metadata()?.is_file() {
                return Err("Invalid standard license file".into());
            }
            append(&path, &format!("Standard text from {provider_id}/{file}"))?;
        }
        for path in paths {
            let relative = path
                .strip_prefix(root)?
                .to_str()
                .ok_or("Non-UTF8 notice path")?
                .replace('\\', "/");
            append(&path, &relative)?;
        }
        index.push('\n');
    }
    for (hash, text) in texts {
        writeln!(index, "--- {hash} ---\n{text}\n")?;
    }
    Ok(index.into_bytes())
}

pub fn build(root: &Path, records: &Path, platform: &str) -> Result<Vec<u8>> {
    let mut ids = artifacts(&fs::read(records.join("exa.jsonl"))?)?;
    ids.extend(artifacts(&fs::read(records.join("exa-server.jsonl"))?)?);
    let bytes = support::capture(support::cargo(root).args([
        "+stable",
        "metadata",
        "--offline",
        "--locked",
        "--format-version",
        "1",
        "--filter-platform",
        platform,
        "--features",
        "exa-desktop/desktop",
    ]))?;
    render(&serde_json::from_slice(&bytes)?, ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn match_only_observed_package_ids_and_require_metadata() -> Result {
        let entry = json!({"reason":"compiler-artifact","package_id":"test#lib@1"});
        let log = format!("{entry}\n{entry}\n{{\"reason\":\"build-finished\"}}");
        let ids = artifacts(log.as_bytes())?;
        assert_eq!(ids.len(), 1);
        assert!(artifacts(b"{}").is_err());
        assert!(artifacts(br#"{"reason":"compiler-artifact"}"#).is_err());
        assert!(render(&json!({"workspace_members":[],"packages":[]}), ids).is_err());
        assert!(standard("unknown").is_err());
        Ok(())
    }

    #[test]
    fn include_nested_notices_and_deduplicate_the_boost_text() -> Result {
        let root = support::workspace_root(env!("CARGO_MANIFEST_PATH"))?
            .join("target")
            .join(format!(
                "notice-test-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos()
            ));
        fs::create_dir_all(root.join("error-code/nested"))?;
        fs::create_dir(root.join("clipboard-win"))?;
        fs::write(root.join("error-code/LICENSE"), "Example standard text")?;
        fs::write(root.join("error-code/nested/NOTICE"), "Nested attribution")?;
        fs::write(root.join("error-code/private.txt"), "Unused input")?;
        assert!(collect(&root.join("error-code/private.txt")).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = root.join("linked");
            symlink("error-code", &link)?;
            symlink("private.txt", link.join("LICENSE-link"))?;
            symlink("nested", link.join("copy"))?;
            assert_eq!(
                collect(&link)?,
                BTreeSet::from([link.join("LICENSE"), link.join("nested/NOTICE")])
            );
        }
        let package = |name: &str| json!({"id":name,"source":"registry+test","name":name,"license":"BSL-1.0","manifest_path":root.join(name).join("Cargo.toml")});
        let meta = json!({"workspace_members":["exa"],"packages":[package("error-code"),package("clipboard-win"),package("unused"),package("exa")]});
        let ids = ["clipboard-win", "error-code", "exa"].map(String::from);
        let text = String::from_utf8(render(&meta, ids.clone().into())?)?;
        assert!(text.contains("Standard text from error-code/LICENSE"));
        assert_eq!(text.matches("Example standard text").count(), 1);
        assert!(text.contains("Nested attribution") && text.contains("nested/NOTICE"));
        assert!(!text.contains("Unused input") && !text.contains("Package: unused"));
        assert!(!text.contains("Package: exa") && !text.contains(&root.display().to_string()));
        fs::write(root.join("error-code/LICENSE"), "")?;
        assert!(render(&meta, ids.into()).is_err());
        Ok(())
    }
}
