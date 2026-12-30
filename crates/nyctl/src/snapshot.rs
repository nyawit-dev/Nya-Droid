//! Named device snapshots: copy the whole instance directory aside and
//! restore it later (plan stage 3). Snapshots live next to the instance
//! under `snapshots/<name>/` so they survive restarts and can be exported
//! by copying the folder.

use std::path::{Path, PathBuf};

fn snapshots_root(instance_dir: &Path) -> PathBuf {
    instance_dir
        .parent()
        .unwrap_or(instance_dir)
        .join("snapshots")
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        || name.starts_with('.')
    {
        return Err(format!("invalid snapshot name: {name}"));
    }
    Ok(())
}

fn copy_tree(src: &Path, dst: &Path) -> Result<u64, String> {
    let mut files = 0u64;
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let entries = std::fs::read_dir(src).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            files += copy_tree(&from, &to)?;
        } else if kind.is_file() {
            std::fs::copy(&from, &to).map_err(|e| e.to_string())?;
            files += 1;
        }
    }
    Ok(files)
}

/// Save a named snapshot of `instance_dir`. Returns the snapshot path and
/// the number of files copied. An existing snapshot of the same name is
/// replaced.
pub fn save(instance_dir: &Path, name: &str) -> Result<(PathBuf, u64), String> {
    validate_name(name)?;
    if !instance_dir.is_dir() {
        return Err(format!(
            "instance dir not found: {}",
            instance_dir.display()
        ));
    }
    let dst = snapshots_root(instance_dir).join(name);
    if dst.exists() {
        std::fs::remove_dir_all(&dst).map_err(|e| e.to_string())?;
    }
    let files = copy_tree(instance_dir, &dst)?;
    Ok((dst, files))
}

/// Names of saved snapshots, sorted.
pub fn list(instance_dir: &Path) -> Vec<String> {
    let root = snapshots_root(instance_dir);
    let mut names: Vec<String> = std::fs::read_dir(&root)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Restore a named snapshot over `instance_dir`, replacing its contents.
pub fn restore(instance_dir: &Path, name: &str) -> Result<u64, String> {
    validate_name(name)?;
    let src = snapshots_root(instance_dir).join(name);
    if !src.is_dir() {
        return Err(format!("snapshot not found: {name}"));
    }
    if instance_dir.exists() {
        std::fs::remove_dir_all(instance_dir).map_err(|e| e.to_string())?;
    }
    copy_tree(&src, instance_dir)
}

/// Delete a named snapshot.
pub fn delete(instance_dir: &Path, name: &str) -> Result<(), String> {
    validate_name(name)?;
    let dst = snapshots_root(instance_dir).join(name);
    if !dst.is_dir() {
        return Err(format!("snapshot not found: {name}"));
    }
    std::fs::remove_dir_all(&dst).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_instance(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nyawit-snapshot-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("default")).unwrap();
        dir.join("default")
    }

    #[test]
    fn save_list_restore_delete_round_trip() {
        let instance = temp_instance("roundtrip");
        std::fs::write(instance.join("state.conf"), "battery=50").unwrap();
        std::fs::create_dir_all(instance.join("apps")).unwrap();
        std::fs::write(instance.join("apps/a.apk"), b"apk").unwrap();

        let (_, files) = save(&instance, "before-test").unwrap();
        assert_eq!(files, 2);
        assert_eq!(list(&instance), vec!["before-test".to_owned()]);

        std::fs::write(instance.join("state.conf"), "battery=1").unwrap();
        std::fs::write(instance.join("extra.txt"), "junk").unwrap();
        restore(&instance, "before-test").unwrap();
        assert_eq!(
            std::fs::read_to_string(instance.join("state.conf")).unwrap(),
            "battery=50"
        );
        assert!(!instance.join("extra.txt").exists());
        assert!(instance.join("apps/a.apk").exists());

        delete(&instance, "before-test").unwrap();
        assert!(list(&instance).is_empty());
        let _ = std::fs::remove_dir_all(instance.parent().unwrap());
    }

    #[test]
    fn rejects_unsafe_names() {
        let instance = temp_instance("names");
        for bad in ["", "../escape", "a/b", ".hidden", "with space"] {
            assert!(save(&instance, bad).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(instance.parent().unwrap());
    }
}
