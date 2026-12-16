use std::time::{Duration, Instant};

use anyhow::Result;

use crate::mpv::Player;

#[derive(Default)]
pub struct Progress {
    pub next_update: Option<Instant>,
    last: Option<String>,
}

impl Progress {
    pub fn hide(&mut self, player: &Player) -> Result<()> {
        self.next_update = None;
        if self.last.take().is_some() {
            player.command(&["osd-overlay", "1", "none", ""])?;
        }
        Ok(())
    }

    pub fn update(&mut self, player: &Player) -> Result<()> {
        let position = player.number(c"time-pos").unwrap_or(0.0);
        let total = player.number(c"duration").filter(|d| *d > 0.0);
        let width = player.number(c"osd-width").unwrap_or_default();
        let height = player.number(c"osd-height").unwrap_or_default();
        let aspect = if width > 0.0 && height > 0.0 {
            width / height
        } else {
            16.0 / 9.0
        };
        // Keep the timer legible in short windows and leave room in portrait mode.
        let height = if height > 0.0 {
            height.clamp(500.0, 720.0)
        } else {
            720.0
        };
        let canvas_h = height.max(340.0 / aspect).round() as i32;
        let canvas_w = (canvas_h as f64 * aspect).round() as i32;
        let overlay = render(position, total, canvas_w, canvas_h);
        if self.last.as_ref() != Some(&overlay) {
            player.command(&[
                "osd-overlay",
                "1",
                "ass-events",
                &overlay,
                "0",
                &canvas_h.to_string(),
            ])?;
            self.last = Some(overlay);
        }
        self.next_update = (player.property(c"pause") != "yes")
            .then(|| Instant::now() + Duration::from_millis(100));
        Ok(())
    }
}

fn clock(seconds: u64) -> String {
    let minutes = seconds / 60;
    if minutes >= 60 {
        format!("{}:{:02}:{:02}", minutes / 60, minutes % 60, seconds % 60)
    } else {
        format!("{minutes}:{:02}", seconds % 60)
    }
}

// libmpv scales the ASS canvas to the window.
// Put the background, track, thumb and text in one overlay so they update together.
fn render(position: f64, total: Option<f64>, canvas: i32, height: i32) -> String {
    let elapsed = clock(position as u64);
    let duration = total.map_or_else(|| "--:--".into(), |d| clock(d.round() as u64));
    let fraction = total.map_or(0.0, |d| (position / d).clamp(0.0, 1.0));
    let top = height - 66;
    let center = top + 22;
    let bar_y = center - 2;
    let width = (canvas - 32).clamp(220, 680);
    let left = (canvas - width) / 2;
    let right = left + width;
    let start = left + 20;
    // Reserve both times at their full width, even in the first minute.
    let end = right - 54 - 22 * duration.len().max(elapsed.len()) as i32;
    let thumb = start + ((end - start) as f64 * fraction).round() as i32;
    let text_x = right - 17;
    let corner = width - 12;
    let mut ass = format!(
        r"{{\an7\pos({left},{top})\bord0\shad0\1c&H171310&\1a&H32&\p1}}m 12 0 l {corner} 0 b {width} 0 {width} 0 {width} 12 l {width} 32 b {width} 44 {width} 44 {corner} 44 l 12 44 b 0 44 0 44 0 32 l 0 12 b 0 0 0 0 12 0"
    );
    for (x, color) in [(end, "777572"), (thumb, "FFFFFF")] {
        let length = x - start;
        if length > 0 {
            ass.push_str(&format!(
                r"
{{\an7\pos({start},{bar_y})\bord0\shad0\1c&H{color}&\p1}}m 0 0 l {length} 0 {length} 4 0 4"
            ));
        }
    }
    ass.push_str(&format!(
        r"
{{\an5\pos({thumb},{center})\bord0\shad0\1c&HFFFFFF&\p1}}m 5 0 b 8 0 10 2 10 5 10 8 8 10 5 10 2 10 0 8 0 5 0 2 2 0 5 0
{{\an6\pos({text_x},{center})\bord0\shad0\fs22\fnDejaVu Sans\1c&HFFFFFF&}}{elapsed} {{\1c&HD4D0CE&}}/ {duration}"
    ));
    ass
}

#[cfg(test)]
impl Progress {
    pub fn overlay(&self) -> Option<&str> {
        self.last.as_deref()
    }
}

#[test]
fn timestamps_and_unknown_duration() {
    assert_eq!(clock(0), "0:00");
    assert_eq!(clock(147), "2:27");
    assert_eq!(clock(3723), "1:02:03");
    assert!(render(15.0, None, 405, 720).contains("--:--"));
}
