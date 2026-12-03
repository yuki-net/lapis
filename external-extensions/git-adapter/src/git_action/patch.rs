use std::{io::Write, path::Path, process::Command, time::Duration};

use ext_git_contract::GitError;

use super::validate::invalid;
use crate::support::git_output;

pub(super) fn selected_hunk(patch: &str, index: usize) -> Result<String, GitError> {
    let lines = patch.split_inclusive('\n').collect::<Vec<_>>();
    let hunks = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| line.starts_with("@@ ").then_some(index))
        .collect::<Vec<_>>();
    let start = *hunks
        .get(index)
        .ok_or_else(|| invalid("部分Stageのhunkがありません"))?;
    let end = hunks.get(index + 1).copied().unwrap_or(lines.len());
    if lines[start..end]
        .iter()
        .any(|line| line.starts_with("diff --git "))
    {
        return Err(invalid("一つのファイルのhunkを選択してください"));
    }
    Ok(lines[..hunks[0]]
        .iter()
        .chain(&lines[start..end])
        .copied()
        .collect())
}

pub(super) fn apply_patch(repository: &Path, patch: String, reverse: bool) -> Result<(), GitError> {
    use std::io::{Seek, SeekFrom};
    let mut input = tempfile::tempfile().map_err(|error| invalid(error.to_string()))?;
    input
        .write_all(patch.as_bytes())
        .map_err(|error| invalid(error.to_string()))?;
    input
        .seek(SeekFrom::Start(0))
        .map_err(|error| invalid(error.to_string()))?;
    let mut command = Command::new("git");
    command.current_dir(repository).args([
        "-c",
        "credential.interactive=never",
        "apply",
        "--cached",
        "--whitespace=nowarn",
    ]);
    if reverse {
        command.arg("--reverse");
    }
    let output = git_output(command.stdin(input), Duration::from_secs(120))
        .map_err(|error| invalid(error.to_string()))?;
    if !output.status.success() {
        return Err(invalid(String::from_utf8_lossy(&output.stderr)));
    }
    Ok(())
}
