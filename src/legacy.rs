//! One-time move of data from the old Meetlog name.

use std::path::Path;

pub fn migrate() {
    let home = std::env::var("HOME").unwrap_or_default();
    migrate_in(Path::new(&home));
}

pub fn migrate_in(home: &Path) {
    move_dir(home, "Documents/Meetlog", "Documents/Tenca");
    move_dir(
        home,
        "Library/Application Support/Meetlog",
        "Library/Application Support/Tenca",
    );
}

fn move_dir(home: &Path, old: &str, new: &str) {
    let old = home.join(old);
    let new = home.join(new);
    if !old.is_dir() || new.exists() {
        return;
    }
    if let Some(parent) = new.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(err) = std::fs::rename(&old, &new) {
        eprintln!("legacy: could not move {}: {err}", old.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn moves_both_old_directories() {
        let home = scratch("tenca-legacy-moves-test");
        std::fs::create_dir_all(home.join("Documents/Meetlog")).unwrap();
        std::fs::write(home.join("Documents/Meetlog/a.md"), "notes").unwrap();
        std::fs::create_dir_all(home.join("Library/Application Support/Meetlog")).unwrap();
        std::fs::write(
            home.join("Library/Application Support/Meetlog/config.json"),
            "{}",
        )
        .unwrap();

        migrate_in(&home);

        assert!(!home.join("Documents/Meetlog").exists());
        assert_eq!(
            std::fs::read_to_string(home.join("Documents/Tenca/a.md")).unwrap(),
            "notes"
        );
        assert!(!home.join("Library/Application Support/Meetlog").exists());
        assert_eq!(
            std::fs::read_to_string(home.join("Library/Application Support/Tenca/config.json"))
                .unwrap(),
            "{}"
        );
    }

    #[test]
    fn leaves_an_existing_new_directory_alone() {
        let home = scratch("tenca-legacy-keeps-test");
        std::fs::create_dir_all(home.join("Documents/Meetlog")).unwrap();
        std::fs::write(home.join("Documents/Meetlog/old.md"), "old").unwrap();
        std::fs::create_dir_all(home.join("Documents/Tenca")).unwrap();
        std::fs::write(home.join("Documents/Tenca/new.md"), "new").unwrap();

        migrate_in(&home);

        assert!(home.join("Documents/Meetlog/old.md").exists());
        assert_eq!(
            std::fs::read_to_string(home.join("Documents/Tenca/new.md")).unwrap(),
            "new"
        );
        assert!(!home.join("Documents/Tenca/old.md").exists());
    }

    #[test]
    fn does_nothing_without_old_data() {
        let home = scratch("tenca-legacy-empty-test");
        migrate_in(&home);
        assert!(!home.join("Documents/Tenca").exists());
        assert!(!home.join("Library/Application Support/Tenca").exists());
    }
}
