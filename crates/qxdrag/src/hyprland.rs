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
        socket.set_read_timeout(Some(Duration::from_millis(250)))?;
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

    /// The cell the pointer is on, of the terminal window of one of these processes that shows
    /// a grid of `grid` cells of `cell` pixels. `None` where the pointer is on no such window,
    /// or where the grid lies in it is not known well enough to name the cell.
    pub fn pointed_cell(
        &self,
        pids: &[u32],
        grid: (u16, u16),
        cell: (u16, u16),
        known: &Grid,
    ) -> io::Result<Option<(u16, u16)>> {
        Ok(self.asked()?.cell(pids, grid, cell, known))
    }

    /// Learns where the grid lies from a button the terminal says went down on cell `on`,
    /// which the pointer is taken to be on still.
    pub fn pressed(
        &self,
        pids: &[u32],
        on: (u16, u16),
        grid: (u16, u16),
        cell: (u16, u16),
        known: &mut Grid,
    ) -> io::Result<()> {
        self.asked()?.pressed(pids, on, grid, cell, known);
        Ok(())
    }

    fn asked(&self) -> io::Result<Asked> {
        Ok(Asked {
            cursor: self.cursor()?,
            windows: self.ask("j/clients")?,
            monitors: self.ask("j/monitors")?,
            active: self.ask("j/activewindow")?,
        })
    }
}

/// A window's size in its own pixels, a grid and a cell's size: what bounds hold for.
type Of = (u64, u64, (u16, u16), (u16, u16));

/// What is known of where a terminal's grid lies in its window. A terminal puts it anywhere in
/// the pixels the window has to spare: in the middle, at the top left, or off by uneven
/// padding. Every button that goes down on a known cell narrows it.
#[derive(Debug, Default)]
pub struct Grid {
    of: Option<Of>,
    across: Span,
    down: Span,
}

/// The least and the most pixels the grid can begin into its window, on one axis.
#[derive(Debug, Default, Clone, Copy)]
struct Span {
    least: f64,
    most: f64,
}

impl Span {
    /// The pointer, told to be `at` pixels into the window, was on cell `on`. `None` where no
    /// beginning within the bounds fits that.
    fn narrowed(self, at: f64, on: u16, size: f64, unit: f64) -> Option<Self> {
        let least = (at - BEFORE * unit - (f64::from(on) + 1.0) * size).max(self.least);
        let most = (at + unit - f64::from(on) * size).min(self.most);
        (least <= most).then_some(Self { least, most })
    }

    /// The cell `at` pixels into the window, where every beginning within the bounds gives the
    /// same one.
    fn cell(self, at: f64, size: f64, count: u16, unit: f64) -> Option<u16> {
        let first = ((at - BEFORE * unit - self.most) / size).floor();
        let last = ((at + unit - self.least) / size).floor();
        (first == last && first >= 0.0 && first < f64::from(count)).then_some(first as u16)
    }
}

/// The pointer in the pixels of a window of ours.
struct Pointed {
    at: (f64, f64),
    size: (f64, f64),
    /// The layout's units are this many pixels.
    unit: f64,
}

/// The cursor is told in whole units, cut or rounded: it can be this much of one before what
/// is told and, at most, a whole one after.
const BEFORE: f64 = 0.5;

struct Asked {
    cursor: (f64, f64),
    windows: Json,
    monitors: Json,
    active: Json,
}

impl Asked {
    fn pointed(&self, pids: &[u32]) -> Option<Pointed> {
        let on = |m: &&Json| monitor(m).is_some_and(|rect| rect.contains(self.cursor));
        let shown = self.monitors.list().iter().find(on)?;
        let scale = shown.get("scale").and_then(Json::number)?;
        let workspaces = ["activeWorkspace", "specialWorkspace"]
            .map(|name| shown.get(name).and_then(|w| w.get("id")).and_then(Json::number));
        let flag = |w: &Json, name| w.get(name).is_some_and(Json::is_true);
        let here = |window: &Json| {
            let pid = window.get("pid").and_then(Json::number)?;
            let workspace = window.get("workspace")?.get("id")?.number();
            let seen = flag(window, "mapped")
                && !flag(window, "hidden")
                && (flag(window, "pinned") || workspaces.contains(&workspace));
            let rect = rect(window).filter(|rect| rect.contains(self.cursor))?;
            (seen && pids.contains(&(pid as u32))).then_some(rect)
        };
        let under: Vec<Rect> = self.windows.list().iter().filter_map(here).collect();
        // of two that overlap, only the one with the keyboard is known to be above
        let window = match under[..] {
            [one] => one,
            _ => here(&self.active)?,
        };
        Some(Pointed {
            at: ((self.cursor.0 - window.x) * scale, (self.cursor.1 - window.y) * scale),
            size: (window.w * scale, window.h * scale),
            unit: scale.max(1.0),
        })
    }

    fn cell(
        &self,
        pids: &[u32],
        grid: (u16, u16),
        cell: (u16, u16),
        known: &Grid,
    ) -> Option<(u16, u16)> {
        let pointed = self.pointed(pids)?;
        let (across, down) = known.bounds(pointed.size, grid, cell)?;
        let (at, unit) = (pointed.at, pointed.unit);
        Some((
            across.cell(at.0, cell.0.into(), grid.0, unit)?,
            down.cell(at.1, cell.1.into(), grid.1, unit)?,
        ))
    }

    fn pressed(
        &self,
        pids: &[u32],
        on: (u16, u16),
        grid: (u16, u16),
        cell: (u16, u16),
        known: &mut Grid,
    ) {
        // a terminal says of a press in its padding that it was on the nearest cell
        let inner = |on: u16, count: u16| on > 0 && on + 1 < count;
        let Some(pointed) = self.pointed(pids) else { return };
        let Some((across, down)) = known.bounds(pointed.size, grid, cell) else { return };
        let (at, unit) = (pointed.at, pointed.unit);
        let narrow = |span: Span, at: f64, on: u16, size: u16, count: u16| {
            if !inner(on, count) {
                return Some(span);
            }
            span.narrowed(at, on, size.into(), unit)
        };
        let narrowed = narrow(across, at.0, on.0, cell.0, grid.0)
            .zip(narrow(down, at.1, on.1, cell.1, grid.1));
        // what doesn't fit what was learnt: the pointer had moved on, or the grid has
        *known = Grid::default();
        if let Some((across, down)) = narrowed {
            let of = Grid::of(pointed.size, grid, cell);
            *known = Grid { of: Some(of), across, down };
        }
    }
}

impl Grid {
    fn of(size: (f64, f64), grid: (u16, u16), cell: (u16, u16)) -> Of {
        (size.0.to_bits(), size.1.to_bits(), grid, cell)
    }

    /// The bounds in a window of `size` pixels. `None` where it is more than the grid and its
    /// padding: with splits or a bar of tabs the grid could be anywhere in it.
    fn bounds(&self, size: (f64, f64), grid: (u16, u16), cell: (u16, u16)) -> Option<(Span, Span)> {
        let around = (
            size.0 - f64::from(grid.0) * f64::from(cell.0),
            size.1 - f64::from(grid.1) * f64::from(cell.1),
        );
        let padding = |around: f64, cell: u16| (-1.0..f64::from(cell) + 64.0).contains(&around);
        // padding is much alike on all sides, so much more above and below than beside is a bar
        if !padding(around.0, cell.0)
            || !padding(around.1, cell.1)
            || around.1 - around.0 >= f64::from(cell.1)
        {
            return None;
        }
        if self.of == Some(Self::of(size, grid, cell)) {
            return Some((self.across, self.down));
        }
        let all = |around: f64| Span { least: 0.0, most: around.max(0.0) };
        Some((all(around.0), all(around.1)))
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

    fn asked(cursor: (f64, f64), windows: &[String], active: &str) -> Asked {
        let monitors = r#"[{"x": 0, "y": 0, "width": 2000, "height": 1000, "scale": 2,
            "activeWorkspace": {"id": 1}, "specialWorkspace": {"id": 0}}]"#;
        Asked {
            cursor,
            windows: Json::parse(&format!("[{}]", windows.join(","))).unwrap(),
            monitors: Json::parse(monitors).unwrap(),
            active: Json::parse(active).unwrap(),
        }
    }

    fn window(pid: u32, workspace: u32, at: (u32, u32), size: (u32, u32)) -> String {
        format!(
            r#"{{"pid": {pid}, "mapped": true, "hidden": false, "pinned": false,
                "workspace": {{"id": {workspace}}}, "at": [{}, {}], "size": [{}, {}]}}"#,
            at.0, at.1, size.0, size.1
        )
    }

    #[test]
    fn the_pointed_cell_is_of_our_own_window_that_shows_under_the_pointer() {
        // 80 by 24 cells of 10 by 20 pixels are 400 by 240 of the layout at this scale
        let (grid, cell) = ((80, 24), (10, 20));
        let at = (107.5, 65.0);
        let ours = window(7, 1, (100, 50), (400, 240));
        let known = Grid::default();
        let found = |windows: &[String]| asked(at, windows, "{}").cell(&[7], grid, cell, &known);
        assert_eq!(found(std::slice::from_ref(&ours)), Some((1, 1)));
        assert_eq!(found(&[window(8, 1, (100, 50), (400, 240))]), None);
        assert_eq!(found(&[window(7, 2, (100, 50), (400, 240))]), None);
        assert_eq!(found(&[window(7, 1, (600, 50), (400, 240))]), None);
        // two of ours on top of each other: the one with the keyboard, else none
        let other = window(7, 1, (90, 40), (400, 240));
        let both = [ours.clone(), other.clone()];
        assert_eq!(found(&both), None);
        assert_eq!(asked(at, &both, &other).cell(&[7], grid, cell, &known), Some((3, 2)));
    }

    /// The cell named in a window of `size` for a pointer at `at`, one pixel to the unit.
    fn named(at: (f64, f64), size: (f64, f64), known: &Grid) -> Option<(u16, u16)> {
        let (across, down) = known.bounds(size, (80, 24), (10, 20))?;
        Some((across.cell(at.0, 10.0, 80, 1.0)?, down.cell(at.1, 20.0, 24, 1.0)?))
    }

    #[test]
    fn a_window_that_holds_more_than_the_grid_tells_no_cell() {
        let known = Grid::default();
        let found = |size| named((105.0, 70.0), size, &known);
        assert_eq!(found((800.0, 480.0)), Some((10, 3)));
        // a bar of tabs, a split beside, a split below, a grid that doesn't fit
        for size in [(800.0, 517.0), (1610.0, 480.0), (800.0, 970.0), (700.0, 480.0)] {
            assert_eq!(found(size), None, "{size:?}");
        }
    }

    /// Never a wrong cell, wherever in the spare pixels the grid begins: before any press, and
    /// after presses all over the window, when most places must be named.
    #[test]
    fn a_cell_is_named_only_where_it_is_certain_wherever_the_grid_begins() {
        let (grid, cell) = ((80u16, 24u16), (10u16, 20u16));
        // no spare pixels, the grid at the top left, in the middle, and padded unevenly
        for (size, begins) in [
            ((800, 480), (0, 0)),
            ((809, 499), (0, 0)),
            ((816, 496), (8, 8)),
            ((825, 494), (12, 14)),
            ((825, 494), (13, 0)),
        ] {
            let windows = [window(7, 1, (0, 0), (size.0, size.1))];
            let monitor = r#"[{"x": 0, "y": 0, "width": 2000, "height": 1000, "scale": 1,
                "activeWorkspace": {"id": 1}, "specialWorkspace": {"id": 0}}]"#;
            let mut here = asked((0.0, 0.0), &windows, "{}");
            here.monitors = Json::parse(monitor).unwrap();
            let moved = |here: &mut Asked, at: (u32, u32)| {
                here.cursor = (f64::from(at.0), f64::from(at.1));
            };
            let on = |at: u32, begins: u32, size: u16, count: u16| {
                let cell = at.checked_sub(begins)? / u32::from(size);
                (cell < u32::from(count)).then_some(cell as u16)
            };
            let truly = |at: (u32, u32)| {
                on(at.0, begins.0, cell.0, grid.0).zip(on(at.1, begins.1, cell.1, grid.1))
            };
            let places =
                || (0..size.0).step_by(7).flat_map(|x| (0..size.1).step_by(3).map(move |y| (x, y)));
            let check = |here: &mut Asked, known: &Grid| {
                let mut named = 0;
                for at in places() {
                    moved(here, at);
                    if let Some(found) = here.cell(&[7], grid, cell, known) {
                        assert_eq!(Some(found), truly(at), "{size:?} {begins:?} at {at:?}");
                        named += 1;
                    }
                }
                named as f64 / places().count() as f64
            };
            let mut known = Grid::default();
            check(&mut here, &known);
            for n in 0..40 {
                let at = (30 + n * 37 % 700, 30 + n * 53 % 420);
                moved(&mut here, at);
                here.pressed(&[7], truly(at).unwrap(), grid, cell, &mut known);
                check(&mut here, &known);
            }
            let share = check(&mut here, &known);
            assert!(share > 0.4, "{size:?} {begins:?}: {share}");
        }
    }

    #[test]
    fn a_press_that_doesnt_fit_what_was_learnt_forgets_it() {
        let windows = [window(7, 1, (0, 0), (805, 494))];
        // 80 by 24 cells of 20 by 40 pixels, ten pixels to spare across and 28 down
        let (grid, cell) = ((80, 24), (20, 40));
        let here = |at| asked(at, &windows, "{}");
        let mut known = Grid::default();
        here((50.0, 90.0)).pressed(&[7], (4, 4), grid, cell, &mut known);
        assert!(known.of.is_some());
        here((50.0, 90.0)).pressed(&[7], (30, 4), grid, cell, &mut known);
        assert!(known.of.is_none());
        // an edge cell may be the padding's, and teaches nothing
        here((0.0, 0.0)).pressed(&[7], (0, 0), grid, cell, &mut known);
        let (across, down) = known.bounds((1610.0, 988.0), grid, cell).unwrap();
        assert_eq!((across.least, down.least), (0.0, 0.0));
    }
}
