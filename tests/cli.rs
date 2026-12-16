//! End-to-end tests of the `md_viewer` binary: command line handling, and,
//! when a display is available, starting the GUI.
//!
//! Argument errors, `--help` and `--version` are handled before GTK starts,
//! so those tests always run. Tests that open a window need a display; they
//! are skipped (and say so) when neither `DISPLAY` nor `WAYLAND_DISPLAY` is
//! set, so the suite still passes on headless CI.
//!
//! Every run gets its own empty configuration folder (`XDG_CONFIG_HOME`),
//! so the tests never read or write the user's settings, and the settings
//! file can be checked.

use md_viewer::settings::{config_path, Settings};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// The binary, with `config` as its configuration folder.
fn viewer(config: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_md_viewer"));
    command.env("XDG_CONFIG_HOME", config);
    command
}

/// Runs the binary with `args` (and a fresh configuration folder) and
/// waits for it to exit.
fn run(args: &[&str]) -> Output {
    let config = tempfile::tempdir().unwrap();
    run_in(config.path(), args)
}

/// Runs the binary with `args` and `config` as its configuration folder,
/// and waits for it to exit.
fn run_in(config: &Path, args: &[&str]) -> Output {
    viewer(config).args(args).output().expect("run md_viewer")
}

/// True if a display is available to open windows on; otherwise prints why
/// the calling test is skipped.
fn have_display() -> bool {
    let available = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    if !available {
        eprintln!("skipped: no DISPLAY or WAYLAND_DISPLAY");
    }
    available
}

/// `--version` prints the program name and the `VERSION` file's version.
#[test]
fn version_flag() {
    let config = tempfile::tempdir().unwrap();
    let output = run_in(config.path(), &["--version"]);
    // Handled before GTK starts: no settings file is created.
    assert!(!config.path().join("md_viewer").exists());
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("md_viewer {}", md_viewer::version())
    );
}

/// `--help` describes the program and its optional `FILE` argument.
#[test]
fn help_flag() {
    let config = tempfile::tempdir().unwrap();
    let output = run_in(config.path(), &["--help"]);
    assert!(!config.path().join("md_viewer").exists());
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("View a Markdown document"), "{help}");
    assert!(help.contains("[FILE]"), "{help}");
}

/// More than one file is an argument error: usage and status 2.
#[test]
fn too_many_arguments() {
    let config = tempfile::tempdir().unwrap();
    let output = run_in(config.path(), &["a.md", "b.md"]);
    assert!(!config.path().join("md_viewer").exists());
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("[FILE]"));
}

/// With a display, a file that cannot be read is reported on stderr and
/// the program exits with status 1.
#[test]
fn unreadable_file_exits_with_error() {
    if !have_display() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.md");
    let output = run(&[missing.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Cannot open"), "{stderr}");
    assert!(stderr.contains("missing.md"), "{stderr}");
}

/// Starts the viewer with `args`, lets it run for a few seconds, then sends
/// SIGTERM and checks that the viewer stayed up, shut down cleanly (status
/// 0) and printed no GTK criticals or panics.
fn run_and_close(args: &[&str]) {
    run_for_and_close(args, Duration::from_secs(5));
}

/// [`run_and_close`], sending SIGTERM after `time` instead.
fn run_for_and_close(args: &[&str], time: Duration) {
    let config = tempfile::tempdir().unwrap();
    run_in_and_close(config.path(), args, time);
}

/// [`run_for_and_close`] with `config` as the configuration folder;
/// returns what the viewer printed on stderr.
fn run_in_and_close(config: &Path, args: &[&str], time: Duration) -> String {
    let mut child = viewer(config)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start md_viewer");
    let started = Instant::now();
    while started.elapsed() < time {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("md_viewer exited early with {status}");
        }
        sleep(Duration::from_millis(100));
    }
    // SIGTERM, not kill(): the viewer must shut down cleanly.
    let pid = child.id().to_string();
    let terminated = Command::new("kill").args(["-TERM", &pid]).status().unwrap();
    assert!(terminated.success());
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "exit status {}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("CRITICAL"), "{stderr}");
    assert!(!stderr.contains("panicked"), "{stderr}");
    stderr.into_owned()
}

/// Opens `fixture` (relative to `tests/fixtures`) with `run_and_close`.
fn open_and_close(fixture: &str) {
    let path = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    run_and_close(&[&path]);
}

/// With a display and no file, the viewer opens its empty start window,
/// keeps running and exits cleanly on SIGTERM.
#[test]
fn no_file_opens_empty_window() {
    if have_display() {
        run_and_close(&[]);
    }
}

/// With a display, the showcase document (every feature) opens, keeps
/// running and exits cleanly on SIGTERM.
#[test]
fn showcase_opens() {
    if have_display() {
        open_and_close("showcase.md");
    }
}

/// With a display, the human-facing showcase at the repository root
/// (`showcase.md`, the demo for people trying the viewer) opens, keeps
/// running, prints no GTK criticals and exits cleanly on SIGTERM.
#[test]
fn root_showcase_opens() {
    if have_display() {
        run_and_close(&[concat!(env!("CARGO_MANIFEST_DIR"), "/showcase.md")]);
    }
}

/// With a display, the fallbacks fixture (formulas and diagrams that cannot
/// be rendered, math in centred and right-aligned cells) opens and exits
/// cleanly.
#[test]
fn fallbacks_open() {
    if have_display() {
        open_and_close("fallbacks.md");
    }
}

/// Writes a large document to `dir`: many sections, each with inline and
/// display math, a diagram, a table with a formula and a code block, so
/// loading it takes a while and goes through every loading phase.
fn large_document(dir: &std::path::Path) -> std::path::PathBuf {
    let mut text = String::new();
    for i in 0..40 {
        text += &format!("## Section {i}\n\nInline $x_{{{i}}}^2$ and $\\ce{{H2O}}$.\n\n");
        text += &format!("$$\\int_0^{{{i}}} e^{{-t}}\\,dt$$\n\n");
        text += &format!("```mermaid\ngraph TD;\n  A{i}[Start {i}] --> B{i}[End {i}];\n```\n\n");
        text += &format!("| n | value |\n|---|---|\n| {i} | $\\sqrt{{{i}}}$ |\n\n");
        text += &format!("```rust\nlet n = {i};\n```\n\n");
    }
    let path = dir.join("large.md");
    std::fs::write(&path, text).unwrap();
    path
}

/// With a display, a large document (graphics rendered in the background,
/// blocks appended as they complete) opens and exits cleanly.
#[test]
fn large_document_opens() {
    if have_display() {
        let dir = tempfile::tempdir().unwrap();
        let path = large_document(dir.path());
        run_and_close(&[path.to_str().unwrap()]);
    }
}

/// With a display, closing the viewer while a large document is still
/// loading (workers busy, the loading spinner up) exits cleanly too.
#[test]
fn closing_while_loading() {
    if have_display() {
        let dir = tempfile::tempdir().unwrap();
        let path = large_document(dir.path());
        for millis in [1500, 2500] {
            run_for_and_close(&[path.to_str().unwrap()], Duration::from_millis(millis));
        }
    }
}

/// With a display, a document whose graphics are over the size limit (an
/// SVG and a formula far wider than ten screens, a PNG whose header claims
/// 100,000 x 100,000 pixels, and a wide picture that lowers the zoom
/// ceiling) opens without allocating them and exits cleanly.
#[test]
fn oversized_graphics_open() {
    if have_display() {
        let dir = tempfile::tempdir().unwrap();
        let svg = |name: &str, width: u32| {
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"10\"/>"
            );
            std::fs::write(dir.path().join(name), svg).unwrap();
        };
        svg("huge.svg", 1_000_000);
        svg("wide.svg", 12_800);
        // A PNG signature and a header chunk claiming 100,000 x 100,000
        // pixels, with no pixel data: refused one way or another, never
        // allocated.
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&100_000u32.to_be_bytes());
        png.extend_from_slice(&100_000u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        std::fs::write(dir.path().join("bomb.png"), png).unwrap();
        let path = dir.path().join("big.md");
        std::fs::write(
            &path,
            "# Big\n\n![huge](huge.svg)\n\n![bomb](bomb.png)\n\n![wide](wide.svg)\n\n\
             Inline $\\rule{100000em}{1em}$ and display:\n\n$$\\rule{1em}{100000em}$$\n",
        )
        .unwrap();
        run_and_close(&[path.to_str().unwrap()]);
    }
}

/// With a display, the first run creates the settings file with every key
/// at its default (and its folder), and the next run leaves it as it is.
#[test]
fn first_run_creates_settings() {
    if !have_display() {
        return;
    }
    let config = tempfile::tempdir().unwrap();
    let path = config_path(config.path());
    run_in_and_close(config.path(), &[], Duration::from_secs(3));
    let text = std::fs::read_to_string(&path).expect("the settings file was created");
    assert_eq!(text, Settings::default().serialize());
    run_in_and_close(config.path(), &[], Duration::from_secs(3));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

/// With a display, a hand-written settings file with a bad value is used
/// (the bad value takes its default), not rewritten, and the viewer opens a
/// document with it and exits cleanly; a settings file that cannot be read
/// is reported once and the viewer runs on the defaults.
#[test]
fn hand_written_settings_are_used() {
    if !have_display() {
        return;
    }
    let config = tempfile::tempdir().unwrap();
    let path = config_path(config.path());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = "[view]\ncolor-scheme=dark\ndefault-zoom=150\nremember-zoom=sometimes\nphysical-size=true\n[memory]\nbudget-mib=256\n";
    std::fs::write(&path, text).unwrap();
    let document = format!("{}/tests/fixtures/showcase.md", env!("CARGO_MANIFEST_DIR"));
    let stderr = run_in_and_close(config.path(), &[&document], Duration::from_secs(4));
    assert!(!stderr.contains("settings"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let stderr = run_in_and_close(config.path(), &[], Duration::from_secs(3));
    assert_eq!(
        stderr.matches("cannot read settings file").count(),
        1,
        "{stderr}"
    );
}
