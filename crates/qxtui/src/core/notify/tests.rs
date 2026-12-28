use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::*;
use crate::core::{App, Ui};

/// A folder of the test's own with a tool of this name, a shell script.
fn tool(test: &str, name: &str, script: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp").join(test);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    // a link and what it sources: no test writes a program it then starts
    symlink(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tools/stand-in"), dir.join(name))
        .unwrap();
    fs::write(dir.join(format!("{name}.sh")), script).unwrap();
    dir
}

fn notifier(platform: Platform, path: &Path) -> Notifier {
    Notifier::new(platform, |name| (name == "PATH").then(|| path.as_os_str().to_owned()))
}

fn until(mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < limit, "it did not happen");
        thread::sleep(Duration::from_millis(5));
    }
}

/// A script that writes its arguments beside itself, one a line.
const WRITE_DOWN: &str = "printf '%s\\n' \"$@\" >> \"$0.args\"";

#[test]
fn a_notice_goes_to_the_tool_and_is_never_read_as_its_options() {
    let dir = tool("notify-linux", "notify-send", WRITE_DOWN);
    let mut notifier = notifier(Platform::Linux, &dir);
    notifier.send("-t", "--body \"q\"");
    until(|| !notifier.busy.load(Ordering::Acquire));
    let args = fs::read_to_string(dir.join("notify-send.args")).unwrap();
    assert_eq!(args, "--app-name\nqxtui\n--\n-t\n--body \"q\"\n");
}

#[test]
fn the_mac_script_cannot_be_broken_out_of() {
    let dir = tool("notify-mac", "osascript", WRITE_DOWN);
    let mut notifier = notifier(Platform::MacOs, &dir);
    notifier.send("t\\", "say \"hi\"");
    until(|| !notifier.busy.load(Ordering::Acquire));
    let args = fs::read_to_string(dir.join("osascript.args")).unwrap();
    assert_eq!(args, "-e\ndisplay notification \"say \\\"hi\\\"\" with title \"t\\\\\"\n");
}

#[test]
fn while_one_is_shown_further_ones_are_dropped_and_a_hung_tool_is_ended() {
    let dir = tool("notify-busy", "notify-send", "echo $$ >> \"$0.runs\"; exec sleep 30");
    let mut notifier = notifier(Platform::Linux, &dir);
    let begun = Instant::now();
    for _ in 0..5 {
        notifier.send("t", "b");
    }
    assert!(begun.elapsed() < Duration::from_secs(1), "sending never waits");
    until(|| !notifier.busy.load(Ordering::Acquire));
    assert!(begun.elapsed() >= PATIENCE);
    let runs = fs::read_to_string(dir.join("notify-send.runs")).unwrap();
    assert_eq!(runs.lines().count(), 1);
}

#[test]
fn without_a_tool_nothing_happens() {
    let mut notifier = Notifier::new(Platform::Linux, |_| None);
    notifier.send("t", "b");
    assert!(!notifier.busy.load(Ordering::Acquire));
}

#[derive(Default)]
struct Quiet;

impl App for Quiet {
    type Msg = ();

    fn update(&mut self, _: &mut Ui<Self>, (): ()) {}
}

#[test]
fn a_ui_sends_its_notices_where_the_host_says() {
    let got = Rc::new(RefCell::new(Vec::new()));
    let theirs = got.clone();
    let mut ui: Ui<Quiet> = Ui::new(10, 2);
    ui.set_notifier(move |title, body| theirs.borrow_mut().push(format!("{title}: {body}")));
    ui.notify_desktop("qxgit", "push done");
    assert_eq!(*got.borrow(), ["qxgit: push done"]);
}
