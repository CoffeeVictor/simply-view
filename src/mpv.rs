//! The small subset of libmpv's client.h needed by the viewer.
use std::ffi::{CStr, CString, OsStr, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

#[repr(C)]
struct RawEvent {
    id: c_int,
    error: c_int,
    userdata: u64,
    data: *const c_void,
}

#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
    entry: i64,
    insert_id: i64,
    insert_count: c_int,
}

#[repr(C)]
struct Message {
    count: c_int,
    args: *const *const c_char,
}

type Handle = *mut c_void;

#[link(name = "mpv")]
unsafe extern "C" {
    fn mpv_create() -> Handle;
    fn mpv_initialize(ctx: Handle) -> c_int;
    fn mpv_set_option_string(ctx: Handle, name: *const c_char, value: *const c_char) -> c_int;
    fn mpv_command(ctx: Handle, args: *const *const c_char) -> c_int;
    fn mpv_get_property_string(ctx: Handle, name: *const c_char) -> *mut c_char;
    fn mpv_free(data: *mut c_void);
    fn mpv_observe_property(ctx: Handle, id: u64, name: *const c_char, format: c_int) -> c_int;
    fn mpv_get_property(
        ctx: Handle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int;
    fn mpv_wait_event(ctx: Handle, timeout: f64) -> *const RawEvent;
    fn mpv_error_string(code: c_int) -> *const c_char;
    fn mpv_terminate_destroy(ctx: Handle);
}

fn check(code: c_int) -> Result<()> {
    if code < 0 {
        // libmpv owns this static, NUL-terminated description.
        let description = unsafe { CStr::from_ptr(mpv_error_string(code)) };
        bail!("mpv: {}", description.to_string_lossy());
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Key(String),
    Click(f64, f64),
    Visible(i64),
    End(i64),
    Failed(i64),
    Refresh,
    Quit,
    Idle,
    Other,
}

pub struct Player {
    handle: Handle,
    playing: i64,
}

impl Drop for Player {
    fn drop(&mut self) {
        // This is the only owner, including on initialization failure.
        unsafe { mpv_terminate_destroy(self.handle) }
    }
}

const BINDINGS: &str = "
a repeatable script-message a
d repeatable script-message d
r script-message r
s script-message s
e script-message e
q script-message q
t script-message t
v script-message decoder
i script-message info
g script-message progress
MBTN_LEFT script-message seek-click ${mouse-pos/x} ${mouse-pos/y}
SPACE script-message pause
LEFT repeatable script-message back
RIGHT repeatable script-message forward
f cycle fullscreen
ESC quit
CLOSE_WIN quit
";

impl Player {
    pub fn new(headless: bool) -> Result<Self> {
        let handle = unsafe { mpv_create() };
        ensure!(!handle.is_null(), "Cannot create libmpv player");
        let player = Self {
            handle,
            playing: -1,
        };
        for (name, value) in [
            ("input-vo-keyboard", "yes"),
            ("input-default-bindings", "no"),
            ("load-scripts", "no"),
            ("osc", "no"),
            ("image-display-duration", "inf"),
            ("auto-window-resize", "no"),
            ("title", "Simply View — ${filename}"),
            ("wayland-app-id", "simply-view"),
            ("osd-font-size", "28"),
            ("osd-align-y", "bottom"),
            ("osd-align-x", "center"),
            ("osd-margin-y", "110"),
            ("osd-on-seek", "no"),
        ] {
            player.option(name, value)?;
        }
        if headless {
            player.option("vo", "null")?;
            player.option("ao", "null")?;
        } else {
            // NVIDIA's Vulkan driver can register the same Wayland color surface
            // twice when mpv recreates its swapchain (mpv-player/mpv#18868).
            if std::env::var_os("WAYLAND_DISPLAY").is_some()
                && Path::new("/proc/driver/nvidia/version").exists()
            {
                player.option("gpu-api", "opengl")?;
            }
            player.option("force-window", "immediate")?;
        }
        check(unsafe { mpv_initialize(handle) })?;
        // MPV_FORMAT_NONE requests notifications without a value payload.
        for name in [c"pause", c"osd-dimensions"] {
            check(unsafe { mpv_observe_property(handle, 0, name.as_ptr(), 0) })?;
        }
        player.command(&["define-section", "viewer", BINDINGS, "force"])?;
        player.command(&["enable-section", "viewer"])?;
        Ok(player)
    }

    fn option(&self, name: &str, value: &str) -> Result<()> {
        let key = CString::new(name)?;
        let val = CString::new(value)?;
        check(unsafe { mpv_set_option_string(self.handle, key.as_ptr(), val.as_ptr()) })
            .with_context(|| format!("Setting {name} to {value}"))
    }

    pub fn command(&self, args: &[&str]) -> Result<()> {
        let args: Vec<_> = args.iter().map(OsStr::new).collect();
        self.run(&args)
    }

    fn run(&self, args: &[&OsStr]) -> Result<()> {
        // Pass arguments separately. A path is never parsed as command text.
        let strings = args
            .iter()
            .map(|s| CString::new(s.as_bytes()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut argv: Vec<_> = strings.iter().map(|s| s.as_ptr()).collect();
        argv.push(ptr::null());
        check(unsafe { mpv_command(self.handle, argv.as_ptr()) })
            .with_context(|| format!("Running {:?}", args[0]))
    }

    pub fn load(&self, path: &Path, looping: bool) -> Result<i64> {
        self.set_loop(looping)?;
        self.command(&["set", "pause", "no"])?;
        self.run(&[
            OsStr::new("loadfile"),
            path.as_os_str(),
            OsStr::new("replace"),
        ])?;
        // loadfile replaces the playlist synchronously, but decoding and
        // notifications from the previous entry can still be in flight.
        const MPV_FORMAT_INT64: c_int = 4;
        let mut id = 0i64;
        check(unsafe {
            mpv_get_property(
                self.handle,
                c"playlist/0/id".as_ptr(),
                MPV_FORMAT_INT64,
                ptr::from_mut(&mut id).cast(),
            )
        })?;
        Ok(id)
    }

    pub fn set_loop(&self, enabled: bool) -> Result<()> {
        self.command(&["set", "loop-file", if enabled { "inf" } else { "no" }])
    }

    pub fn set_decoder(&self, software: bool) -> Result<()> {
        self.command(&["set", "hwdec", if software { "no" } else { "auto-safe" }])
    }

    pub fn property(&self, name: &CStr) -> String {
        // libmpv allocates a fresh string on success. Copy it before freeing it.
        unsafe {
            let value = mpv_get_property_string(self.handle, name.as_ptr());
            if value.is_null() {
                return "unavailable".into();
            }
            let text = CStr::from_ptr(value).to_string_lossy().into_owned();
            mpv_free(value.cast());
            text
        }
    }

    pub fn number(&self, name: &CStr) -> Option<f64> {
        const MPV_FORMAT_DOUBLE: c_int = 5;
        let mut number = 0.0_f64;
        // MPV_FORMAT_DOUBLE writes one double to the supplied pointer.
        let status = unsafe {
            mpv_get_property(
                self.handle,
                name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                ptr::from_mut(&mut number).cast(),
            )
        };
        (status >= 0 && number.is_finite()).then_some(number)
    }

    pub fn video_info(&self) -> String {
        let active = self.property(c"hwdec-current");
        let decoder = if active == "no" { "software" } else { &active };
        format!(
            "{} · Decoder: {decoder} · Output: {}\nDropped frames: {}",
            self.property(c"video-format"),
            self.property(c"current-vo"),
            self.property(c"frame-drop-count"),
        )
    }

    pub fn show(&self, message: &str) -> Result<()> {
        self.command(&["show-text", message, "1400"])
    }

    pub fn wait(&mut self, timeout: Option<Duration>) -> Event {
        // Event data is owned by libmpv until the next wait. Match client.h
        // event IDs before accessing their payload, copying all returned data.
        unsafe {
            let event = &*mpv_wait_event(self.handle, timeout.map_or(-1., |d| d.as_secs_f64()));
            match event.id {
                0 => Event::Idle,
                1 => Event::Quit,
                6 => {
                    // START_FILE
                    self.playing = *event.data.cast::<i64>();
                    Event::Other
                }
                7 => {
                    // END_FILE
                    let end = &*event.data.cast::<EndFile>();
                    match end.reason {
                        0 => Event::End(end.entry),
                        4 | 5 => Event::Failed(end.entry),
                        _ => Event::Other, // manual stop, replacement or quit
                    }
                }
                16 => {
                    // CLIENT_MESSAGE
                    let msg = &*event.data.cast::<Message>();
                    let arg = |i| CStr::from_ptr(*msg.args.add(i));
                    match msg.count {
                        1 => Event::Key(arg(0).to_string_lossy().into_owned()),
                        3 if arg(0) == c"seek-click" => {
                            // Capture both coordinates in the binding before the pointer moves.
                            let coordinate = |i| arg(i).to_str().ok()?.parse::<f64>().ok();
                            match (coordinate(1), coordinate(2)) {
                                (Some(x), Some(y)) => Event::Click(x, y),
                                _ => Event::Other,
                            }
                        }
                        _ => Event::Other,
                    }
                }
                21 => Event::Visible(self.playing), // PLAYBACK_RESTART
                22 => Event::Refresh,               // PROPERTY_CHANGE
                _ => Event::Other,
            }
        }
    }
}
