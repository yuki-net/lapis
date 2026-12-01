//! dx（Hot Reload）が読む `Dioxus.toml` の表示名とアイコンが解決できることを保証する。

const MANIFEST: &str = include_str!("../Dioxus.toml");

#[test]
fn dioxus_manifest_uses_the_desktop_display_name() {
    assert!(
        MANIFEST
            .lines()
            .any(|line| line.trim() == "name = \"Lapis\""),
        "Dioxus.toml の application.name が Desktop の表示名と一致しない"
    );
    assert!(
        MANIFEST
            .lines()
            .any(|line| line.trim() == "short_description = \"Lapis\""),
        "Dioxus.toml の bundle.short_description が Desktop の表示名と一致しない"
    );
}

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
