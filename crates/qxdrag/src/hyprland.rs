//! Asking the running Hyprland, over its control socket.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use crate::json::Json;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(self, (x, y): (f64, f64)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// The cell of a grid laid over it that holds a point inside it. A terminal's padding makes
    /// this a little off towards the far edges, never by a whole cell.
    pub fn cell(self, at: (f64, f64), columns: u16, rows: u16) -> Option<(u16, u16)> {
        if !self.contains(at) {
            return None;
        }
        let of = |from: f64, size: f64, count: u16| {
            ((from / size * f64::from(count)) as u16).min(count.saturating_sub(1))
        };
        Some((of(at.0 - self.x, self.w, columns), of(at.1 - self.y, self.h, rows)))
    }
}

pub struct Hyprland {
    socket: PathBuf,
}

impl Hyprland {
    /// The one this process runs under.
    pub fn running() -> Option<Self> {
        let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
        let socket = runtime.join("hypr").join(signature).join(".socket.sock");
        socket.exists().then_some(Self { socket })
    }

    pub fn request(&self, request: &str) -> io::Result<String> {
        let mut socket = UnixStream::connect(&self.socket)?;
        socket.set_read_timeout(Some(Duration::from_secs(1)))?;
        socket.write_all(request.as_bytes())?;
        let mut answer = String::new();
        socket.read_to_string(&mut answer)?;
        Ok(answer)
    }

    fn ask(&self, request: &str) -> io::Result<Json> {
        let answer = self.request(request)?;
        Json::parse(&answer)
            .ok_or_else(|| io::Error::other(format!("Hyprland answered {request} with {answer:?}")))
    }

    /// Why no drag can be taken over under it, if it can't. Before 0.57 a drag's source hears of
    /// the drop only once the target is done with the files, which some never say, and till then
    /// the virtual button stays down.
    pub fn too_old(&self) -> io::Result<Option<String>> {
        Ok(too_old(&self.ask("j/version")?))
    }

    /// Where the cursor is in the layout.
    pub fn cursor(&self) -> io::Result<(f64, f64)> {
        let answer = self.ask("j/cursorpos")?;
        let at = |name| answer.get(name).and_then(Json::number);
        at("x").zip(at("y")).ok_or_else(|| io::Error::other("Hyprland gave no cursor position"))
    }

    /// The monitor that holds a point, in layout coordinates.
    pub fn monitor(&self, at: (f64, f64)) -> io::Result<Rect> {
        let monitors = self.ask("j/monitors")?;
        let found = monitors.list().iter().filter_map(monitor).find(|m| m.contains(at));
        found.ok_or_else(|| io::Error::other("the cursor is on no monitor"))
    }

    /// The window of one of these processes: the one with the keyboard, where the press that
    /// began a drag put it, since one process often has many windows; else the one under the
    /// cursor.
    pub fn window(&self, pids: &[u32]) -> io::Result<Option<Rect>> {
        let mine = |window: &Json| {
            let pid = window.get("pid").and_then(Json::number)?;
            pids.contains(&(pid as u32)).then(|| rect(window)).flatten()
        };
        if let Some(active) = mine(&self.ask("j/activewindow")?) {
            return Ok(Some(active));
        }
        let cursor = self.cursor()?;
        let windows = self.ask("j/clients")?;
        let under = windows.list().iter().filter_map(mine).find(|w| w.contains(cursor));
        Ok(under.or_else(|| windows.list().iter().find_map(mine)))
    }
}

/// A version that can't be read is taken for a newer one.
fn too_old(version: &Json) -> Option<String> {
    let tag = version.get("tag").and_then(Json::text)?;
    let mut numbers = tag.strip_prefix('v')?.split(['.', '-']).map(str::parse::<u32>);
    let (major, minor) = (numbers.next()?.ok()?, numbers.next()?.ok()?);
    ((major, minor) < (0, 57))
        .then(|| format!("dragging out needs Hyprland 0.57 or newer, not {tag}"))
}

fn rect(window: &Json) -> Option<Rect> {
    let pair = |name| match window.get(name)?.list() {
        [a, b] => a.number().zip(b.number()),
        _ => None,
    };
    let ((x, y), (w, h)) = (pair("at")?, pair("size")?);
    Some(Rect { x, y, w, h })
}

/// A monitor's size is in its own pixels and unturned; the layout's is scaled and turned.
fn monitor(monitor: &Json) -> Option<Rect> {
    let number = |name| monitor.get(name).and_then(Json::number);
    let (mut w, mut h) = (number("width")?, number("height")?);
    if number("transform").is_some_and(|t| t as u32 % 2 == 1) {
        (w, h) = (h, w);
    }
    let scale = number("scale").filter(|s| *s > 0.0)?;
    Some(Rect { x: number("x")?, y: number("y")?, w: w / scale, h: h / scale })
}

/// This process and those it was started from: the terminal's window belongs to one of them.
pub fn family() -> Vec<u32> {
    let mut pids = Vec::new();
    let mut pid = std::process::id();
    while pid > 1 && pids.len() < 32 {
        pids.push(pid);
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let after = stat.rsplit_once(')').map_or("", |(_, after)| after);
        pid = after.split_whitespace().nth(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    }
    pids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_and_scaled_monitor_is_measured_as_the_layout_has_it() {
        let text =
            r#"{"x": 100, "y": 0, "width": 3000, "height": 2000, "scale": 2, "transform": 1}"#;
        let rect = monitor(&Json::parse(text).unwrap()).unwrap();
        assert_eq!(rect, Rect { x: 100.0, y: 0.0, w: 1000.0, h: 1500.0 });
    }

    #[test]
    fn only_a_hyprland_older_than_the_drop_news_is_turned_down() {
        let old = |tag: &str| too_old(&Json::parse(&format!(r#"{{"tag": "{tag}"}}"#)).unwrap());
        assert!(old("v0.56.1").is_some_and(|why| why.ends_with("not v0.56.1")));
        assert!(old("v0.49.0-12-gabc").is_some());
        for new in ["v0.57.0", "v0.57.2-3-gdef", "v1.0", "", "unknown"] {
            assert_eq!(old(new), None, "{new}");
        }
    }

    #[test]
    fn a_point_is_on_a_cell_of_its_window_or_on_none() {
        let window = Rect { x: 10.0, y: 20.0, w: 800.0, h: 480.0 };
        assert_eq!(window.cell((10.0, 20.0), 80, 24), Some((0, 0)));
        assert_eq!(window.cell((809.9, 499.9), 80, 24), Some((79, 23)));
        assert_eq!(window.cell((115.0, 61.0), 80, 24), Some((10, 2)));
        for outside in [(9.0, 30.0), (810.0, 30.0), (20.0, 500.0)] {
            assert_eq!(window.cell(outside, 80, 24), None);
        }
        assert!(family().contains(&std::process::id()));
    }
}
