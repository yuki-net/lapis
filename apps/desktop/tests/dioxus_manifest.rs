//! dx（Hot Reload）が読む `Dioxus.toml` のアイコンが解決できることを保証する。
//!
//! 表示名の一致は `protocol/types/src/app_identity.rs` の
//! `dioxus_manifest_uses_the_desktop_display_name` が正本として検証する。
//! 同じ assert をここへ置くと、片方だけ直したときに drift する。

const MANIFEST: &str = include_str!("../Dioxus.toml");

#[test]
fn dioxus_manifest_icons_resolve_from_the_crate_directory() {
    let line = MANIFEST
        .lines()
        .find(|line| line.trim_start().starts_with("icon = ["))
        .expect("Dioxus.toml に bundle.icon がありません");
    let icons: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
    assert!(!icons.is_empty(), "Dioxus.toml の bundle.icon が空です");

    // dx はアイコンを crate ディレクトリ、次にワークスペースルートの順で解決する。
    let crate_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for icon in icons {
        let path = crate_dir.join(icon);
        assert!(
            path.is_file(),
            "Dioxus.toml のアイコンを crate ディレクトリから解決できません: {}",
            path.display()
        );
    }
}
