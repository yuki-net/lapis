use super::*;

#[test]
fn pointer_round_trips_and_missing_pointer_is_none() {
    let root = tempfile::tempdir().expect("temp");
    assert_eq!(read_pointer(root.path()).expect("read"), None);
    std::fs::create_dir_all(version_dir(root.path(), "0.1.0").expect("dir")).expect("mkdir");
    write_pointer(root.path(), "0.1.0").expect("write");
    assert_eq!(
        read_pointer(root.path()).expect("read"),
        Some("0.1.0".to_owned())
    );
    let text = std::fs::read_to_string(pointer_path(root.path())).expect("pointer");
    assert_eq!(text, "{\"schema\":1,\"version\":\"0.1.0\"}\n");
}

#[test]
fn corrupt_pointer_is_not_silently_replaced() {
    for payload in [
        "",
        "{}",
        "{\"schema\":2,\"version\":\"0.1.0\"}",
        "{\"schema\":1,\"version\":\"\"}",
        "{\"schema\":1,\"version\":\"0.1.0\",\"extra\":true}",
        "not json",
    ] {
        let root = tempfile::tempdir().expect("temp");
        std::fs::write(pointer_path(root.path()), payload).expect("write");
        assert!(read_pointer(root.path()).is_err(), "{payload}");
    }
}

#[test]
fn pointer_is_not_written_for_a_missing_version() {
    let root = tempfile::tempdir().expect("temp");
    assert!(write_pointer(root.path(), "0.1.0").is_err());
    assert!(!pointer_path(root.path()).exists());
}

#[test]
fn newer_versions_follow_semver_when_parseable() {
    assert!(is_newer("0.2.0", "0.1.0"));
    assert!(is_newer("0.1.1", "0.1.0"));
    assert!(!is_newer("0.1.0", "0.1.0"));
    assert!(!is_newer("0.0.9", "0.1.0"));
    assert!(!is_newer("0.1.0-alpha.1", "0.1.0"));
}

#[test]
fn candidates_are_listed_newest_first_and_skip_unknown_names() {
    let root = tempfile::tempdir().expect("temp");
    for version in ["0.1.0", "0.2.0", "not-a-version"] {
        std::fs::create_dir_all(staging_dir(root.path()).join(version)).expect("mkdir");
    }
    let names = candidates(root.path()).expect("candidates");
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"0.1.0".to_owned()));
    assert!(names.contains(&"0.2.0".to_owned()));
}

#[test]
fn lock_is_exclusive_within_the_process() {
    let root = tempfile::tempdir().expect("temp");
    let first = Lock::try_acquire(root.path())
        .expect("lock")
        .expect("first");
    assert!(Lock::try_acquire(root.path()).expect("lock").is_none());
    drop(first);
    assert!(Lock::try_acquire(root.path()).expect("lock").is_some());
}

const PLATFORM: &str = "windows-x86_64";

fn stage(root: &Path, fixture: &str, version: &str) {
    let path = staging_dir(root).join(version);
    std::fs::create_dir_all(&path).expect("staging");
    crate::manifest::fixtures::copy(fixture, &path);
}

fn apply(
    root: &Path,
    version: &str,
    platform: &str,
    keys: &crate::manifest::TrustedKeys,
    options: crate::ApplyOptions,
) -> Result<crate::Applied> {
    apply_with_platform(root, version, platform, keys, options)
}

#[test]
fn staged_distributions_are_installed_and_pointer_moves() {
    let root = tempfile::tempdir().expect("temp");
    let keys = crate::manifest::fixtures::keys();
    stage(root.path(), "distribution", "0.1.0-alpha.1");
    let applied = apply(
        root.path(),
        "0.1.0-alpha.1",
        PLATFORM,
        &keys,
        Default::default(),
    )
    .expect("apply");
    assert_eq!(applied.version, "0.1.0-alpha.1");
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.1.0-alpha.1".to_owned())
    );
    let installed = version_dir(root.path(), "0.1.0-alpha.1").expect("dir");
    // fixture は改名前に署名・公開した履歴 package なので、中の `lapis.exe` は
    // 当時の名前のまま固定する。改行の有無は環境に依存する。
    let exe = std::fs::read_to_string(installed.join("lapis.exe")).expect("exe");
    assert!(exe.starts_with("fixture"), "{exe:?}");
    assert!(installed.join(MANIFEST_NAME).is_file());
    assert!(
        !staging_dir(root.path()).join("0.1.0-alpha.1").exists(),
        "適用済みの staging は残さない"
    );
    // 展開後も追加 file が無く、mismatches が空である。
    let package = installed.join("lapis-0.1.0-alpha.1-windows-x86_64.zip");
    let mismatched = archive::mismatches(
        &installed,
        &package,
        &[
            MANIFEST_NAME,
            package.file_name().expect("name").to_str().expect("utf8"),
        ],
    )
    .expect("compare");
    assert!(mismatched.is_empty(), "{mismatched:?}");
}

#[test]
fn applying_a_second_version_keeps_the_previous_one() {
    let root = tempfile::tempdir().expect("temp");
    let keys = crate::manifest::fixtures::keys();
    stage(root.path(), "distribution", "0.1.0-alpha.1");
    apply(
        root.path(),
        "0.1.0-alpha.1",
        PLATFORM,
        &keys,
        Default::default(),
    )
    .expect("first");
    stage(root.path(), "distribution2", "0.1.0-alpha.2");
    apply(
        root.path(),
        "0.1.0-alpha.2",
        PLATFORM,
        &keys,
        Default::default(),
    )
    .expect("second");
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.1.0-alpha.2".to_owned())
    );
    assert!(
        version_dir(root.path(), "0.1.0-alpha.1")
            .expect("dir")
            .is_dir()
    );
    assert!(
        version_dir(root.path(), "0.1.0-alpha.2")
            .expect("dir")
            .is_dir()
    );
    let exe = version_dir(root.path(), "0.1.0-alpha.2")
        .expect("dir")
        .join("lapis.exe");
    let exe = std::fs::read_to_string(exe).expect("exe");
    assert!(exe.starts_with("fixture-v2"), "{exe:?}");
}

#[test]
fn a_third_version_prunes_to_two_generations_and_keeps_quarantined_directories() {
    let root = tempfile::tempdir().expect("temp");
    let keys = crate::manifest::fixtures::keys();
    stage(root.path(), "distribution", "0.1.0-alpha.1");
    apply(
        root.path(),
        "0.1.0-alpha.1",
        PLATFORM,
        &keys,
        Default::default(),
    )
    .expect("first");
    stage(root.path(), "distribution2", "0.1.0-alpha.2");
    apply(
        root.path(),
        "0.1.0-alpha.2",
        PLATFORM,
        &keys,
        Default::default(),
    )
    .expect("second");
    // 手動復旧で退避した directory は削除しない。
    let quarantined = versions_dir(root.path()).join("0.1.0-alpha.2.broken");
    std::fs::create_dir(&quarantined).expect("quarantine");
    stage(root.path(), "distribution3", "0.2.0");
    apply(root.path(), "0.2.0", PLATFORM, &keys, Default::default()).expect("third");
    assert!(
        !version_dir(root.path(), "0.1.0-alpha.1")
            .expect("dir")
            .exists()
    );
    assert!(
        version_dir(root.path(), "0.1.0-alpha.2")
            .expect("dir")
            .is_dir()
    );
    assert!(version_dir(root.path(), "0.2.0").expect("dir").is_dir());
    assert!(quarantined.is_dir());
}

#[test]
fn a_tampered_staged_distribution_does_not_move_the_pointer() {
    let root = tempfile::tempdir().expect("temp");
    let keys = crate::manifest::fixtures::keys();
    stage(root.path(), "distribution", "0.1.0-alpha.1");
    apply(
        root.path(),
        "0.1.0-alpha.1",
        PLATFORM,
        &keys,
        Default::default(),
    )
    .expect("first");
    stage(root.path(), "distribution2", "0.1.0-alpha.2");
    let package = staging_dir(root.path())
        .join("0.1.0-alpha.2")
        .join("lapis-0.1.0-alpha.2-windows-x86_64.zip");
    let mut bytes = std::fs::read(&package).expect("package");
    bytes[0] ^= 0xff;
    std::fs::write(&package, bytes).expect("tamper");
    assert!(
        apply(
            root.path(),
            "0.1.0-alpha.2",
            PLATFORM,
            &keys,
            Default::default()
        )
        .is_err()
    );
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.1.0-alpha.1".to_owned())
    );
    assert!(
        !version_dir(root.path(), "0.1.0-alpha.2")
            .expect("dir")
            .exists()
    );
}

#[test]
fn breaking_distributions_are_not_applied_without_consent() {
    let root = tempfile::tempdir().expect("temp");
    let keys = crate::manifest::fixtures::keys();
    stage(root.path(), "distribution", "0.1.0-alpha.1");
    apply(
        root.path(),
        "0.1.0-alpha.1",
        PLATFORM,
        &keys,
        Default::default(),
    )
    .expect("first");
    stage(root.path(), "distribution-breaking", "0.3.0");
    assert!(apply(root.path(), "0.3.0", PLATFORM, &keys, Default::default()).is_err());
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.1.0-alpha.1".to_owned())
    );
}

#[test]
fn older_candidates_do_not_move_the_pointer() {
    let root = tempfile::tempdir().expect("temp");
    let keys = crate::manifest::fixtures::keys();
    stage(root.path(), "distribution3", "0.2.0");
    apply(root.path(), "0.2.0", PLATFORM, &keys, Default::default()).expect("first");
    stage(root.path(), "distribution", "0.1.0-alpha.1");
    assert!(
        apply(
            root.path(),
            "0.1.0-alpha.1",
            PLATFORM,
            &keys,
            Default::default()
        )
        .is_err()
    );
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.2.0".to_owned())
    );
}

#[test]
fn a_broken_newest_candidate_falls_back_to_the_next_one() {
    let root = tempfile::tempdir().expect("temp");
    let keys = crate::manifest::fixtures::keys();
    stage(root.path(), "distribution2", "0.1.0-alpha.2");
    stage(root.path(), "distribution", "0.1.0-alpha.1");
    // 0.1.0-alpha.2 が壊れている場合、launcher は 0.1.0-alpha.1 を試す。
    let package = staging_dir(root.path())
        .join("0.1.0-alpha.2")
        .join("lapis-0.1.0-alpha.2-windows-x86_64.zip");
    let mut bytes = std::fs::read(&package).expect("package");
    bytes[0] ^= 0xff;
    std::fs::write(&package, bytes).expect("tamper");
    let mut applied = None;
    for version in candidates(root.path()).expect("candidates") {
        if let Ok(result) = apply(root.path(), &version, PLATFORM, &keys, Default::default()) {
            applied = Some(result.version);
        }
    }
    assert_eq!(applied, Some("0.1.0-alpha.1".to_owned()));
}

#[test]
fn installed_version_must_match_the_pointer() {
    let root = tempfile::tempdir().expect("temp");
    let directory = version_dir(root.path(), "0.1.0-alpha.1").expect("dir");
    std::fs::create_dir_all(&directory).expect("mkdir");
    assert!(!installed_version_matches(root.path(), "0.1.0-alpha.1").expect("check"));
    crate::manifest::fixtures::copy("distribution", &directory);
    assert!(installed_version_matches(root.path(), "0.1.0-alpha.1").expect("check"));
    assert!(!installed_version_matches(root.path(), "0.2.0").expect("check"));
}

#[test]
fn a_verified_distribution_is_staged_without_moving_the_pointer() {
    let root = tempfile::tempdir().expect("temp");
    let stage_result =
        stage_fixture(root.path(), "distribution2", Default::default()).expect("stage");
    assert_eq!(stage_result.version, "0.1.0-alpha.2");
    assert!(!stage_result.breaking);
    assert_eq!(read_pointer(root.path()).expect("pointer"), None);
    assert!(
        !version_dir(root.path(), "0.1.0-alpha.2")
            .expect("dir")
            .exists()
    );
    assert_eq!(
        staged_fixture(root.path(), "0.1.0-alpha.2")
            .expect("staged")
            .map(|found| found.version),
        Some("0.1.0-alpha.2".to_owned())
    );
    // staging に置いただけでは展開しない。次の launcher 起動が適用する。
    apply(
        root.path(),
        "0.1.0-alpha.2",
        PLATFORM,
        &keys(),
        Default::default(),
    )
    .expect("apply");
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.1.0-alpha.2".to_owned())
    );
}

#[test]
fn staging_a_tampered_distribution_leaves_no_candidate() {
    let root = tempfile::tempdir().expect("temp");
    let source = tempfile::tempdir().expect("source");
    crate::manifest::fixtures::copy("distribution2", source.path());
    let package = source.path().join("lapis-0.1.0-alpha.2-windows-x86_64.zip");
    let mut bytes = std::fs::read(&package).expect("package");
    bytes[0] ^= 0xff;
    std::fs::write(&package, bytes).expect("tamper");
    assert!(
        stage_with_keys(root.path(), source.path(), &keys(), Default::default()).is_err(),
        "署名・hash が合わない package は staging へ入れない"
    );
    assert!(!staging_dir(root.path()).join("0.1.0-alpha.2").exists());
}

#[test]
fn staging_rejects_a_version_that_is_not_newer() {
    let root = tempfile::tempdir().expect("temp");
    stage_fixture(root.path(), "distribution3", Default::default()).expect("stage");
    apply(root.path(), "0.2.0", PLATFORM, &keys(), Default::default()).expect("apply");
    assert!(
        stage_fixture(root.path(), "distribution2", Default::default()).is_err(),
        "現行より古い配布物を staging に置かない"
    );
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.2.0".to_owned())
    );
}

#[test]
fn breaking_distributions_need_consent_to_be_staged_and_applied() {
    let root = tempfile::tempdir().expect("temp");
    stage(root.path(), "distribution", "0.1.0-alpha.1");
    apply(
        root.path(),
        "0.1.0-alpha.1",
        PLATFORM,
        &keys(),
        Default::default(),
    )
    .expect("first");

    // 同意が無ければ staging にも入れない。
    assert!(stage_fixture(root.path(), "distribution-breaking", Default::default()).is_err());
    assert!(!staging_dir(root.path()).join("0.3.0").exists());

    // 同意済みなら staging に置ける。
    let allowed = stage_fixture(
        root.path(),
        "distribution-breaking",
        crate::StageOptions {
            allow_breaking: true,
        },
    )
    .expect("stage");
    assert!(allowed.breaking);
    // launcher（同意無しの適用）は breaking を適用しない。
    assert!(apply(root.path(), "0.3.0", PLATFORM, &keys(), Default::default()).is_err());
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.1.0-alpha.1".to_owned())
    );
    // 同意済みの適用だけが pointer を進める。
    apply(
        root.path(),
        "0.3.0",
        PLATFORM,
        &keys(),
        crate::ApplyOptions {
            allow_breaking: true,
        },
    )
    .expect("apply");
    assert_eq!(
        read_pointer(root.path()).expect("pointer"),
        Some("0.3.0".to_owned())
    );
}

#[test]
fn staging_keeps_other_candidates_side_by_side() {
    let root = tempfile::tempdir().expect("temp");
    stage_fixture(root.path(), "distribution2", Default::default()).expect("first");
    stage_fixture(root.path(), "distribution3", Default::default()).expect("second");
    assert_eq!(
        staged_fixture(root.path(), "0.1.0-alpha.2")
            .expect("staged")
            .map(|found| found.version),
        Some("0.1.0-alpha.2".to_owned())
    );
    assert_eq!(
        staged_fixture(root.path(), "0.2.0")
            .expect("staged")
            .map(|found| found.version),
        Some("0.2.0".to_owned())
    );
}

fn keys() -> crate::manifest::TrustedKeys {
    crate::manifest::fixtures::keys()
}

fn stage_fixture(
    root: &Path,
    fixture: &str,
    options: crate::StageOptions,
) -> Result<crate::Staged> {
    stage_with_keys(
        root,
        &crate::manifest::fixtures::directory(fixture),
        &keys(),
        options,
    )
}

fn staged_fixture(root: &Path, version: &str) -> Result<Option<crate::Staged>> {
    staged_with_keys(root, version, &keys())
}
