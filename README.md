# Simply View

Open one local image or video and browse the rest of its folder in a single window. Simply View uses Rust for navigation and settings, and libmpv for decoding, rendering and audio.

## Run or install

On Arch or Omarchy the packages are `rust`, `pkgconf`, `glib2`, `mpv` and `desktop-file-utils`. Tests also use `ffmpeg` to generate temporary media.

To try the app from the project directory, pass a single file.

```sh
cargo run --release -- "/path/to/a photo.jpg"
```

Run **one** of these commands for Nautilus integration.

| Command | Effect |
| --- | --- |
| `./install.sh` | Install for your user and add Simply View to **Open With** |
| `./install.sh --default` | Also make Simply View the double-click handler for all listed image and video types |

Both install the binary in `~/.local/bin` and the desktop entry under `$XDG_DATA_HOME/applications` (normally `~/.local/share/applications`). Run again to update. No sudo required.

## Controls

| Key | Action |
| --- | --- |
| **a** / **d** | Previous / next file, wrapping at the ends |
| **r** | Switch between looping videos and moving on at the end |
| **s** | Toggle the image slideshow |
| **e** / **q** | Increase / decrease the slideshow interval in five-second steps |
| **t** | Cycle name A–Z, name Z–A, oldest modified first, newest modified first |
| **v** | Switch between automatic and software decoding during a video |
| **i** | Show the active video decoder, codec, output and dropped frame count |
| **g** | Show or hide the video progress bar and elapsed / total time |
| **Left click on the progress bar** | Jump to that point in the video, keeping playback paused if already paused |
| **Space** | Pause or resume video |
| **←** / **→** | Seek back or forward five seconds |
| **f** | Toggle fullscreen |
| **Esc** | Close the viewer |

Videos loop by default. The slideshow starts off with a five-second interval. Pressing **s** keeps the chosen interval between toggles. Reducing it to zero disables the slideshow and resets the next interval to five seconds. Changing the interval while the slideshow is off leaves it off.

Video progress is visible by default along the bottom of the window. Press **g** during a video to toggle the bar and timer together. The viewer remembers this setting across folders and restarts. Images never show the progress overlay.

The slideshow only counts down on images. A video reached by slideshow will loop until you navigate or press **r**. After a video advances to a photo, the photo gets its own full interval. Animated GIFs follow the image rule.

## Troubleshooting video artifacts

If pixels from a previous frame linger, press **i** during playback to see the active decoder. Automatic mode uses hardware decoding when available and can also select software. Press **v** to switch to software decoding, then replay the same scene. Press **i** again to confirm the active decoder. The choice persists across folders and restarts. Software decoding can use more CPU.

If both modes show the same artifacts, compare the same scene paused and playing. Note the decoder and output shown by **i**. Software decoding still uses the current video output to display frames.

## Folders and settings

The app scans the selected file's immediate directory once per launch. It recognizes JPG, JPEG, PNG, WebP, BMP, AVIF, GIF, MP4, M4V, MOV, MKV, WebM and AVI extensions. Codec support depends on the installed mpv and FFmpeg build. If a file fails, use **a** or **d** to keep browsing.

An explicit **t** choice is saved for that directory. Otherwise the app tries Nautilus folder metadata through GIO and falls back to A–Z. It reads the stored order when opening a folder. Later changes in Nautilus require reopening the viewer. Playback settings apply across directories.

Settings live in `$XDG_CONFIG_HOME/simply-view/settings.json` (normally `~/.config/simply-view/settings.json`). Remove a directory's entry from `folders` while the viewer is closed to follow Nautilus again.

## Verify

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test windowed_ -- --ignored --test-threads=1
```

The last command opens windows to test click-to-seek and slideshow playback. On systems with an offscreen SDL renderer, prefix that command with `SDL_VIDEODRIVER=offscreen` to run without a desktop.
