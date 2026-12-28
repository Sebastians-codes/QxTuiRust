//! The file watcher over real folders, made under cargo's own temporary one.

#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use qxtui::core::watch::FileWatcher;
use qxtui::core::{App, Ui};
use qxtui::geom::Size;
use qxtui::terminal::HeadlessTerminal;

const QUIET: Duration = Duration::from_millis(100);

/// An empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("watch-{name}"));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn watch(
    path: &Path,
    include: impl Fn(&Path) -> bool + Send + 'static,
) -> (FileWatcher, Receiver<()>) {
    let (tell, told) = mpsc::channel();
    let changed = move || tell.send(()).unwrap();
    (FileWatcher::new(path, QUIET, include, changed).unwrap(), told)
}

fn hears(told: &Receiver<()>) {
    told.recv_timeout(Duration::from_secs(5)).expect("the change went unheard");
}

fn hears_nothing(told: &Receiver<()>) {
    assert!(told.recv_timeout(QUIET * 3).is_err(), "there was nothing to hear");
}

#[derive(Default)]
struct Hits(u32);

impl App for Hits {
    type Msg = ();

    fn update(&mut self, _: &mut Ui<Self>, (): ()) {
        self.0 += 1;
    }
}

#[test]
fn a_burst_of_changes_posts_one_message() {
    let dir = folder("burst");
    let mut ui: Ui<Hits> = Ui::new(20, 6);
    ui.connect(HeadlessTerminal::new(Size { w: 20, h: 6 }).unwrap()).unwrap();
    let mut app = Hits::default();
    let sender = ui.sender();
    let _watcher = FileWatcher::new(&dir, QUIET, |_| true, move || sender.post(())).unwrap();

    fs::write(dir.join("a.txt"), "x").unwrap();
    fs::write(dir.join("b.txt"), "y").unwrap();
    thread::sleep(QUIET * 4);
    ui.turn(&mut app);
    assert_eq!(app.0, 1);
}

#[test]
fn folders_made_and_moved_later_are_watched_where_they_are() {
    let dir = folder("later");
    let outside = folder("later-outside");
    fs::create_dir_all(dir.join("old/deep")).unwrap();
    let (_watcher, told) = watch(&dir, |_| true);
    hears_nothing(&told);

    fs::write(dir.join("old/deep/f"), "1").unwrap();
    hears(&told);
    fs::create_dir(dir.join("new")).unwrap();
    hears(&told);
    fs::write(dir.join("new/f"), "1").unwrap();
    hears(&told);
    // renamed within: still watched
    fs::rename(dir.join("old"), dir.join("renamed")).unwrap();
    hears(&told);
    fs::write(dir.join("renamed/deep/f"), "2").unwrap();
    hears(&told);
    // moved out: no longer
    fs::rename(dir.join("renamed"), outside.join("gone")).unwrap();
    hears(&told);
    fs::write(outside.join("gone/deep/f"), "3").unwrap();
    hears_nothing(&told);
    fs::remove_file(dir.join("new/f")).unwrap();
    hears(&told);
}

#[test]
fn only_what_the_filter_passes_counts_wherever_it_is() {
    let dir = folder("filter");
    fs::create_dir(dir.join(".git")).unwrap();
    let git = dir.join(".git");
    let (_watcher, told) =
        watch(&dir, move |path| !path.starts_with(&git) || path.ends_with("HEAD"));

    fs::write(dir.join(".git/index.lock"), "x").unwrap();
    fs::rename(dir.join(".git/index.lock"), dir.join(".git/index")).unwrap();
    hears_nothing(&told);
    fs::write(dir.join(".git/HEAD"), "ref").unwrap();
    hears(&told);
}

#[test]
fn a_dropped_watcher_says_no_more_and_a_folder_must_be_there() {
    let dir = folder("drop");
    let (watcher, told) = watch(&dir, |_| true);
    fs::write(dir.join("a"), "x").unwrap();
    // within the quiet time: what was pending is given up too
    drop(watcher);
    assert!(told.recv_timeout(QUIET * 3).is_err());

    assert!(FileWatcher::new(dir.join("missing"), QUIET, |_| true, || {}).is_err());
    assert!(FileWatcher::new(dir.join("a"), QUIET, |_| true, || {}).is_err(), "a file");
}
