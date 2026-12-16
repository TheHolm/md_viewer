//! The persistent settings (`md_viewer::settings`): defaults, reading a
//! settings file (valid, partly invalid, broken), writing it back, clamping,
//! the zoom a new window opens at, the memory budget, the "physical size"
//! factor, and creating the file on first run.

use md_viewer::settings::{
    clamp_budget, clamp_zoom, config_path, load_or_create, nearest_step, physical_factor, save,
    ColorScheme, Settings, BUDGET_DEFAULT_MIB, BUDGET_MAX_MIB, BUDGET_MIN_MIB, MAX_FILE_BYTES,
};
use md_viewer::{graphics, zoom};
use std::fs;
use std::path::Path;

/// The defaults: follow the system, 100% not remembered, logical sizes and
/// the library's document budget.
#[test]
fn defaults() {
    let settings = Settings::default();
    assert_eq!(settings.color_scheme, ColorScheme::System);
    assert_eq!(settings.default_zoom, 1.0);
    assert!(!settings.remember_zoom);
    assert_eq!(settings.last_zoom, 1.0);
    assert!(!settings.physical_size);
    assert_eq!(settings.budget_mib, BUDGET_DEFAULT_MIB);
    assert_eq!(settings.budget_bytes(), graphics::DOCUMENT_BUDGET);
    assert_eq!(settings.initial_zoom(), 1.0);
}

/// Every setting survives being written and read back.
#[test]
fn round_trip() {
    let settings = Settings {
        color_scheme: ColorScheme::Dark,
        default_zoom: 1.25,
        remember_zoom: true,
        last_zoom: 1.37,
        physical_size: true,
        budget_mib: 300,
    };
    assert_eq!(Settings::parse(&settings.serialize()), settings);
    for scheme in ColorScheme::ALL {
        let settings = Settings {
            color_scheme: scheme,
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&settings.serialize()), settings);
    }
    assert_eq!(
        Settings::parse(&Settings::default().serialize()),
        Settings::default()
    );
}

/// The file names every key, in percent for zooms, with comments.
#[test]
fn serialized_text() {
    let text = Settings {
        default_zoom: 1.5,
        ..Settings::default()
    }
    .serialize();
    for line in [
        "[view]",
        "color-scheme=system",
        "default-zoom=150",
        "remember-zoom=false",
        "last-zoom=100",
        "physical-size=false",
        "[memory]",
        "budget-mib=1024",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "missing {line:?} in\n{text}"
        );
    }
    assert!(text.starts_with("# md_viewer settings."));
    // Out-of-range values are written in range.
    let text = Settings {
        default_zoom: 7.0,
        last_zoom: -1.0,
        budget_mib: 1,
        ..Settings::default()
    }
    .serialize();
    assert!(text.contains("default-zoom=300\n"));
    assert!(text.contains("last-zoom=50\n"));
    assert!(text.contains(&format!("budget-mib={BUDGET_MIN_MIB}\n")));
}

/// Missing keys, unknown keys and groups, and bad values each fall back to
/// their own default without disturbing the others.
#[test]
fn bad_values_take_their_defaults() {
    let text = "\
[view]
color-scheme=purple
default-zoom=lots
remember-zoom=perhaps
last-zoom=nan
physical-size=true
unknown=1
[memory]
budget-mib=2048
[other]
x=y
";
    let settings = Settings::parse(text);
    assert_eq!(
        settings,
        Settings {
            physical_size: true,
            budget_mib: 2048,
            ..Settings::default()
        }
    );
    assert_eq!(Settings::parse(""), Settings::default());
    assert_eq!(Settings::parse("[view]\n"), Settings::default());
}

/// Text that is not a key file at all gives the defaults, and
/// `parse_checked` says why.
#[test]
fn not_a_key_file() {
    for text in [
        "just some words",
        "[view\ncolor-scheme=dark",
        "\u{0}",
        "[view]\ncolor-scheme=dark\u{0}\n",
    ] {
        assert_eq!(Settings::parse(text), Settings::default());
        assert!(Settings::parse_checked(text).is_err(), "{text:?}");
    }
}

/// Values are read case-insensitively where it makes sense, and clamped or
/// snapped into range.
#[test]
fn values_are_clamped() {
    let parse = |text: &str| Settings::parse(&format!("[view]\n{text}\n[memory]\n"));
    assert_eq!(
        parse("color-scheme= Light ").color_scheme,
        ColorScheme::Light
    );
    assert_eq!(parse("color-scheme=DARK").color_scheme, ColorScheme::Dark);
    assert_eq!(parse("default-zoom=130").default_zoom, 1.25);
    assert_eq!(parse("default-zoom=1000").default_zoom, 3.0);
    assert_eq!(parse("default-zoom=-5").default_zoom, 0.5);
    assert_eq!(parse("last-zoom=137.5").last_zoom, 1.375);
    assert_eq!(parse("last-zoom=1000").last_zoom, zoom::MAX);
    assert_eq!(parse("last-zoom=1").last_zoom, zoom::MIN);
    assert_eq!(parse("last-zoom=inf").last_zoom, 1.0);
    assert!(parse("remember-zoom=1").remember_zoom);
    let budget = |text: &str| Settings::parse(&format!("[memory]\nbudget-mib={text}\n")).budget_mib;
    assert_eq!(budget("1"), BUDGET_MIN_MIB);
    assert_eq!(budget("99999999999"), BUDGET_MAX_MIB);
    assert_eq!(budget("512"), 512);
    assert_eq!(budget("12.5"), BUDGET_DEFAULT_MIB);
}

/// The helpers behind the clamping.
#[test]
fn clamping_helpers() {
    assert_eq!(nearest_step(1.0), 1.0);
    assert_eq!(nearest_step(0.7), 0.67);
    assert_eq!(nearest_step(9.0), 3.0);
    assert_eq!(nearest_step(f64::NAN), 1.0);
    assert!(zoom::STEPS.iter().all(|step| nearest_step(*step) == *step));
    assert_eq!(clamp_zoom(0.1), zoom::MIN);
    assert_eq!(clamp_zoom(1.3), 1.3);
    assert_eq!(clamp_zoom(f64::INFINITY), 1.0);
    assert_eq!(clamp_budget(i64::MIN), BUDGET_MIN_MIB);
    assert_eq!(clamp_budget(i64::MAX), BUDGET_MAX_MIB);
    let normalized = Settings {
        default_zoom: 1.3,
        last_zoom: 10.0,
        budget_mib: u32::MAX,
        ..Settings::default()
    }
    .normalized();
    assert_eq!(
        (
            normalized.default_zoom,
            normalized.last_zoom,
            normalized.budget_mib
        ),
        (1.25, zoom::MAX, BUDGET_MAX_MIB)
    );
}

/// A new window opens at the default zoom, or at the last one when it is
/// remembered.
#[test]
fn initial_zoom() {
    let settings = Settings {
        default_zoom: 1.5,
        last_zoom: 0.8,
        ..Settings::default()
    };
    assert_eq!(settings.initial_zoom(), 1.5);
    let remembered = Settings {
        remember_zoom: true,
        ..settings
    };
    assert_eq!(remembered.initial_zoom(), 0.8);
}

/// The budget in bytes, clamped like the file.
#[test]
fn budget_bytes() {
    let budget = |mib| {
        Settings {
            budget_mib: mib,
            ..Settings::default()
        }
        .budget_bytes()
    };
    assert_eq!(budget(512), 512 * 1024 * 1024);
    assert_eq!(budget(0), BUDGET_MIN_MIB as usize * 1024 * 1024);
    assert_eq!(budget(u32::MAX), BUDGET_MAX_MIB as usize * 1024 * 1024);
}

/// The "physical size" factor: 96 logical pixels per inch is 1.0, denser
/// monitors enlarge, coarser ones shrink, within 0.5-2.0, and monitors that
/// report no believable size are left alone.
#[test]
fn physical_factors() {
    // 1920 px over 508 mm is exactly 96 px per inch.
    assert_eq!(physical_factor(1920, 508), 1.0);
    // A 24" 1080p monitor (527 mm): slightly coarser.
    assert_eq!(physical_factor(1920, 527), 0.96);
    // A 13" laptop at 200%: 1280 logical px over 286 mm.
    assert_eq!(physical_factor(1280, 286), 1.18);
    // Extremes are clamped.
    assert_eq!(physical_factor(3840, 100), 2.0);
    assert_eq!(physical_factor(640, 2000), 0.5);
    // No size, an aspect ratio for a size, or no pixels.
    assert_eq!(physical_factor(1920, 0), 1.0);
    assert_eq!(physical_factor(1920, 16), 1.0);
    assert_eq!(physical_factor(1920, -5), 1.0);
    assert_eq!(physical_factor(0, 500), 1.0);
}

/// The settings file lives in its own folder under the configuration
/// folder.
#[test]
fn config_path_layout() {
    assert_eq!(
        config_path(Path::new("/home/user/.config")),
        Path::new("/home/user/.config/md_viewer/settings.ini")
    );
}

/// On first run the file is created (with its folder) holding every key at
/// its default, and reads back as the defaults.
#[test]
fn first_run_creates_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = config_path(dir.path());
    let loaded = load_or_create(&path);
    assert_eq!(loaded.settings, Settings::default());
    assert!(loaded.created);
    assert_eq!(loaded.problem, None);
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(text, Settings::default().serialize());
    // The second run reads it.
    let again = load_or_create(&path);
    assert!(!again.created);
    assert_eq!(again.problem, None);
    assert_eq!(again.settings, Settings::default());
    // Nothing else is left in the folder.
    let names: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("settings.ini")]);
}

/// An existing file is read and never rewritten on startup, whether it is
/// valid, partly invalid or not a key file at all.
#[test]
fn existing_files_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = config_path(dir.path());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let cases: [(&[u8], Settings, bool); 4] = [
        (
            b"[view]\ncolor-scheme=dark\n# a comment of mine\n",
            Settings {
                color_scheme: ColorScheme::Dark,
                ..Settings::default()
            },
            false,
        ),
        (
            b"[view]\ndefault-zoom=banana\n[memory]\nbudget-mib=256\n",
            Settings {
                budget_mib: 256,
                ..Settings::default()
            },
            false,
        ),
        (b"this is not a key file", Settings::default(), true),
        (b"[view]\ncolor-scheme=\xff\n", Settings::default(), true),
    ];
    for (bytes, expected, problem) in cases {
        fs::write(&path, bytes).unwrap();
        let loaded = load_or_create(&path);
        assert_eq!(loaded.settings, expected);
        assert!(!loaded.created);
        assert_eq!(loaded.problem.is_some(), problem, "{loaded:?}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "the file was changed");
    }
}

/// A settings "file" that is too large or not a regular file gives the
/// defaults and a problem, and is not replaced.
#[test]
fn unreadable_files_give_the_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = config_path(dir.path());
    fs::create_dir_all(&path).unwrap();
    let loaded = load_or_create(&path);
    assert_eq!(loaded.settings, Settings::default());
    assert!(!loaded.created);
    assert!(loaded.problem.unwrap().contains("cannot read"));
    assert!(path.is_dir());

    let path = dir.path().join("large.ini");
    fs::write(&path, vec![b'#'; MAX_FILE_BYTES as usize + 1]).unwrap();
    assert!(load_or_create(&path).problem.is_some());
}

/// When the file cannot be created (its folder is a link to nowhere, so
/// the file is missing but the folder cannot be made), the defaults are
/// used and the problem is reported; a folder whose place is taken by a
/// file is reported too.
#[test]
fn uncreatable_file_reports_a_problem() {
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(
        dir.path().join("nowhere/at/all"),
        dir.path().join("md_viewer"),
    )
    .unwrap();
    let loaded = load_or_create(&config_path(dir.path()));
    assert_eq!(loaded.settings, Settings::default());
    assert!(!loaded.created);
    assert!(loaded.problem.unwrap().contains("cannot create"));

    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("md_viewer"), "not a folder").unwrap();
    let loaded = load_or_create(&config_path(dir.path()));
    assert_eq!(loaded.settings, Settings::default());
    assert!(loaded.problem.is_some());
    assert_eq!(
        fs::read(dir.path().join("md_viewer")).unwrap(),
        b"not a folder"
    );
}

/// Saving replaces the file with the new settings in one step, leaving no
/// temporary file behind.
#[test]
fn save_replaces_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = config_path(dir.path());
    save(&path, &Settings::default()).unwrap();
    let changed = Settings {
        remember_zoom: true,
        last_zoom: 2.0,
        ..Settings::default()
    };
    save(&path, &changed).unwrap();
    assert_eq!(load_or_create(&path).settings, changed);
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

/// Every colour scheme has a file key that names it back, and a label.
#[test]
fn color_scheme_keys() {
    for scheme in ColorScheme::ALL {
        assert_eq!(ColorScheme::from_key(scheme.key()), Some(scheme));
        assert!(!scheme.label().is_empty());
    }
    assert_eq!(ColorScheme::from_key("auto"), None);
    assert_eq!(ColorScheme::default(), ColorScheme::System);
}
