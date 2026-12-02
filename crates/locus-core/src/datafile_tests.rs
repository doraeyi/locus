//! Data-file compatibility checks for the product's persisted record types.

use locus_settings::datafile::{self, Loaded};
use serde::de::DeserializeOwned;
use std::path::PathBuf;

use crate::connection::store::SavedConnection;
use crate::workspace::{history::Entry, saved::SavedQuery, spaces::SpacesFile};

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("locus-df2-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn corrupt<T: DeserializeOwned>(name: &str) {
    let d = dir(name);
    let p = d.join(format!("{name}.json"));
    let bytes = br#"[{"env":"from-the-future"}] trailing"#;
    std::fs::write(&p, bytes).unwrap();
    let Loaded::Unreadable { backup, .. } = datafile::load_path::<T>(&p) else {
        panic!("{name}: expected Unreadable");
    };
    assert_eq!(std::fs::read(backup).unwrap(), bytes);
    assert!(!p.exists());
    assert!(matches!(datafile::load_path::<T>(&p), Loaded::Missing));
}

#[test]
fn connections_corrupt() {
    corrupt::<Vec<SavedConnection>>("connections");
}

#[test]
fn spaces_corrupt() {
    corrupt::<SpacesFile>("spaces");
}

#[test]
fn history_corrupt() {
    corrupt::<Vec<Entry>>("history");
}

#[test]
fn saved_queries_corrupt() {
    corrupt::<Vec<SavedQuery>>("saved-queries");
}

#[test]
fn settings_corrupt() {
    corrupt::<locus_settings::Settings>("settings");
}

#[test]
fn older_files_without_new_fields_load() {
    let d = dir("old");
    let p = d.join("settings.json");
    std::fs::write(&p, b"{}").unwrap();
    assert!(matches!(
        datafile::load_path::<locus_settings::Settings>(&p),
        Loaded::Ok(_)
    ));
    let p = d.join("spaces.json");
    std::fs::write(&p, br#"{"spaces":[{"id":"s","name":"P"}]}"#).unwrap();
    assert!(matches!(
        datafile::load_path::<SpacesFile>(&p),
        Loaded::Ok(_)
    ));
}
