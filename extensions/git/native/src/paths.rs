//! Client から届く相対 path の構文検査と、filesystem 上の内包確認。

use std::path::{Component, Path, PathBuf};

/// Client から届く相対 path を検証する。絶対 path・drive prefix・`..`・`\` 区切りを拒否する。
pub(crate) fn relative(text: &str) -> Result<PathBuf, String> {
    if text.is_empty() || text.contains('\\') || has_drive_prefix(text) {
        return Err("path must be relative".to_owned());
    }
    let path = Path::new(text);
    if path.is_absolute() {
        return Err("path must be relative".to_owned());
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err("path is outside the workspace".to_owned());
        }
    }
    Ok(path.to_owned())
}

/// Windows の drive prefix（`C:`）だけを拒否する。POSIX の `:` 入りファイル名は許可する。
fn has_drive_prefix(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// path の構文を検証し、既存の ancestor を canonicalize して root 配下を確認する。
///
/// 対象が存在すれば symlink を含めて解決し、存在しなければ最も近い既存の祖先を
/// 解決する。戻り値は root からの相対 path。
pub(crate) fn require_path_within(root: &Path, text: &str) -> Result<PathBuf, String> {
    let relative = relative(text)?;
    let root = root
        .canonicalize()
        .map_err(|_| "directory is outside the workspace".to_owned())?;
    let candidate = root.join(&relative);
    let mut probe = candidate.as_path();
    loop {
        match probe.canonicalize() {
            Ok(canonical) => {
                if !canonical.starts_with(&root) {
                    return Err("path is outside the workspace".to_owned());
                }
                return Ok(relative);
            }
            Err(_) => {
                probe = probe
                    .parent()
                    .ok_or_else(|| "path is outside the workspace".to_owned())?;
            }
        }
    }
}

/// directory が Workspace root の中にあることを解決後に確認する。
pub(crate) fn require_within(root: &Path, directory: &Path) -> Result<(), String> {
    let root = root
        .canonicalize()
        .map_err(|_| "directory is outside the workspace".to_owned())?;
    let directory = directory
        .canonicalize()
        .map_err(|_| "directory is outside the workspace".to_owned())?;
    if !directory.starts_with(&root) {
        return Err("directory is outside the workspace".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_only_reject_escaping_forms() {
        assert!(relative("notes:draft.txt").is_ok());
        assert!(relative("sub/notes:draft.txt").is_ok());
        assert!(relative("C:/outside").is_err());
        assert!(relative("../outside").is_err());
        assert!(relative("sub/../outside").is_err());
        assert!(relative("sub\\child").is_err());
    }

    #[test]
    fn paths_are_confined_after_resolving_symlinks() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("root");
        let outside = directory.path().join("outside");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("note.txt"), "note").unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();

        assert!(require_path_within(&root, "note.txt").is_ok());
        assert!(require_path_within(&root, "sub/child.txt").is_ok());
        assert!(require_path_within(&root, "deleted.txt").is_ok());
        // 親ディレクトリごと削除された tracked file も、既存 ancestor（root）へ
        // 解決して内包を確認する。
        std::fs::create_dir_all(root.join("gone")).unwrap();
        std::fs::write(root.join("gone/child.txt"), "base").unwrap();
        std::fs::remove_dir_all(root.join("gone")).unwrap();
        assert!(require_path_within(&root, "gone/child.txt").is_ok());
        assert!(require_path_within(&root, "../outside/secret.txt").is_err());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
            assert!(require_path_within(&root, "escape/secret.txt").is_err());
        }

        #[cfg(windows)]
        {
            // junction は管理者権限なしで作れる。作れない環境を黙って飛ばすと、
            // symlink 経由の逸脱検査が CI で効かなくなる。
            let junction = root.join("escape");
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&junction)
                .arg(&outside)
                .status()
                .expect("junction を作るために cmd を起動できる");
            assert!(
                status.success(),
                "junction を作れない環境では symlink 経由の逸脱を検査できない"
            );
            assert!(require_path_within(&root, "escape/secret.txt").is_err());
        }
    }
}
