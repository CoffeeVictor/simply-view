# Simply View

Build a fast, keyboard-driven Linux viewer for local images and videos. Opening a file from Nautilus or the command line should show that exact file in one window and make the other media in its directory available immediately.

## Architecture

- Use Rust with one long-lived libmpv instance for playback and rendering. Reuse its FFmpeg decoders. Viewing files requires no encoding or transcoding.
- Keep directory ordering, settings and playback decisions in Rust, testable without a display. Isolate libmpv and GIO calls behind small adapters.
- Start loading the selected file without waiting for a full directory scan. Collect paths from the immediate directory only. Filter by extension case-insensitively and read modification times when needed. Avoid decoding every file or spawning a player per item.
- Target JPEG, PNG, WebP, MP4, MOV, MKV and WebM first. Actual video support depends on the codecs in the installed backend. Handle unreadable or unsupported files without trapping the user in an automatic retry loop.
- Provide a desktop entry accepting a single local file (`%f`) for Nautilus. Keep file paths intact, including spaces and non-ASCII characters.

## Playback contract

| Key | Behavior |
| --- | --- |
| `a` / `d` | Previous / next item in the same mixed list, even while looping a video |
| `r` | Toggle between looping the current video and advancing at its natural end |
| `s` | Toggle the image slideshow, retaining the last positive interval |
| `e` / `q` | Increase / decrease the image interval by 5 seconds. Reaching zero disables the slideshow |
| `t` | Cycle through the four sort modes for the current directory |
| `g` | Toggle the video progress bar and elapsed / total time together. Show by default and remember globally |

The initial image interval is 5 seconds. Keep the video and image policies independent. On each file change, cancel the old timer. Start a full countdown when a still image becomes visible and the slideshow is enabled. Otherwise hold the image indefinitely. Videos always use the video end rule. Ignore stale callbacks and distinguish natural completion from manual navigation so a keypress cannot advance twice. Override conflicting player shortcuts, especially `q`.

Proposed defaults for unspecified behavior are video looping on, slideshow off, and wraparound at both ends. After reaching zero, `s` resumes at 5 seconds. Use `Esc` to quit. Show setting changes briefly on screen.

## Ordering and persistence

- Persist video loop mode, slideshow enabled state and interval globally. Save changes promptly under the user's XDG config directory, outside media folders.
- Store explicit sort choices separately by absolute directory path. Support name A–Z, name Z–A, oldest modified first and newest modified first. Use filename as a deterministic tie-breaker. Reordering must keep the current file selected.
- Prefer the directory's explicit Simply View choice. Otherwise try the folder's saved Nautilus sort via GIO on each open. Fall back to A–Z if unavailable or unsupported. Never write Nautilus preferences or store an inferred sort as an explicit override.
- Nautilus metadata is best effort. Check `metadata::nautilus-icon-view-sort-by` and `metadata::nautilus-icon-view-sort-reversed`. Missing metadata or an unavailable desktop session must not block playback.

## Verification

Once the Rust crate exists, run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`. Use temporary media and isolated settings for tests.

- Open a middle item, navigate both ways across media types, and test empty, single-file and mixed directories.
- Test image → video → image with both video modes. Navigate just before a timer expires, toggle `r` during playback and check that `q` at 5 seconds stops the slideshow.
- Verify all four sorts, equal timestamps, missing Nautilus metadata and explicit overrides.
- Reopen across directories A → B → A. Set loop on, slideshow 10 seconds and Z–A in A. With no Nautilus metadata, B should inherit playback settings and use A–Z. Turn looping off in B. A should reopen with looping off, slideshow 10 seconds and Z–A.
- Smoke-test real playback and Nautilus double-click launching on a desktop. Headless decoding alone does not verify rendering or keyboard focus.
