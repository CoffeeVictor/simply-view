use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fs, io, sync::mpsc, thread};

use gio::{FileQueryInfoFlags, glib::FilenameCollationKey, prelude::*};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Image,
    Video,
}

pub fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "avif" | "gif" => Some(Kind::Image),
        "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" => Some(Kind::Video),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    #[default]
    Name,
    ReverseName,
    Oldest,
    Newest,
}

impl Sort {
    fn next(self) -> Self {
        match self {
            Self::Name => Self::ReverseName,
            Self::ReverseName => Self::Oldest,
            Self::Oldest => Self::Newest,
            Self::Newest => Self::Name,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name · A–Z",
            Self::ReverseName => "Name · Z–A",
            Self::Oldest => "Modified · oldest first",
            Self::Newest => "Modified · newest first",
        }
    }

    fn from_metadata(column: &str, reversed: bool) -> Option<Self> {
        match column {
            "name" | "display_name" => Some(if reversed {
                Self::ReverseName
            } else {
                Self::Name
            }),
            "date_modified" | "modification_date" | "modification date" | "mtime" => {
                Some(if reversed { Self::Newest } else { Self::Oldest })
            }
            _ => None,
        }
    }
}

fn nautilus_sort(folder: &Path) -> Option<Sort> {
    let info = gio::File::for_path(folder)
        .query_info(
            "metadata::*",
            FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let column = info.attribute_string("metadata::nautilus-icon-view-sort-by")?;
    let reversed = info.attribute_string("metadata::nautilus-icon-view-sort-reversed");
    Sort::from_metadata(&column, reversed.as_deref() == Some("true"))
}

struct Item {
    path: PathBuf,
    name: FilenameCollationKey,
    modified: Option<SystemTime>,
}

impl Item {
    fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
            .into();
        Self {
            path,
            name,
            modified: None,
        }
    }
}

pub struct Library {
    items: Vec<Item>,
    index: usize,
    pub sort: Sort,
}

impl Library {
    pub fn open(selected: &Path, saved: Option<Sort>) -> Self {
        let folder = selected.parent().unwrap();
        // Do not let a slow or missing GVfs session hold up local browsing.
        let (tx, rx) = mpsc::channel();
        if saved.is_none() {
            let folder = folder.to_owned();
            thread::spawn(move || {
                let _ = tx.send(nautilus_sort(&folder));
            });
        }
        let mut items = match scan(folder) {
            Ok(items) => items,
            Err(error) => {
                eprintln!("Cannot list {}: {error}", folder.display());
                Vec::new()
            }
        };
        // Keep the selected file even without permission to list its parent.
        if !items.iter().any(|item| item.path == selected) {
            items.push(Item::new(selected.to_owned()));
        }
        let sort = saved
            .or_else(|| rx.recv_timeout(Duration::from_millis(150)).ok().flatten())
            .unwrap_or_default();
        let mut library = Self {
            items,
            index: 0,
            sort,
        };
        library.reorder(selected);
        library
    }

    fn reorder(&mut self, selected: &Path) {
        if matches!(self.sort, Sort::Oldest | Sort::Newest) {
            for item in &mut self.items {
                if item.modified.is_none() {
                    item.modified = item.path.metadata().and_then(|m| m.modified()).ok();
                }
            }
        }
        self.items.sort_unstable_by(|a, b| {
            let name = a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path));
            match self.sort {
                Sort::Name => name,
                Sort::ReverseName => name.reverse(),
                Sort::Oldest => a.modified.cmp(&b.modified).then(name),
                Sort::Newest => b.modified.cmp(&a.modified).then(name),
            }
        });
        self.index = self
            .items
            .iter()
            .position(|item| item.path == selected)
            .unwrap();
    }

    pub fn cycle(&mut self) {
        self.sort = self.sort.next();
        let selected = self.current().to_owned();
        self.reorder(&selected);
    }

    pub fn current(&self) -> &Path {
        &self.items[self.index].path
    }

    pub fn has_neighbors(&self) -> bool {
        self.items.len() > 1
    }

    pub fn step(&mut self, forward: bool) {
        let len = self.items.len();
        self.index = (self.index + if forward { 1 } else { len - 1 }) % len;
    }
}

fn scan(folder: &Path) -> io::Result<Vec<Item>> {
    Ok(fs::read_dir(folder)?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            kind(&path)?;
            let ty = entry.file_type().ok()?;
            (ty.is_file() || (ty.is_symlink() && path.is_file())).then(|| Item::new(path))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn empty_and_single_folders() -> io::Result<()> {
        let dir = tempdir()?;
        let folder = dir.path();
        fs::create_dir(folder.join("not-a-file.jpg"))?;
        fs::write(folder.join("not-a-file.jpg/nested.jpg"), [])?;
        fs::write(folder.join("notes.txt"), [])?;
        assert!(scan(folder)?.is_empty());
        let path = folder.join("Only.WeBp");
        fs::write(&path, [])?;
        let mut list = Library::open(&path, None);
        assert_eq!(list.sort, Sort::Name);
        for forward in [true, false] {
            list.step(forward);
            assert_eq!(list.current(), path);
        }
        Ok(())
    }

    #[test]
    fn natural_names_and_modified_times_preserve_selection() -> io::Result<()> {
        let dir = tempdir()?;
        let path = |name| dir.path().join(name);
        for (name, seconds) in [("10.png", 1), ("2.MOV", 2), ("1.jpg", 2)] {
            fs::File::create(path(name))?
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))?;
        }
        let selected = path("2.MOV");
        let mut list = Library::open(&selected, Some(Sort::Name));
        for (sort, expected) in [
            (Sort::Name, ["1.jpg", "2.MOV", "10.png"]),
            (Sort::ReverseName, ["10.png", "2.MOV", "1.jpg"]),
            (Sort::Oldest, ["10.png", "1.jpg", "2.MOV"]),
            (Sort::Newest, ["1.jpg", "2.MOV", "10.png"]),
        ] {
            assert_eq!(list.current(), selected);
            assert_eq!(list.sort, sort);
            for (item, name) in list.items.iter().zip(expected) {
                assert_eq!(item.path, path(name));
            }
            list.cycle();
        }
        assert_eq!(list.sort, Sort::Name);
        Ok(())
    }

    #[test]
    fn metadata_matches_supported_modes() {
        assert_eq!(Sort::from_metadata("name", false), Some(Sort::Name));
        assert_eq!(Sort::from_metadata("name", true), Some(Sort::ReverseName));
        assert_eq!(
            Sort::from_metadata("date_modified", false),
            Some(Sort::Oldest)
        );
        assert_eq!(
            Sort::from_metadata("date_modified", true),
            Some(Sort::Newest)
        );
        assert_eq!(Sort::from_metadata("size", true), None);
    }
}
