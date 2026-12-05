//! The settings of a tuned SQLite, for the examples that compare Krummi with it (`sqlite_compare` and
//! `planner_crossover`, with `--sqlite-ajustado`): pages of 8 KiB, as Krummi's; the file mapped, as Krummi reads its
//! own; and a page cache that holds the whole database. Without them SQLite keeps its defaults: pages of 4 KiB, no map
//! and a cache of 2 MiB, so that it asks the system for almost every page of a large table. Also where `planner_crossover`
//! keeps SQLite's database.

use std::path::PathBuf;

/// The page size of a tuned SQLite, in bytes.
pub const TUNED_PAGE_SIZE: i64 = 8192;

/// The statement that sets [`TUNED_PAGE_SIZE`] on a new database, before anything is written to it.
pub fn tuned_page() -> String {
    format!("PRAGMA page_size = {TUNED_PAGE_SIZE};")
}

/// The settings of every connection to a tuned database: the file mapped, up to the most that the bundled SQLite maps,
/// and a page cache of up to 4 GiB.
pub const TUNED_CONNECTION: &str = "PRAGMA mmap_size = 2147418112; PRAGMA cache_size = -4194304;";

/// The database of SQLite next to the store in `folder`, however the folder ends: `work/s` and `work/s/` both name
/// `work/s.sqlite`. Only the separators of the platform count: on Linux a backslash is part of a name. A folder made
/// only of separators, such as `/`, keeps them; a store at the root of a Windows drive is not foreseen.
pub fn database_beside(folder: &str) -> PathBuf {
    let trimmed = folder.trim_end_matches(std::path::is_separator);
    let folder = if trimmed.is_empty() { folder } else { trimmed };
    PathBuf::from(format!("{folder}.sqlite"))
}

/// How a run names the settings of SQLite in its output.
pub fn settings_name(tuned: bool) -> &'static str {
    if tuned { "ajustado" } else { "por defecto" }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The database is beside the folder whatever separators end its name, and only those of the platform count.
    #[test]
    fn the_database_is_beside_the_folder() {
        let beside = |folder: &str| database_beside(folder).to_string_lossy().into_owned();
        assert_eq!(beside("work/s"), "work/s.sqlite");
        assert_eq!(beside("work/s/"), "work/s.sqlite");
        assert_eq!(beside("work/s//"), "work/s.sqlite");
        assert_eq!(beside("/"), "/.sqlite");
        if cfg!(windows) {
            assert_eq!(beside("work\\s\\"), "work\\s.sqlite");
            assert_eq!(beside("work/s\\/"), "work/s.sqlite");
        } else {
            assert_eq!(beside("work/s\\"), "work/s\\.sqlite");
            assert_eq!(beside("work/s\\/"), "work/s\\.sqlite");
        }
    }
}
