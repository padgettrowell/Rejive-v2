//! Library folder scanning, tags, cover art and SQLite persistence.

mod database;
mod locations;

pub use database::{Database, MIGRATIONS, Migration, Notice, OpenError, Opened, Saver, Writer};
pub use locations::{Locations, Os, locations};
