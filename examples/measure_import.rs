//! Imports one LinkedIn export into a fresh instance and reports its memory, for the footprint
//! measurement (`scripts/measure-memory.sh`): `measure_import <file.xlsx>`. Waits two seconds
//! before and after the import so a sampler outside sees the baseline and the peak, then prints
//! the import's result and, where `/proc` exists, the peak resident memory (`VmHWM`, in KB).

use std::sync::Arc;

use sendcast::app::App;
use sendcast::config::Config;
use sendcast::connectors::{NewAccount, Registry, linkedin::LinkedIn};
use sendcast::core::time::SystemClock;
use serde_json::json;

#[tokio::main]
async fn main() {
    let file = std::env::args().nth(1).expect("usage: measure_import <file.xlsx>");
    let dir = tempfile::tempdir().unwrap();
    let app = App::open_with(
        Config::for_dir(dir.path()),
        Registry::with(vec![Arc::new(LinkedIn::default())]),
        Arc::new(SystemClock),
    )
    .unwrap();
    let acc = sendcast::core::accounts::save_new(
        &app,
        "linkedin",
        vec![NewAccount {
            external_id: "li".into(),
            name: "LinkedIn".into(),
            handle: None,
            picture: None,
            secret: json!({"access_token": "t"}),
            expires_in: None,
            has_refresh: false,
            settings: json!({}),
        }],
    )
    .unwrap()
    .remove(0)
    .id;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let r = sendcast::analytics::import::import_file(&app, &acc, std::path::Path::new(&file), "export.xlsx")
        .await;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let hwm = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines()
            .find_map(|l| l.strip_prefix("VmHWM:"))
            .map(|v| v.trim().trim_end_matches("kB").trim().to_string())
    });
    match r {
        Ok(r) => {
            println!("{}", json!({"added": r.added, "skipped": r.skipped, "days": r.days, "vmhwm_kb": hwm}))
        }
        Err(e) => println!("{}", json!({"error": e.to_string(), "vmhwm_kb": hwm})),
    }
}
