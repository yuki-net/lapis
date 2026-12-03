use std::path::Path;
use std::path::PathBuf;

use host_app::BackendClient;

use super::Error;

pub(super) fn default_state_directory() -> Result<PathBuf, Error> {
    let legacy = app_persistence::user_data_directory();
    // install layout があれば、data は世代 directory に置く。軸A は同じ世代を
    // 使い続け、軸B だけが並置した新しい世代へ切り替える（docs/specs/release.md）。
    if let Some(layout) = crate::install::InstallLayout::detect() {
        layout.record();
        let data = layout.data_directory();
        std::fs::create_dir_all(&data)?;
        // 初回だけ従来の保存先から引き継ぐ。breaking 更新で用意した新しい世代は、
        // 旧保存先へフォールバックさせない（世代分離を保つ）。
        if layout.is_first_generation() {
            return select_state_directory(&data, &legacy);
        }
        return Ok(data);
    }
    let preferred = BackendClient::user_directory()?;
    select_state_directory(&preferred, &legacy)
}

pub(super) fn select_state_directory(preferred: &Path, legacy: &Path) -> Result<PathBuf, Error> {
    const FILES: [&str; 4] = [
        "session-v1.txt",
        "conversations-v1.json",
        "settings-v1.json",
        "settings.json",
    ];
    let has_state = |directory: &Path| -> Result<bool, std::io::Error> {
        for name in FILES {
            if directory.join(name).try_exists()? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if preferred != legacy && has_state(legacy)? {
        if has_state(preferred)? {
            // 両方に状態がある場合、別のdraftや会話を自動的に混ぜない。
            eprintln!(
                "旧保存先にも状態があります: {}。必要なら --state-directory で指定してください。現在の保存先: {}",
                legacy.display(),
                preferred.display()
            );
        } else {
            // 一式を元の場所で読むことで、部分移行や上書きを避ける。
            eprintln!(
                "既存のdraft・会話・設定を旧保存先から復元します: {}",
                legacy.display()
            );
            return Ok(legacy.to_owned());
        }
    }
    Ok(preferred.to_owned())
}
