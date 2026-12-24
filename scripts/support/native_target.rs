//! Keep build products and package evidence in separate locations within this tree.
use std::path::{Component, Path};

pub fn local_build_dir(root: &Path, target: &Path) -> bool {
    let Ok(relative) = target.strip_prefix(root.join("target")) else {
        return false;
    };
    relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
        && !relative.components().next().is_some_and(|part| {
            let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
            matches!(name.as_str(), "native-package" | "native-package-gnu")
                || name.starts_with("r10-native-")
        })
}

/// The manifest does not include its own digest. Only these paths can be read during review.
pub const MEMBERS: [&str; 8] = [
    "exa.exe",
    "exa-server.exe",
    "README.md",
    "licenses/textures.md",
    "licenses/texture-sources.json",
    "licenses/LICENSE-IChemE",
    "licenses/cargo-notices.txt",
    "BUILD-INFO.txt",
];

pub fn manifest(text: &str) -> Option<std::collections::BTreeMap<&str, &str>> {
    let mut rows = std::collections::BTreeMap::new();
    for line in text.lines() {
        let (hash, path) = line.split_once("  ")?;
        if !MEMBERS.contains(&path)
            || hash.len() != 64
            || !hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || rows.insert(path, hash).is_some()
        {
            return None;
        }
    }
    (rows.len() == MEMBERS.len()).then_some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_the_complete_package_including_notices() {
        let text = MEMBERS
            .map(|name| format!("{}  {name}\n", "a".repeat(64)))
            .concat();
        assert_eq!(manifest(&text).unwrap().len(), 8);
        for invalid in [
            text.repeat(2),
            text.replacen("aa", "GG", 1),
            text.replacen("  ", " ", 1),
            text.replace("licenses/cargo-notices.txt", "../outside.txt"),
            text.lines()
                .filter(|s| !s.ends_with("cargo-notices.txt"))
                .collect::<Vec<_>>()
                .join("\n"),
        ] {
            assert!(manifest(&invalid).is_none());
        }
    }

    #[test]
    fn keep_builds_local_and_separate_from_reports() {
        let root = Path::new("repo");
        for dir in ["target", "target/cargo", "target/isolated/build"] {
            assert!(local_build_dir(root, &root.join(dir)));
        }
        for dir in [
            "another/target",
            "target/../elsewhere",
            "target/inside/../../outside",
            "target/native-package/debug",
            "target/Native-Package-GNU/release",
            "target/R10-native-case",
        ] {
            assert!(!local_build_dir(root, &root.join(dir)));
        }
    }
}
