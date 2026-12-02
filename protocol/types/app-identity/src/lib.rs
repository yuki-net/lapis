//! アプリごとの表示名・実行ファイル名・package 名・保存先・クライアント名の定義元。
//!
//! ここに置くのはユーザーや配布物に現れるアプリの同一性だけである。拡張コントラクト ID、
//! 環境変数名、テーマ ID、プロトコル識別子などの内部スラッグは、アプリ名を変えても
//! 追従させない固定の識別子として各所有者が持つ。境界は
//! `docs/specs/app-identity.md` を正本とする。
//!
//! Desktop と Host は別アプリであり、現在値が同じでも別の定義として持つ。将来どちらか
//! だけを改名できるようにするため、定数を共有しない。

use std::path::{Path, PathBuf};

/// 配布物全体の製品名。Windows の各 exe の `ProductName` へ入れる。
///
/// 現在は Desktop の表示名と同じ値だが、Desktop だけを改名したときに Host / Launcher /
/// Web の `ProductName` が黙って追従しないよう独立した定数として持つ。一致はテストで
/// 検査するので、Desktop を改名するときは `PRODUCT_NAME` も変えるかを同じ PR で決める。
pub const PRODUCT_NAME: &str = "Snowfairy";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppIdentity {
    /// ユーザーに出すアプリ名。ウィンドウ・ページ・実行ファイルの説明に使う。
    pub display_name: &'static str,
    /// 拡張子を除いた実行ファイル名。Cargo の `[[bin]] name` と一致させる。
    pub binary_name: &'static str,
    /// Cargo package 名。
    pub package_name: &'static str,
    /// ユーザーごとのデータ領域に置く保存先ディレクトリ名。保存先を持たないアプリは `None`。
    pub data_directory: Option<&'static str>,
    /// Host の Hello で名乗るクライアント名。保存先や OIDC のクライアント ID ではない。
    /// Hello を送らないアプリは `None`。Web の OIDC クライアント ID は起動時に
    /// `LAPIS_WEB_OIDC_CLIENT_ID` で渡す。
    pub client_name: Option<&'static str>,
}

impl AppIdentity {
    /// 実行ファイル名。OS の拡張子を含む。
    pub fn executable_file_name(&self) -> String {
        format!("{}{}", self.binary_name, std::env::consts::EXE_SUFFIX)
    }

    /// `directory` にあるこのアプリの実行ファイル。
    pub fn executable_path(&self, directory: &Path) -> PathBuf {
        directory.join(self.executable_file_name())
    }

    /// `base` 配下の保存先ディレクトリ。保存先を持たないアプリは `None`。
    pub fn data_directory_path(&self, base: &Path) -> Option<PathBuf> {
        self.data_directory.map(|name| base.join(name))
    }

    /// 保存先ディレクトリ名。保存先を持たないアプリで呼ぶと panic する。
    pub fn data_directory_name(&self) -> &'static str {
        self.data_directory.expect("アプリは保存先を持つ")
    }

    /// Host の Hello で名乗るクライアント名。持たないアプリで呼ぶと panic する。
    pub fn hello_client_name(&self) -> &'static str {
        self.client_name.expect("アプリはクライアント名を持つ")
    }
}

/// Desktop。Host とは別のアプリとして定義する。
pub const DESKTOP: AppIdentity = AppIdentity {
    display_name: "Snowfairy",
    binary_name: "snowfairy",
    package_name: "snowfairy",
    data_directory: Some("Snowfairy"),
    client_name: Some("Desktop"),
};

/// Local / Remote で動く Host。Desktop とは別のアプリとして定義する。
///
/// Cargo package は役割名 `host` のまま。製品名を含まない内部 crate 名であり、
/// アプリの表示名・実行ファイル名とは独立している。
pub const HOST: AppIdentity = AppIdentity {
    display_name: "Snowfairy Host",
    binary_name: "snowfairy-host",
    package_name: "host",
    data_directory: Some("Snowfairy"),
    client_name: None,
};

/// staging 適用と本体起動だけを行う更新 launcher。
pub const LAUNCHER: AppIdentity = AppIdentity {
    display_name: "Snowfairy Launcher",
    binary_name: "snowfairy-launcher",
    package_name: "snowfairy-launcher",
    data_directory: Some(".snowfairy"),
    client_name: None,
};

/// Web のページサーバーとページ UI。
pub const WEB: AppIdentity = AppIdentity {
    display_name: "Snowfairy Web",
    binary_name: "snowfairy-web",
    package_name: "snowfairy-web",
    data_directory: None,
    client_name: Some("snowfairy-web"),
};

#[cfg(test)]
mod tests {
    use super::*;

    const APP_MANIFESTS: &[(AppIdentity, &str)] = &[
        (
            DESKTOP,
            include_str!("../../../../apps/desktop/app/Cargo.toml"),
        ),
        (HOST, include_str!("../../../../host/app/Cargo.toml")),
        (
            LAUNCHER,
            include_str!("../../../../apps/launcher/Cargo.toml"),
        ),
        (
            WEB,
            include_str!("../../../../host/transport/snowfairy-web/Cargo.toml"),
        ),
    ];

    #[test]
    fn app_names_are_stable_until_an_explicit_rename() {
        assert_eq!(DESKTOP.display_name, "Snowfairy");
        assert_eq!(DESKTOP.binary_name, "snowfairy");
        assert_eq!(DESKTOP.package_name, "snowfairy");
        assert_eq!(DESKTOP.data_directory, Some("Snowfairy"));
        assert_eq!(DESKTOP.client_name, Some("Desktop"));

        assert_eq!(HOST.display_name, "Snowfairy Host");
        assert_eq!(HOST.binary_name, "snowfairy-host");
        assert_eq!(HOST.package_name, "host");
        assert_eq!(HOST.data_directory, Some("Snowfairy"));
        assert_eq!(HOST.client_name, None);

        assert_eq!(LAUNCHER.display_name, "Snowfairy Launcher");
        assert_eq!(LAUNCHER.binary_name, "snowfairy-launcher");
        assert_eq!(LAUNCHER.package_name, "snowfairy-launcher");
        assert_eq!(LAUNCHER.data_directory, Some(".snowfairy"));
        assert_eq!(LAUNCHER.client_name, None);

        assert_eq!(WEB.display_name, "Snowfairy Web");
        assert_eq!(WEB.binary_name, "snowfairy-web");
        assert_eq!(WEB.package_name, "snowfairy-web");
        assert_eq!(WEB.data_directory, None);
        assert_eq!(WEB.client_name, Some("snowfairy-web"));
    }

    /// `section` の `name = "..."`。他の section の name を拾わない。
    fn section_name<'a>(manifest: &'a str, section: &str) -> Option<&'a str> {
        manifest
            .lines()
            .skip_while(|line| line.trim() != section)
            .skip(1)
            .take_while(|line| !line.trim().starts_with('['))
            .find_map(|line| line.trim().strip_prefix("name = \"")?.strip_suffix('"'))
    }

    /// `[[bin]]` section の name。`[package]` / `[lib]` の name を混ぜない。
    fn binary_names(manifest: &str) -> Vec<&str> {
        let mut names = Vec::new();
        let mut in_bin = false;
        for line in manifest.lines().map(str::trim) {
            if line.starts_with('[') {
                in_bin = line == "[[bin]]";
                continue;
            }
            if in_bin
                && let Some(name) = line.strip_prefix("name = \"")
                && let Some(name) = name.strip_suffix('"')
            {
                names.push(name);
            }
        }
        names
    }

    #[test]
    fn cargo_manifests_match_the_package_and_binary_names() {
        for (app, manifest) in APP_MANIFESTS {
            assert_eq!(
                section_name(manifest, "[package]"),
                Some(app.package_name),
                "{} の package 名が app-identity と一致しない",
                app.display_name
            );
            // `[[bin]]` が無ければ package 名が binary 名になる。package 名と同じ名前の
            // アプリでも、`[[bin]]` があればその name を必ず照合する。
            let binaries = binary_names(manifest);
            if binaries.is_empty() {
                assert_eq!(
                    app.binary_name, app.package_name,
                    "{} は [[bin]] を持たないため binary 名が package 名と一致しなければならない",
                    app.display_name
                );
            } else {
                assert!(
                    binaries.contains(&app.binary_name),
                    "{} の binary 名が app-identity と一致しない",
                    app.display_name
                );
            }
        }
    }

    #[test]
    fn binary_names_are_read_from_the_bin_sections_only() {
        let manifest = r#"
[package]
name = "example"

[lib]
name = "example_lib"

[[bin]]
name = "example-cli"
"#;
        assert_eq!(section_name(manifest, "[package]"), Some("example"));
        assert_eq!(binary_names(manifest), ["example-cli"]);
    }

    #[test]
    fn dioxus_manifest_uses_the_desktop_display_name() {
        // dx（Hot Reload）は Dioxus.toml から独自に表示名を埋め込むため、値の一致を
        // ここで保証する。cargo ビルドは build.rs が app-identity を読む。
        let dioxus = include_str!("../../../../apps/desktop/app/Dioxus.toml");
        assert!(
            dioxus
                .lines()
                .any(|line| line.trim() == format!("name = \"{}\"", DESKTOP.display_name)),
            "Dioxus.toml の application.name が Desktop の表示名と一致しない"
        );
        assert!(
            dioxus
                .lines()
                .any(|line| line.trim()
                    == format!("short_description = \"{}\"", DESKTOP.display_name)),
            "Dioxus.toml の bundle.short_description が Desktop の表示名と一致しない"
        );
    }

    #[test]
    fn web_page_title_uses_the_web_display_name() {
        // index.html は prepare-dist でそのまま配信されるため、Rust 側の表示名と
        // 一致していなければ改名時にタブだけが旧名で残る。main.ts の APP_NAME と
        // 直書きは web_app_name_matches_the_web_display_name が検査する。
        let html = include_str!("../../../../apps/web/index.html");
        assert!(
            html.contains(&format!("<title>{}</title>", WEB.display_name)),
            "apps/web/index.html の title が Web の表示名と一致しない"
        );
    }

    #[test]
    fn web_app_name_matches_the_web_display_name() {
        // main.ts の APP_NAME はローディング・h1・document.title の元になる。定義の
        // 書き方を変えても拾えるよう、行全体ではなく引用符で囲まれた値だけを比べる。
        let source = include_str!("../../../../apps/web/src/main.ts");
        let definition = source
            .lines()
            .find(|line| line.trim().starts_with("const APP_NAME ="))
            .expect("apps/web/src/main.ts に APP_NAME の定義がない");
        let app_name = definition
            .split('"')
            .nth(1)
            .expect("APP_NAME が文字列リテラルで定義されていない");
        assert_eq!(
            app_name, WEB.display_name,
            "apps/web/src/main.ts の APP_NAME が Web の表示名と一致しない"
        );
        // 定義以外の直書きが戻ると、h1 やローディングだけが旧名で残る。
        assert_eq!(
            source.matches(&format!("\"{}\"", WEB.display_name)).count(),
            1,
            "main.ts の Web 表示名は APP_NAME の定義だけで持つ"
        );
    }

    #[test]
    fn web_prototype_uses_the_web_display_name() {
        // ルートと README はデモ画面に表示される。直書きが戻ると、Web だけを
        // 改名したときにデモ画面だけが旧名で残る。
        let source = include_str!("../../../../apps/web/wasm/src/prototype.rs");
        assert!(
            source.contains("Path::new(\"/\").join(app_identity::WEB.display_name)"),
            "apps/web/wasm/src/prototype.rs のルートが Web の表示名から作られていない"
        );
        assert!(
            source.contains("\"# {}\\n\\n"),
            "apps/web/wasm/src/prototype.rs の README が Web の表示名から作られていない"
        );
        assert!(
            !source.contains(WEB.display_name),
            "apps/web/wasm/src/prototype.rs に Web 表示名の直書きが残っている"
        );
    }

    #[test]
    fn product_name_stays_in_step_with_the_desktop_display_name() {
        // `PRODUCT_NAME` は Desktop の表示名とは独立した定数だが、現在は同じ値を配る。
        // Desktop だけを改名すると Host / Launcher / Web の ProductName が黙って変わるため、
        // ずれたらここで止めて、両方を変えるかを改名の PR で決めさせる。
        assert_eq!(
            PRODUCT_NAME, DESKTOP.display_name,
            "PRODUCT_NAME と Desktop の表示名がずれている。Desktop の改名に PRODUCT_NAME を追従させるかを決めて両方を更新する"
        );
    }

    #[test]
    fn executable_names_include_the_os_suffix() {
        assert_eq!(
            DESKTOP.executable_file_name(),
            format!("snowfairy{}", std::env::consts::EXE_SUFFIX)
        );
        assert_eq!(
            HOST.executable_path(Path::new("bin")),
            Path::new("bin").join(format!("snowfairy-host{}", std::env::consts::EXE_SUFFIX))
        );
        assert_eq!(
            LAUNCHER.data_directory_path(Path::new("home")),
            Some(Path::new("home").join(".snowfairy"))
        );
        assert_eq!(WEB.data_directory_path(Path::new("home")), None);
    }
}
