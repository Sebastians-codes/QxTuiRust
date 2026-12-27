use super::*;

fn coded(text: &str) -> String {
    let mut out = Vec::new();
    osc52(&mut out, text.as_bytes());
    String::from_utf8(out).unwrap()
}

#[test]
fn osc_52_is_set_clipboard_with_a_base64_payload() {
    for (text, code) in [("hi", "aGk="), ("a", "YQ=="), ("abc", "YWJj"), ("é>?", "w6k+Pw==")] {
        assert_eq!(coded(text), format!("\x1b]52;c;{code}\x07"));
    }
    assert_eq!(
        coded("grön ✓ 日本\nsecond line"),
        "\x1b]52;c;Z3LDtm4g4pyTIOaXpeacrApzZWNvbmQgbGluZQ==\x07"
    );
}

fn copying(platform: Platform, wayland: bool, display: bool, on_path: &[&str]) -> Option<Tool> {
    copy_tool(platform, wayland, display, |name| on_path.contains(&name))
}

#[test]
fn wayland_prefers_wl_copy_and_falls_back_to_xclip() {
    let both = ["wl-copy", "xclip"];
    assert_eq!(copying(Platform::Linux, true, true, &both).unwrap().0, "wl-copy");
    assert_eq!(copying(Platform::Linux, true, true, &["xclip"]).unwrap().0, "xclip");
}

#[test]
fn x11_uses_xclip_then_xsel() {
    let xclip = copying(Platform::Linux, false, true, &["xclip", "xsel"]).unwrap();
    assert_eq!(xclip.1, ["-selection", "clipboard"]);
    assert_eq!(copying(Platform::Linux, false, true, &["xsel"]).unwrap().0, "xsel");
}

#[test]
fn linux_without_a_display_or_a_tool_has_none() {
    assert_eq!(copying(Platform::Linux, false, false, &["wl-copy", "xclip"]), None);
    assert_eq!(copying(Platform::Linux, false, true, &[]), None);
}

#[test]
fn macos_uses_pbcopy_when_it_is_there() {
    assert_eq!(copying(Platform::MacOs, false, false, &["pbcopy"]).unwrap().0, "pbcopy");
    assert_eq!(copying(Platform::MacOs, false, false, &[]), None);
}

#[test]
fn the_tool_that_reads_on_each_platform() {
    let name = |platform, wayland, display| {
        read_tool(platform, wayland, display, |_| true).map(|tool| tool.0)
    };
    assert_eq!(name(Platform::Linux, true, false), Some("wl-paste"));
    assert_eq!(name(Platform::Linux, false, true), Some("xclip"));
    assert_eq!(name(Platform::MacOs, false, false), Some("pbpaste"));
    assert_eq!(name(Platform::Linux, false, false), None);
}

#[test]
fn an_empty_entry_on_the_path_is_not_the_current_folder() {
    // tests run in the crate's folder, which has this file
    let on = |path: &str| {
        let system = System::new(Platform::Linux, |name| (name == "PATH").then(|| path.into()));
        system.find("Cargo.toml").is_some()
    };
    assert!(on("."));
    assert!(!on("") && !on("/no/such/folder:"));
}
