mod library;
mod mpv;
mod progress;
mod settings;

use std::path::Path;
use std::time::{Duration, Instant};
use std::{env, fs};

use anyhow::{Context, Result, ensure};
use library::{Kind, Library, kind};
use mpv::{Event, Player};
use progress::Progress;
use settings::{Playback, Store};

const USAGE: &str = "Usage: simply-view FILE

a / d       Previous / next
r           Loop video or advance at end
s           Toggle image slideshow
e / q       Add / subtract 5 seconds (zero disables slideshow)
t           Cycle folder sort
v           Switch between automatic and software video decoding
i           Show active decoder and video output
g           Toggle video progress bar and time
Space       Pause / resume video
Left/Right  Seek 5 seconds
Left click  Jump to a point on the video progress bar
f           Toggle fullscreen
Esc         Quit";

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let Some(file) = args.next() else {
        println!("{USAGE}");
        return Ok(());
    };
    if file == "--help" || file == "-h" {
        println!("{USAGE}");
        return Ok(());
    }
    ensure!(args.next().is_none(), "{USAGE}");
    let path = std::path::absolute(&file)?;
    ensure!(path.is_file(), "Expected a local file: {}", path.display());
    ensure!(
        kind(&path).is_some(),
        "Unsupported file: {}",
        path.display()
    );
    // Resolve directory aliases but preserve the selected symlink, if any.
    let folder = fs::canonicalize(path.parent().unwrap())?;
    let path = folder.join(path.file_name().unwrap());
    let store = Store::new(&folder);
    let player = Player::new(false).context("Could not open the viewer window")?;
    let mut viewer = Viewer::open(player, &path, store)?;
    while viewer.tick(None)? {}
    Ok(())
}

struct Viewer {
    player: Player,
    library: Library,
    store: Store,
    prefs: Playback,
    entry: i64,
    visible: bool,
    deadline: Option<Instant>,
    progress: Progress,
}

impl Viewer {
    fn open(player: Player, selected: &Path, store: Store) -> Result<Self> {
        let (prefs, sort) = store.load().unwrap_or_else(|error| {
            eprintln!("Cannot read settings: {error}");
            Default::default()
        });
        player.set_decoder(prefs.software_decoding)?;
        // libmpv opens the window and decodes on its own threads while we scan.
        let entry = player.load(
            selected,
            kind(selected) == Some(Kind::Image) || prefs.loop_video,
        )?;
        let library = Library::open(selected, sort);
        Ok(Self {
            player,
            library,
            store,
            prefs,
            entry,
            visible: false,
            deadline: None,
            progress: Progress::default(),
        })
    }

    fn image(&self) -> bool {
        kind(self.library.current()) == Some(Kind::Image)
    }

    fn navigate(&mut self, forward: bool) -> Result<()> {
        self.progress.hide(&self.player)?;
        self.deadline = None;
        self.visible = false;
        self.library.step(forward);
        self.entry = self.player.load(
            self.library.current(),
            self.image() || self.prefs.loop_video,
        )?;
        Ok(())
    }

    fn reset_timer(&mut self) {
        self.deadline =
            (self.visible && self.image() && self.prefs.slideshow && self.library.has_neighbors())
                .then(|| Instant::now() + Duration::from_secs(self.prefs.seconds.into()));
    }

    fn key(&mut self, key: &str) -> Result<()> {
        let message = match key {
            "a" | "d" => return self.navigate(key == "d"),
            "progress" if !self.image() => {
                self.prefs.video_progress = !self.prefs.video_progress;
                self.refresh_progress()?;
                if self.prefs.video_progress {
                    "Progress on"
                } else {
                    "Progress off"
                }
                .into()
            }
            "decoder" if !self.image() => {
                let software = !self.prefs.software_decoding;
                if self.player.set_decoder(software).is_err() {
                    return self.player.show("Could not change video decoder");
                }
                self.prefs.software_decoding = software;
                if software {
                    "Decoding · software"
                } else {
                    "Decoding · automatic"
                }
                .into()
            }
            "info" if !self.image() => {
                return self
                    .player
                    .command(&["show-text", &self.player.video_info(), "5000"]);
            }
            "r" => {
                self.prefs.loop_video = !self.prefs.loop_video;
                if !self.image() {
                    self.player.set_loop(self.prefs.loop_video)?;
                }
                if self.prefs.loop_video {
                    "Video · loop"
                } else {
                    "Video · play next"
                }
                .into()
            }
            "s" | "e" | "q" => {
                if key == "s" {
                    self.prefs.slideshow = !self.prefs.slideshow;
                } else {
                    self.prefs.adjust(key == "e");
                }
                self.reset_timer();
                let status = if self.prefs.slideshow { "on" } else { "off" };
                format!("Slideshow {status} · {} s", self.prefs.seconds)
            }
            "t" => {
                self.library.cycle();
                self.library.sort.label().to_owned()
            }
            "pause" if !self.image() && self.visible => {
                return self.player.command(&["cycle", "pause"]);
            }
            "back" | "forward" if !self.image() && self.visible => {
                let offset = if key == "back" { "-5" } else { "5" };
                return self.seek(offset, "relative+exact");
            }
            _ => return Ok(()),
        };
        if let Err(error) = self
            .store
            .save(self.prefs, (key == "t").then_some(self.library.sort))
        {
            eprintln!("Cannot save settings: {error}");
            self.player.show("Could not save settings")?;
        } else {
            self.player.show(&message)?;
        }
        Ok(())
    }

    fn seek(&self, seconds: &str, mode: &str) -> Result<()> {
        if self.player.command(&["seek", seconds, mode]).is_err() {
            self.player.show("Cannot seek in this video")?;
        }
        Ok(())
    }

    fn refresh_progress(&mut self) -> Result<()> {
        if self.visible && self.prefs.video_progress && !self.image() {
            self.progress.update(&self.player)
        } else {
            self.progress.hide(&self.player)
        }
    }

    fn tick(&mut self, max_wait: Option<Duration>) -> Result<bool> {
        let remaining = self
            .deadline
            .or(self.progress.next_update)
            .map(|t| t.saturating_duration_since(Instant::now()));
        let timeout = remaining.into_iter().chain(max_wait).min();
        let event = self.player.wait(timeout);
        self.handle(event)
    }

    fn handle(&mut self, event: Event) -> Result<bool> {
        match event {
            Event::Quit => return Ok(false),
            Event::Key(key) => self.key(&key)?,
            Event::Click(x, y) => {
                if let Some(target) = self.progress.seek_target(&self.player, x, y) {
                    self.seek(&target.to_string(), "absolute+exact")?;
                }
            }
            Event::Visible(id) if id == self.entry => {
                if !self.visible {
                    self.visible = true;
                    self.reset_timer();
                }
                self.refresh_progress()?;
            }
            Event::Refresh => self.refresh_progress()?,
            Event::Idle
                if self
                    .progress
                    .next_update
                    .is_some_and(|t| t <= Instant::now()) =>
            {
                self.refresh_progress()?;
            }
            Event::Idle if self.deadline.is_some_and(|t| t <= Instant::now()) => {
                self.navigate(true)?
            }
            Event::End(id) if id == self.entry && self.visible && !self.image() => {
                // Normally mpv handles looping internally. Check the policy
                // again in case the user toggled it at the end of the file.
                if self.prefs.loop_video {
                    self.progress.hide(&self.player)?;
                    self.visible = false;
                    self.entry = self.player.load(self.library.current(), true)?;
                } else {
                    self.navigate(true)?;
                }
            }
            Event::Failed(id) | Event::End(id) if id == self.entry => {
                self.progress.hide(&self.player)?;
                self.visible = false;
                self.deadline = None;
                eprintln!("Cannot play {}", self.library.current().display());
                self.player.show("Cannot play file · A / D to navigate")?;
            }
            _ => {}
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
