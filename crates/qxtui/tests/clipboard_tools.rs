//! The system's clipboard tools, run for real against stand-ins: a script named `xclip` that
//! keeps the clipboard in a file. One test, so that nothing else starts a program while the
//! script is being written.

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use qxtui::core::clipboard::{Platform, System};

fn system(path: &Path) -> System {
    System::new(Platform::Linux, |name| match name {
        "DISPLAY" => Some(OsString::from(":0")),
        "PATH" => Some(path.into()),
        _ => None,
    })
}

#[test]
fn text_goes_to_the_tool_and_comes_back_from_it() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("clipboard-tools");
    _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let kept = dir.join("kept");
    let tool = dir.join("xclip");
    let script = format!(
        "#!/bin/sh\nif [ \"$3\" = -o ]; then /bin/cat '{0}'; else /bin/cat > '{0}'; fi\n",
        kept.display()
    );
    fs::write(&tool, script).unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();

    let mut clipboard = system(&dir);
    clipboard.copy("first");
    clipboard.copy("grön ✓\nlast");
    // dropping waits for the copy under way
    drop(clipboard);
    assert_eq!(fs::read_to_string(&kept).unwrap(), "grön ✓\nlast");
    assert_eq!(system(&dir).read().as_deref(), Some("grön ✓\nlast"));

    // one at a time, and of those that wait for the tool only the newest
    let log = dir.join("log");
    let started = dir.join("started");
    let slow = format!(
        "#!/bin/sh\n: > '{}'\n/bin/sleep 0.3\n/bin/cat >> '{log}'\necho >> '{log}'\n",
        started.display(),
        log = log.display()
    );
    fs::write(&tool, slow).unwrap();
    let mut clipboard = system(&dir);
    clipboard.copy("one");
    while !started.exists() {
        thread::sleep(Duration::from_millis(5));
    }
    clipboard.copy("two");
    clipboard.copy("three");
    drop(clipboard);
    assert_eq!(fs::read_to_string(&log).unwrap(), "one\nthree\n");

    // one that hangs without reading has its time and no more, however much was for it
    let hung = dir.join("hung");
    let deaf = format!(
        "#!/bin/sh\nif [ ! -e '{hung}' ]; then : > '{hung}'; /bin/sleep 8; exit; fi\n\
         /bin/cat > '{kept}'\n",
        hung = hung.display(),
        kept = kept.display()
    );
    fs::write(&tool, deaf).unwrap();
    let mut clipboard = system(&dir);
    clipboard.copy(&"x".repeat(1 << 20));
    while !hung.exists() {
        thread::sleep(Duration::from_millis(5));
    }
    clipboard.copy("after");
    let since = Instant::now();
    while fs::read_to_string(&kept).unwrap() != "after" {
        assert!(since.elapsed() < Duration::from_secs(6), "the hung tool still has the copier");
        thread::sleep(Duration::from_millis(20));
    }

    let mut nothing = system(&dir.join("empty"));
    nothing.copy("lost");
    assert_eq!(nothing.read(), None);
}
