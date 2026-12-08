//! Where Rejive's files live (spec §5.1).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Windows,
}

impl Os {
    /// The OS this build runs on.
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else {
            Os::MacOs
        }
    }
}

/// The folders Rejive writes to: `data` holds the database and the log,
/// `cache` the thumbnails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locations {
    pub data: PathBuf,
    pub cache: PathBuf,
}

/// The name of the folder that turns on Portable mode (Windows only). The user
/// creates it beside the exe; Rejive never does.
const PORTABLE: &str = "Rejive-data";

/// Where Rejive's files go on `os`, given its environment variables and the
/// folder holding the exe. `None` when the user's folders can't be found.
pub fn locations(
    os: Os,
    env: impl Fn(&str) -> Option<OsString>,
    exe_dir: Option<&Path>,
) -> Option<Locations> {
    match os {
        Os::MacOs => {
            let library = PathBuf::from(env("HOME")?).join("Library");
            Some(Locations {
                data: library.join("Application Support").join("Rejive"),
                cache: library.join("Caches").join("Rejive"),
            })
        }
        Os::Windows => {
            if let Some(portable) = exe_dir.map(|d| d.join(PORTABLE)).filter(|p| p.is_dir()) {
                return Some(Locations {
                    data: portable.clone(),
                    cache: portable,
                });
            }
            Some(Locations {
                data: PathBuf::from(env("APPDATA")?).join("Rejive"),
                cache: PathBuf::from(env("LOCALAPPDATA")?).join("Rejive"),
            })
        }
    }
}
