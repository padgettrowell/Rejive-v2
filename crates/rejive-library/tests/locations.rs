//! Where Rejive keeps its database and thumbnail cache (spec §5.1).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rejive_library::{Locations, Os, locations};

fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let vars: Vec<(String, OsString)> = vars
        .iter()
        .map(|(k, v)| (k.to_string(), OsString::from(v)))
        .collect();
    move |key| vars.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

#[test]
fn macos_uses_application_support_and_caches() {
    let exe = tempfile::tempdir().unwrap();
    assert_eq!(
        locations(Os::MacOs, env(&[("HOME", "/Users/al")]), Some(exe.path())),
        Some(Locations {
            data: PathBuf::from("/Users/al/Library/Application Support/Rejive"),
            cache: PathBuf::from("/Users/al/Library/Caches/Rejive"),
        })
    );
}

#[test]
fn macos_never_goes_portable_even_beside_a_rejive_data_folder() {
    let exe = tempfile::tempdir().unwrap();
    std::fs::create_dir(exe.path().join("Rejive-data")).unwrap();
    let found = locations(Os::MacOs, env(&[("HOME", "/Users/al")]), Some(exe.path())).unwrap();
    assert_eq!(
        found.data,
        Path::new("/Users/al/Library/Application Support/Rejive")
    );
}

#[test]
fn windows_uses_roaming_for_the_database_and_local_for_the_cache() {
    let exe = tempfile::tempdir().unwrap();
    let vars = env(&[
        ("APPDATA", r"C:\Users\al\AppData\Roaming"),
        ("LOCALAPPDATA", r"C:\Users\al\AppData\Local"),
    ]);
    assert_eq!(
        locations(Os::Windows, vars, Some(exe.path())),
        Some(Locations {
            data: Path::new(r"C:\Users\al\AppData\Roaming").join("Rejive"),
            cache: Path::new(r"C:\Users\al\AppData\Local").join("Rejive"),
        })
    );
}

#[test]
fn windows_goes_portable_only_when_rejive_data_exists_beside_the_exe() {
    let exe = tempfile::tempdir().unwrap();
    let vars = || env(&[("APPDATA", "roaming"), ("LOCALAPPDATA", "local")]);
    let installed = locations(Os::Windows, vars(), Some(exe.path())).unwrap();
    assert_eq!(installed.data, Path::new("roaming").join("Rejive"));
    assert!(
        !exe.path().join("Rejive-data").exists(),
        "Rejive never creates Rejive-data"
    );

    std::fs::create_dir(exe.path().join("Rejive-data")).unwrap();
    let portable = exe.path().join("Rejive-data");
    assert_eq!(
        locations(Os::Windows, vars(), Some(exe.path())),
        Some(Locations {
            data: portable.clone(),
            cache: portable
        })
    );
}

#[test]
fn no_home_folder_means_no_locations() {
    assert_eq!(locations(Os::MacOs, env(&[]), None), None);
    assert_eq!(locations(Os::Windows, env(&[]), None), None);
}
