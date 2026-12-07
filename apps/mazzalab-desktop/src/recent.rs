//! The shows opened lately, kept between runs for File > Open Recent.

use std::path::{Path, PathBuf};

/// How many shows are remembered.
const MAX: usize = 10;

/// The recently opened shows, the latest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recents {
    shows: Vec<PathBuf>,
}

impl Recents {
    /// What `file` holds; nothing if it is missing or unreadable.
    pub fn load(file: &Path) -> Self {
        let shows = std::fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<PathBuf>>(&text).ok())
            .unwrap_or_default();
        Self {
            shows: shows.into_iter().take(MAX).collect(),
        }
    }

    pub fn save(&self, file: &Path) {
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.shows) {
            let _ = std::fs::write(file, text);
        }
    }

    /// Puts `show` first. Returns whether the list changed.
    pub fn add(&mut self, show: &Path) -> bool {
        if self.shows.first().map(PathBuf::as_path) == Some(show) {
            return false;
        }
        self.shows.retain(|known| known != show);
        self.shows.insert(0, show.to_owned());
        self.shows.truncate(MAX);
        true
    }

    pub fn forget(&mut self, show: &Path) {
        self.shows.retain(|known| known != show);
    }

    pub fn clear(&mut self) {
        self.shows.clear();
    }

    pub fn shows(&self) -> &[PathBuf] {
        &self.shows
    }

    pub fn get(&self, index: usize) -> Option<&Path> {
        self.shows.get(index).map(PathBuf::as_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_is_first_and_nothing_is_listed_twice() {
        let mut recents = Recents::default();
        assert!(recents.add(Path::new("a.mazzalab")));
        assert!(recents.add(Path::new("b.mazzalab")));
        assert!(!recents.add(Path::new("b.mazzalab")));
        assert!(recents.add(Path::new("a.mazzalab")));
        assert_eq!(
            recents.shows(),
            [PathBuf::from("a.mazzalab"), PathBuf::from("b.mazzalab")]
        );
        recents.forget(Path::new("a.mazzalab"));
        assert_eq!(recents.get(0), Some(Path::new("b.mazzalab")));
        recents.clear();
        assert!(recents.shows().is_empty());
    }

    #[test]
    fn only_the_latest_few_are_kept_and_they_survive_a_restart() {
        let mut recents = Recents::default();
        for number in 0..15 {
            recents.add(Path::new(&format!("show{number}.mazzalab")));
        }
        assert_eq!(recents.shows().len(), MAX);
        assert_eq!(recents.get(0), Some(Path::new("show14.mazzalab")));

        let file = std::env::temp_dir()
            .join(format!("mazzalab-recent-{}", std::process::id()))
            .join("recent.json");
        recents.save(&file);
        assert_eq!(Recents::load(&file), recents);
        // A missing or damaged file is an empty list, not an error.
        std::fs::write(&file, "not json").unwrap();
        assert_eq!(Recents::load(&file), Recents::default());
        assert_eq!(
            Recents::load(&file.with_file_name("none")),
            Recents::default()
        );
    }
}
