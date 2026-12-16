use anyhow::Result;
use gio::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

use crate::library::Sort;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    pub loop_video: bool,
    pub slideshow: bool,
    pub seconds: u32,
    pub software_decoding: bool,
    pub video_progress: bool,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            loop_video: true,
            slideshow: false,
            seconds: 5,
            software_decoding: false,
            video_progress: true,
        }
    }
}

impl Playback {
    pub fn adjust(&mut self, increase: bool) {
        if increase {
            self.seconds = self.seconds.saturating_add(5);
        } else if self.seconds <= 5 {
            self.seconds = 5;
            self.slideshow = false;
        } else {
            self.seconds -= 5;
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    playback: Playback,
    folders: BTreeMap<String, Sort>,
}

pub struct Store {
    directory: PathBuf,
    folder_uri: String,
}

impl Store {
    pub fn new(folder: &Path) -> Self {
        Self::at(folder, gio::glib::user_config_dir().join("simply-view"))
    }

    pub fn at(folder: &Path, directory: PathBuf) -> Self {
        Self {
            directory,
            folder_uri: gio::File::for_path(folder).uri().to_string(),
        }
    }

    fn read(&self) -> Result<Settings> {
        match fs::read(self.directory.join("settings.json")) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn load(&self) -> Result<(Playback, Option<Sort>)> {
        let mut s = self.read()?;
        if s.playback.seconds == 0 {
            s.playback.adjust(false);
        }
        Ok((s.playback, s.folders.get(&self.folder_uri).copied()))
    }

    pub fn save(&self, playback: Playback, sort: Option<Sort>) -> Result<()> {
        fs::create_dir_all(&self.directory)?;
        // Merge with other viewer windows and atomically replace the file.
        let lock = fs::File::create(self.directory.join("settings.lock"))?;
        lock.lock()?;
        let mut s = self.read()?;
        if let Some(sort) = sort {
            s.folders.insert(self.folder_uri.clone(), sort);
        } else {
            s.playback = playback;
        }
        let mut tmp = NamedTempFile::new_in(&self.directory)?;
        serde_json::to_writer_pretty(&mut tmp, &s)?;
        tmp.persist(self.directory.join("settings.json"))?;
        Ok(())
    }
}
