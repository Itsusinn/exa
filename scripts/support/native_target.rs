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

#[cfg(test)]
mod tests {
    use super::*;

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
