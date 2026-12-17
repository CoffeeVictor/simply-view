use super::*;
use library::Sort;
use std::process::Command;
use tempfile::tempdir;

fn store(root: &Path, folder: &str) -> Store {
    Store::at(&root.join(folder), root.join("config"))
}

#[test]
fn settings_follow_the_user_and_sort_follows_the_directory() -> Result<()> {
    let dir = tempdir()?;
    let a = || store(dir.path(), "câmera A");
    let b = || store(dir.path(), "B");
    let mut prefs = Playback {
        slideshow: true,
        seconds: 10,
        ..Default::default()
    };
    a().save(prefs, None)?;
    a().save(prefs, Some(Sort::ReverseName))?;
    assert_eq!(b().load()?, (prefs, None));
    prefs.loop_video = false;
    b().save(prefs, None)?;
    assert_eq!(a().load()?, (prefs, Some(Sort::ReverseName)));
    Ok(())
}

#[test]
fn bad_settings_are_preserved() -> Result<()> {
    let dir = tempdir()?;
    let file = dir.path().join("settings.json");
    fs::write(&file, b"{broken")?;
    let store = Store::at(dir.path(), dir.path().to_owned());
    assert!(store.load().is_err());
    assert!(store.save(Playback::default(), Some(Sort::Name)).is_err());
    assert_eq!(fs::read(file)?, b"{broken");
    Ok(())
}

impl Viewer {
    fn until(&mut self, condition: impl Fn(&Self) -> bool) -> Result<()> {
        let stop = Instant::now() + Duration::from_secs(3);
        while !condition(self) {
            let remaining = stop
                .checked_duration_since(Instant::now())
                .context("timed out waiting for playback")?;
            ensure!(self.tick(Some(remaining))?, "unexpected quit");
        }
        Ok(())
    }

    // Send a key through libmpv's actual input bindings.
    fn press(&mut self, key: &str) -> Result<()> {
        self.player.command(&["keypress", key])?;
        let stop = Instant::now() + Duration::from_secs(2);
        loop {
            let remaining = stop
                .checked_duration_since(Instant::now())
                .context("key not received")?;
            let event = self.player.wait(Some(remaining));
            let received = matches!(event, Event::Key(_));
            ensure!(self.handle(event)?, "unexpected quit");
            if received {
                return Ok(());
            }
        }
    }
}

fn fixture(path: &Path, video: bool) -> Result<()> {
    let mut command = Command::new("ffmpeg");
    command.args([
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=96x64:rate=20",
    ]);
    if video {
        command.args(["-t", "0.45", "-c:v", "mpeg4"]);
    } else {
        command.args(["-frames:v", "1"]);
    }
    ensure!(
        command.arg(path).status()?.success(),
        "cannot create fixture"
    );
    Ok(())
}

#[test]
fn mixed_playback_and_shortcuts() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let first = root.join("1 photo 'São'.png");
    let clip = root.join("2.mp4");
    let last = root.join("3.JPG");
    fixture(&first, false)?;
    fixture(&clip, true)?;
    fixture(&last, false)?;
    let mut v = Viewer::open(Player::new(true)?, &first, store(root, ""))?;
    v.until(|v| v.visible)?;
    assert!(v.deadline.is_none());
    v.press("s")?;
    assert!(v.deadline.is_some());
    v.press("e")?;
    assert_eq!(v.prefs.seconds, 10);
    v.press("s")?;
    assert!(v.deadline.is_none());
    v.press("s")?;
    assert_eq!(v.prefs.seconds, 10);
    v.press("q")?;
    v.press("q")?;
    assert!(!v.prefs.slideshow);
    assert!(v.deadline.is_none());
    v.press("s")?;
    assert_eq!(v.prefs.seconds, 5);
    // Expire the image timer without sleeping for five seconds.
    let first_id = v.entry;
    v.deadline = Some(Instant::now());
    v.until(|v| v.visible && v.library.current() == clip)?;
    assert!(v.deadline.is_none());
    v.handle(Event::End(first_id))?;
    let clip_id = v.entry;
    let stop = Instant::now() + Duration::from_millis(670);
    while let Some(left) = stop.checked_duration_since(Instant::now()) {
        v.tick(Some(left))?;
    }
    assert_eq!(v.entry, clip_id, "video should be looping");
    v.press("SPACE")?;
    v.press("LEFT")?;
    v.press("SPACE")?;
    v.press("r")?;
    v.until(|v| v.visible && v.library.current() == last)?;
    assert!(v.deadline.is_some());
    v.press("t")?;
    assert_eq!(v.library.current(), last);
    assert_eq!(v.library.sort, Sort::ReverseName);
    v.press("a")?;
    v.until(|v| v.visible)?;
    assert_eq!(v.library.current(), first);
    v.press("d")?;
    v.until(|v| v.visible)?;
    assert_eq!(v.library.current(), last);
    let (prefs, sort) = store(root, "").load()?;
    assert_eq!(prefs, v.prefs);
    assert_eq!(sort, Some(Sort::ReverseName));
    v.player.command(&["keypress", "ESC"])?;
    let stop = Instant::now() + Duration::from_secs(2);
    while v.tick(Some(
        stop.checked_duration_since(Instant::now())
            .context("Esc did not quit")?,
    ))? {}
    Ok(())
}

#[test]
fn rapid_replacements_ignore_old_timers_and_errors() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let first = root.join("a.png");
    let bad = root.join("b.mp4");
    let third = root.join("c.png");
    fixture(&first, false)?;
    fs::write(&bad, b"broken")?;
    fs::copy(&first, &third)?;
    let mut v = Viewer::open(Player::new(true)?, &first, store(root, ""))?;
    v.until(|v| v.visible)?;
    v.key("s")?;
    let old = v.entry;
    v.deadline = Some(Instant::now());
    v.key("d")?;
    v.handle(Event::Idle)?;
    assert_eq!(v.library.current(), bad);
    let broken_id = v.entry;
    let stop = Instant::now() + Duration::from_secs(2);
    loop {
        let left = stop
            .checked_duration_since(Instant::now())
            .context("no error for broken video")?;
        let event = v.player.wait(Some(left));
        let failed = event == Event::Failed(broken_id);
        v.handle(event)?;
        if failed {
            break;
        }
    }
    assert!(v.deadline.is_none());
    assert_eq!(v.entry, broken_id);
    v.key("d")?;
    v.handle(Event::Visible(old))?;
    v.handle(Event::Failed(broken_id))?;
    assert!(!v.visible);
    assert!(v.deadline.is_none());
    for _ in 0..10 {
        v.key("a")?;
        v.key("d")?;
    }
    v.until(|v| v.visible)?;
    assert_eq!(v.library.current(), third);
    assert!(v.deadline.is_some());
    Ok(())
}

#[test]
#[ignore = "requires a desktop or SDL_VIDEODRIVER=offscreen"]
fn windowed_slideshow() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let first = root.join("a.png");
    let clip = root.join("b.mp4");
    let third = root.join("c.jpg");
    fixture(&first, false)?;
    fixture(&clip, true)?;
    fixture(&third, false)?;
    let mut v = Viewer::open(Player::new(false)?, &first, store(root, ""))?;
    v.until(|v| v.visible)?;
    v.press("r")?;
    v.press("s")?;
    let start = Instant::now();
    let limit = start + Duration::from_secs(8);
    while v.library.current() == first {
        v.tick(Some(
            limit
                .checked_duration_since(Instant::now())
                .context("slideshow stalled")?,
        ))?;
    }
    assert!(start.elapsed() >= Duration::from_millis(4900));
    assert_eq!(v.library.current(), clip);
    v.until(|v| v.visible && v.library.current() == third)?;
    assert!(v.deadline.is_some());
    Ok(())
}

#[test]
fn switch_decoder_on_current_video_and_remember_across_folders() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let clip = root.join("scene.mp4");
    fixture(&clip, true)?;
    let mut v = Viewer::open(Player::new(true)?, &clip, store(root, ""))?;
    v.until(|v| v.visible)?;
    let entry = v.entry;
    assert_eq!(v.player.property(c"hwdec"), "auto-safe");
    v.press("SPACE")?;
    v.press("v")?;
    assert!(v.prefs.software_decoding);
    assert_eq!(v.player.property(c"hwdec"), "no");
    assert_eq!(v.player.property(c"pause"), "yes");
    assert_eq!(v.entry, entry);
    assert_eq!(v.library.current(), clip);
    assert_eq!(store(root, "second").load()?.0, v.prefs);
    v.press("i")?;
    v.until(|v| v.player.video_info().contains("Decoder: software"))?;
    drop(v);

    let second = root.join("second");
    fs::create_dir(&second)?;
    let next = second.join("next.mp4");
    fs::copy(&clip, &next)?;
    let mut v = Viewer::open(Player::new(true)?, &next, store(root, "second"))?;
    v.until(|v| v.visible)?;
    assert!(v.prefs.software_decoding);
    assert_eq!(v.player.property(c"hwdec"), "no");
    assert!(v.player.video_info().contains("Decoder: software"));
    v.press("v")?;
    assert_eq!(v.player.property(c"hwdec"), "auto-safe");
    assert!(!v.prefs.software_decoding);
    assert!(!store(root, "").load()?.0.software_decoding);
    Ok(())
}

#[test]
fn existing_settings_keep_automatic_decoding() -> Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("settings.json"),
        r#"{"playback":{"loop_video":false,"slideshow":true,"seconds":15}}"#,
    )?;
    let (prefs, _) = Store::at(dir.path(), dir.path().to_owned()).load()?;
    assert!(!prefs.software_decoding);
    assert!(prefs.video_progress);
    assert!(prefs.slideshow);
    assert_eq!(prefs.seconds, 15);
    assert!(!prefs.loop_video);
    Ok(())
}

#[test]
fn progress_tracks_pause_seek_toggle_and_file_changes() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let clip = root.join("demo.mp4");
    let image = root.join("photo.png");
    fixture(&image, false)?;
    long_video(&clip)?;
    let mut v = Viewer::open(Player::new(true)?, &clip, store(root, ""))?;
    v.until(|v| v.visible && v.progress.next_update.is_some())?;
    v.press("SPACE")?;
    v.until(|v| v.progress.next_update.is_none())?;
    v.player.command(&["seek", "15", "absolute+exact"])?;
    v.until(|v| {
        v.progress
            .overlay()
            .is_some_and(|s| s.contains("0:15") && s.contains("2:27"))
    })?;
    assert!(v.progress.next_update.is_none());
    v.press("g")?;
    assert!(v.progress.overlay().is_none());
    assert!(!store(root, "other").load()?.0.video_progress);
    v.press("g")?;
    assert!(v.progress.overlay().is_some());
    assert_eq!(v.player.property(c"pause"), "yes");
    v.press("SPACE")?;
    v.until(|v| v.progress.next_update.is_some())?;
    v.press("d")?;
    assert!(v.progress.overlay().is_none());
    v.until(|v| v.visible && v.image())?;
    assert!(v.progress.next_update.is_none());
    v.press("a")?;
    v.until(|v| v.progress.overlay().is_some())?;
    assert!(v.progress.overlay().unwrap().contains("0:00"));
    Ok(())
}

fn long_video(clip: &Path) -> Result<()> {
    let result = Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=size=640x360:rate=5",
            "-t",
            "147",
            "-c:v",
            "mpeg4",
        ])
        .arg(clip)
        .status()?;
    assert!(result.success());
    Ok(())
}

#[test]
#[ignore = "requires a desktop or SDL_VIDEODRIVER=offscreen"]
fn windowed_click_to_seek() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let clip = root.join("demo.mp4");
    long_video(&clip)?;
    let mut v = Viewer::open(Player::new(false)?, &clip, store(root, ""))?;
    v.until(|v| v.visible && v.progress.next_update.is_some())?;
    v.press("SPACE")?;
    v.until(|v| v.progress.next_update.is_none())?;
    let w = v.player.number(c"osd-width").unwrap();
    let h = v.player.number(c"osd-height").unwrap();
    let (middle, y) = v.progress.track_point(0.5, w, h);
    let (end, _) = v.progress.track_point(1.0, w, h);
    v.player.command(&["mouse", &middle, &y, "0"])?;
    v.until(|v| v.progress.overlay().is_some_and(|s| s.contains("1:13")))?;
    let paused_at = v.player.number(c"time-pos").unwrap();
    assert!((paused_at - 73.5).abs() < 0.6);
    assert_eq!(v.player.property(c"pause"), "yes");

    // Process a click with the overlay hidden, then use the next key as a barrier.
    v.press("g")?;
    v.player.command(&["mouse", &end, &y, "0"])?;
    v.press("g")?;
    assert_eq!(v.player.number(c"time-pos"), Some(paused_at));
    v.player.command(&["mouse", &end, &y, "0"])?;
    v.until(|v| v.player.number(c"time-pos").is_some_and(|t| t > 146.0))?;
    assert_eq!(v.player.property(c"pause"), "yes");

    v.press("SPACE")?;
    v.player.command(&["mouse", &middle, &y, "0"])?;
    v.until(|v| {
        v.player
            .number(c"time-pos")
            .is_some_and(|t| (t - 73.5).abs() < 1.0)
    })?;
    assert_eq!(v.player.property(c"pause"), "no");
    Ok(())
}
