use std::path::Path;

use ext_git_contract::{GitError, GitErrorKind};

use crate::support::{git_bytes_allow_exit_code, git_text};

pub(super) fn invalid(message: impl Into<String>) -> GitError {
    GitError::new(GitErrorKind::Conflict, message)
}

pub(super) fn name(value: &str) -> Result<&str, GitError> {
    if value.is_empty()
        || value.len() > 255
        || value.starts_with('-')
        || value.contains(['\0', '\r', '\n'])
    {
        return Err(invalid("Branch名が不正です"));
    }
    Ok(value)
}

pub(super) fn relative(value: &str) -> Result<&str, GitError> {
    if value.is_empty()
        || value.contains('\0')
        || Path::new(value)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(invalid("Repository内の相対pathを指定してください"));
    }
    Ok(value)
}

pub(super) fn diff(repository: &Path, path: &str, staged: bool) -> Result<String, GitError> {
    let path = relative(path)?;
    if !staged && git_text(repository, &["ls-files", "--error-unmatch", "--", path]).is_err() {
        return Ok(String::from_utf8_lossy(&git_bytes_allow_exit_code(
            repository,
            &[
                "diff",
                "--no-index",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--binary",
                "--",
                "/dev/null",
                path,
            ],
            1,
        )?)
        .into_owned());
    }
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--binary",
    ];
    if staged {
        args.push("--cached");
    }
    args.extend(["--", path]);
    git_text(repository, &args)
}

pub(super) fn stash(
    repository: &Path,
    operation: &str,
    index: u32,
    expected_oid: &str,
) -> Result<String, GitError> {
    let reference = format!("stash@{{{index}}}");
    let oid = git_text(repository, &["rev-parse", "--verify", &reference])?;
    if expected_oid.is_empty() || oid.trim() != expected_oid {
        return Err(invalid(
            "Stash一覧が変わりました。更新して選び直してください",
        ));
    }
    let target = if operation == "apply" {
        // applyは検証済みOIDを使い、stash@{n}の再解決による取り違えを防ぐ。
        oid.trim()
    } else {
        // pop/dropはstash@{n}が必要なため、検証直後に外部変更される競合窓が残る。
        reference.as_str()
    };
    git_text(repository, &["stash", operation, target])
}

pub(super) const GIT_OUTPUT_LIMIT: usize = 1024 * 1024;
pub(super) const GIT_OUTPUT_OMISSION: &str =
    "\n…（出力が1MiBを超えたため省略しました。操作は完了しています）";

pub(super) fn limit_git_output(mutation: bool, text: String) -> Result<String, GitError> {
    if text.len() <= GIT_OUTPUT_LIMIT {
        return Ok(text);
    }
    if !mutation {
        return Err(invalid(
            "表示結果が1MiBを超えています。TerminalのGit CLIで確認してください",
        ));
    }
    let mut end = GIT_OUTPUT_LIMIT.saturating_sub(GIT_OUTPUT_OMISSION.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut output = text[..end].to_owned();
    output.push_str(GIT_OUTPUT_OMISSION);
    Ok(output)
}
