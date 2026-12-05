//! `fixtures/<rule>/` の fail/pass を dylint の UI テストとして走らせる。

use std::path::Path;

fn ui(rule: &str) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(rule);
    for kind in ["fail", "pass"] {
        dylint_testing::ui::Test::src_base(env!("CARGO_PKG_NAME"), fixtures.join(kind))
            .rustc_flags(["--edition=2024"])
            .run();
    }
}

#[test]
fn ui_thread_blocking_io() {
    ui("ui-thread-blocking-io");
}

#[test]
fn stale_async_write() {
    ui("stale-async-write");
}
