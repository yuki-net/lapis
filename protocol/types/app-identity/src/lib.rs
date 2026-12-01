//! アプリごとの表示名・実行ファイル名・package 名・保存先・アプリ ID の定義元。
//!
//! ここに置くのはユーザーや配布物に現れるアプリの同一性だけである。拡張コントラクト ID、
//! 環境変数名、テーマ ID、プロトコル識別子などの内部スラッグは、アプリ名を変えても
//! 追従させない固定の識別子として各所有者が持つ。境界は
//! `docs/specs/app-identity.md` を正本とする。
//!
//! Desktop と Host は別アプリであり、現在値が同じでも別の定義として持つ。将来どちらか
//! だけを改名できるようにするため、定数を共有しない。

use std::path::{Path, PathBuf};

/// 配布物全体の製品名。Windows の `ProductName` へ入れる。Desktop の表示名と一致させる。
pub const PRODUCT_NAME: &str = DESKTOP.display_name;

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
    /// Web の OIDC クライアント ID は起動時に `LAPIS_WEB_OIDC_CLIENT_ID` で渡す。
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
}

/// Desktop。Host とは別のアプリとして定義する。
pub const DESKTOP: AppIdentity = AppIdentity {
    display_name: "Lapis",
    binary_name: "lapis",
    package_name: "lapis",
    data_directory: Some("Lapis"),
    client_name: None,
};

/// Local / Remote で動く Host。Desktop とは別のアプリとして定義する。
pub const HOST: AppIdentity = AppIdentity {
    display_name: "Lapis Host",
    binary_name: "lapis-host",
    package_name: "host",
    data_directory: Some("Lapis"),
    client_name: None,
};

/// staging 適用と本体起動だけを行う更新 launcher。
pub const LAUNCHER: AppIdentity = AppIdentity {
    display_name: "Lapis Launcher",
    binary_name: "lapis-launcher",
    package_name: "lapis-launcher",
    data_directory: Some(".lapis"),
    client_name: None,
};

/// Web のページサーバーとページ UI。
pub const WEB: AppIdentity = AppIdentity {
    display_name: "Lapis Web",
    binary_name: "lapis-web",
    package_name: "lapis-web",
    data_directory: None,
    client_name: Some("lapis-web"),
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
            include_str!("../../../../host/transport/web/Cargo.toml"),
        ),
    ];

    #[test]
    fn app_names_are_stable_until_an_explicit_rename() {
        assert_eq!(DESKTOP.display_name, "Lapis");
        assert_eq!(DESKTOP.binary_name, "lapis");
        assert_eq!(DESKTOP.package_name, "lapis");
        assert_eq!(DESKTOP.data_directory, Some("Lapis"));
        assert_eq!(DESKTOP.client_name, None);

        assert_eq!(HOST.display_name, "Lapis Host");
        assert_eq!(HOST.binary_name, "lapis-host");
        assert_eq!(HOST.package_name, "host");
        assert_eq!(HOST.data_directory, Some("Lapis"));
        assert_eq!(HOST.client_name, None);

        assert_eq!(LAUNCHER.display_name, "Lapis Launcher");
        assert_eq!(LAUNCHER.binary_name, "lapis-launcher");
        assert_eq!(LAUNCHER.package_name, "lapis-launcher");
        assert_eq!(LAUNCHER.data_directory, Some(".lapis"));
        assert_eq!(LAUNCHER.client_name, None);

        assert_eq!(WEB.display_name, "Lapis Web");
        assert_eq!(WEB.binary_name, "lapis-web");
        assert_eq!(WEB.package_name, "lapis-web");
        assert_eq!(WEB.data_directory, None);
        assert_eq!(WEB.client_name, Some("lapis-web"));
    }

    #[test]
    fn cargo_manifests_match_the_package_and_binary_names() {
        for (app, manifest) in APP_MANIFESTS {
            assert!(
                manifest.contains(&format!("name = \"{}\"", app.package_name)),
                "{} の package 名が app-identity と一致しない",
                app.display_name
            );
            if app.binary_name != app.package_name {
                assert!(
                    manifest.contains(&format!("name = \"{}\"", app.binary_name)),
                    "{} の binary 名が app-identity と一致しない",
                    app.display_name
                );
            }
        }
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
        // 一致していなければ改名時にタブだけが旧名で残る。
        let html = include_str!("../../../../apps/web/index.html");
        assert!(
            html.contains(&format!("<title>{}</title>", WEB.display_name)),
            "apps/web/index.html の title が Web の表示名と一致しない"
        );
    }

    #[test]
    fn executable_names_include_the_os_suffix() {
        assert_eq!(
            DESKTOP.executable_file_name(),
            format!("lapis{}", std::env::consts::EXE_SUFFIX)
        );
        assert_eq!(
            HOST.executable_path(Path::new("bin")),
            Path::new("bin").join(format!("lapis-host{}", std::env::consts::EXE_SUFFIX))
        );
        assert_eq!(
            LAUNCHER.data_directory_path(Path::new("home")),
            Some(Path::new("home").join(".lapis"))
        );
        assert_eq!(WEB.data_directory_path(Path::new("home")), None);
    }
}
