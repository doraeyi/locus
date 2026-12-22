#![expect(clippy::print_stdout, reason = "shows what was logged")]

use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("locus-log-smoke-{stamp}"));
    let file = dir.join("locus.log");
    let rotated = dir.join("locus.old.log");

    locus_log::init(locus_log::Options {
        file: Some(file.clone()),
        rotated: Some(rotated),
        stderr: false,
    });

    log::info!(target: "locus_mcp::server", "mcp listening on 127.0.0.1:7781");
    log::debug!(target: "locus_core::x", "debug message should be dropped by default");
    log::info!(target: "ureq", "third-party info should be dropped by default");
    locus_log::flush();

    let contents = std::fs::read_to_string(&file).expect("read locus.log");
    print!("{contents}");

    let _ = std::fs::remove_dir_all(&dir);
}
