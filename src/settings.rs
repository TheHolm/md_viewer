//! The viewer's persistent settings: what they are, their defaults and
//! limits, and the settings file they are kept in.
//!
//! The file is a GLib key file (`.ini` style) at
//! `$XDG_CONFIG_HOME/md_viewer/settings.ini` (see [`config_path`]). It is
//! created with every key at its default the first time the viewer starts
//! ([`load_or_create`]) and saved whenever a setting is changed in the
//! Preferences dialog ([`save`]). A broken or hand-edited file never stops
//! the viewer: every key that is missing, unreadable or out of range falls
//! back to its default, and the file is not rewritten until a setting is
//! changed. This file is the only one the viewer ever writes; it never
//! modifies the documents it shows.

use crate::zoom;
use gtk4::glib;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The folder the settings file is in, under the user's configuration
/// folder.
pub const DIR_NAME: &str = "md_viewer";

/// The settings file's name.
pub const FILE_NAME: &str = "settings.ini";

/// The largest settings file read, in bytes; anything larger is not a
/// settings file and is ignored (the defaults are used).
pub const MAX_FILE_BYTES: u64 = 64 * 1024;

/// The smallest memory budget that can be set, in MiB.
pub const BUDGET_MIN_MIB: u32 = 128;

/// The largest memory budget that can be set, in MiB.
pub const BUDGET_MAX_MIB: u32 = 8192;

/// The default memory budget, in MiB: `graphics::DOCUMENT_BUDGET`.
pub const BUDGET_DEFAULT_MIB: u32 = (crate::graphics::DOCUMENT_BUDGET / (1024 * 1024)) as u32;

/// The pixel density pictures are designed for when "physical size" is on:
/// the CSS pixel, 96 per inch.
pub const REFERENCE_PPI: f64 = 96.0;

/// The smallest and largest factor "physical size" scales the page by.
pub const PHYSICAL_MIN: f64 = 0.5;
pub const PHYSICAL_MAX: f64 = 2.0;

/// A monitor reporting a width below this (in millimetres) is taken to
/// report no real size (virtual machines, projectors and some EDIDs give
/// 0 or an aspect ratio such as 16 x 9), and "physical size" leaves the
/// page at its logical size there.
pub const MIN_MONITOR_MM: i32 = 100;

/// The key file groups and keys.
const VIEW: &str = "view";
const MEMORY: &str = "memory";
const COLOR_SCHEME: &str = "color-scheme";
const DEFAULT_ZOOM: &str = "default-zoom";
const REMEMBER_ZOOM: &str = "remember-zoom";
const LAST_ZOOM: &str = "last-zoom";
const PHYSICAL_SIZE: &str = "physical-size";
const BUDGET_MIB: &str = "budget-mib";

/// Light or dark: follow the desktop, or force one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorScheme {
    /// Follow the desktop's light/dark preference.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

impl ColorScheme {
    /// Every scheme, in the order the Preferences dialog lists them.
    pub const ALL: [ColorScheme; 3] = [ColorScheme::System, ColorScheme::Light, ColorScheme::Dark];

    /// The value written in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            ColorScheme::System => "system",
            ColorScheme::Light => "light",
            ColorScheme::Dark => "dark",
        }
    }

    /// The scheme a settings file value names (case-insensitive, spaces
    /// around it ignored), or `None` for anything else.
    pub fn from_key(value: &str) -> Option<ColorScheme> {
        let value = value.trim();
        ColorScheme::ALL
            .into_iter()
            .find(|scheme| scheme.key().eq_ignore_ascii_case(value))
    }

    /// The name shown in the Preferences dialog.
    pub fn label(self) -> &'static str {
        match self {
            ColorScheme::System => "Follow System",
            ColorScheme::Light => "Light",
            ColorScheme::Dark => "Dark",
        }
    }
}

/// Everything the viewer remembers between runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Light, dark, or as the desktop says.
    pub color_scheme: ColorScheme,
    /// The zoom new windows open at and Ctrl+0 returns to, one of
    /// `zoom::STEPS` (1.0 = 100%).
    pub default_zoom: f64,
    /// Whether new windows open at the zoom last used instead of
    /// [`Settings::default_zoom`].
    pub remember_zoom: bool,
    /// The zoom last used in any window, between `zoom::MIN` and `zoom::MAX`.
    pub last_zoom: f64,
    /// Whether the page is scaled so it has the same physical size on every
    /// monitor (see [`physical_factor`]), instead of the same logical size.
    pub physical_size: bool,
    /// The most memory one document's pictures may hold, in MiB, between
    /// [`BUDGET_MIN_MIB`] and [`BUDGET_MAX_MIB`].
    pub budget_mib: u32,
}

impl Default for Settings {
    /// Follow the system's colours, 100% zoom (not remembered), logical
    /// sizes and a budget of [`BUDGET_DEFAULT_MIB`].
    fn default() -> Self {
        Settings {
            color_scheme: ColorScheme::System,
            default_zoom: 1.0,
            remember_zoom: false,
            last_zoom: 1.0,
            physical_size: false,
            budget_mib: BUDGET_DEFAULT_MIB,
        }
    }
}

impl Settings {
    /// Reads settings from the text of a settings file. Never fails: a key
    /// that is missing, malformed or out of range takes its default (a zoom
    /// or budget out of range is clamped into it, and the default zoom is
    /// moved to the nearest zoom step), and text that is not a key file at
    /// all gives the defaults.
    pub fn parse(text: &str) -> Settings {
        Settings::parse_checked(text).unwrap_or_default()
    }

    /// Like [`Settings::parse`], but fails with GLib's message when the text
    /// is not a key file at all (so the caller can say so).
    pub fn parse_checked(text: &str) -> Result<Settings, String> {
        // GLib takes the text as a C string: a NUL byte cannot be passed.
        if text.contains('\0') {
            return Err("the file contains a NUL byte".to_string());
        }
        let file = glib::KeyFile::new();
        file.load_from_data(text, glib::KeyFileFlags::NONE)
            .map_err(|error| error.to_string())?;
        let defaults = Settings::default();
        let percent = |key: &str| {
            file.double(VIEW, key)
                .ok()
                .filter(|value| value.is_finite())
                .map(|value| value / 100.0)
        };
        Ok(Settings {
            color_scheme: file
                .string(VIEW, COLOR_SCHEME)
                .ok()
                .and_then(|value| ColorScheme::from_key(&value))
                .unwrap_or(defaults.color_scheme),
            default_zoom: percent(DEFAULT_ZOOM)
                .map(nearest_step)
                .unwrap_or(defaults.default_zoom),
            remember_zoom: file
                .boolean(VIEW, REMEMBER_ZOOM)
                .unwrap_or(defaults.remember_zoom),
            last_zoom: percent(LAST_ZOOM)
                .map(clamp_zoom)
                .unwrap_or(defaults.last_zoom),
            physical_size: file
                .boolean(VIEW, PHYSICAL_SIZE)
                .unwrap_or(defaults.physical_size),
            budget_mib: file
                .int64(MEMORY, BUDGET_MIB)
                .map(clamp_budget)
                .unwrap_or(defaults.budget_mib),
        })
    }

    /// The settings file text for these settings: every key, each after a
    /// comment saying what it does and what values it takes, so the file
    /// can be edited by hand.
    pub fn serialize(&self) -> String {
        let settings = self.normalized();
        format!(
            "# md_viewer settings. Changed from the Preferences dialog (Ctrl+,);\n\
             # it can be edited by hand too. A missing or invalid value takes its\n\
             # default.\n\
             \n\
             [{VIEW}]\n\
             # Light or dark: system (follow the desktop), light or dark.\n\
             {COLOR_SCHEME}={}\n\
             # The zoom new windows open at and Ctrl+0 returns to, in percent:\n\
             # one of {}.\n\
             {DEFAULT_ZOOM}={}\n\
             # Open new windows at the zoom last used instead: true or false.\n\
             {REMEMBER_ZOOM}={}\n\
             # The zoom last used, in percent (kept by the viewer).\n\
             {LAST_ZOOM}={}\n\
             # Keep the page the same physical size on every monitor, from the\n\
             # monitor's size in millimetres: true or false.\n\
             {PHYSICAL_SIZE}={}\n\
             \n\
             [{MEMORY}]\n\
             # The most memory one document's pictures may hold, in MiB\n\
             # ({BUDGET_MIN_MIB} to {BUDGET_MAX_MIB}).\n\
             {BUDGET_MIB}={}\n",
            settings.color_scheme.key(),
            step_list(),
            percent_text(settings.default_zoom),
            settings.remember_zoom,
            percent_text(settings.last_zoom),
            settings.physical_size,
            settings.budget_mib,
        )
    }

    /// These settings with every value moved into its allowed range (as
    /// [`Settings::parse`] would read them back).
    pub fn normalized(self) -> Settings {
        Settings {
            default_zoom: nearest_step(self.default_zoom),
            last_zoom: clamp_zoom(self.last_zoom),
            budget_mib: clamp_budget(i64::from(self.budget_mib)),
            ..self
        }
    }

    /// The zoom a new window opens at: the last zoom used if it is
    /// remembered, otherwise the default zoom.
    pub fn initial_zoom(&self) -> f64 {
        if self.remember_zoom {
            clamp_zoom(self.last_zoom)
        } else {
            nearest_step(self.default_zoom)
        }
    }

    /// The memory budget in bytes.
    pub fn budget_bytes(&self) -> usize {
        clamp_budget(i64::from(self.budget_mib)) as usize * 1024 * 1024
    }
}

/// The zoom step nearest to `level` (100% for a level that is not a finite
/// number).
pub fn nearest_step(level: f64) -> f64 {
    if !level.is_finite() {
        return 1.0;
    }
    zoom::STEPS
        .into_iter()
        .min_by(|a, b| (a - level).abs().total_cmp(&(b - level).abs()))
        .unwrap_or(1.0)
}

/// `level` clamped to `zoom::MIN..=zoom::MAX` (100% if it is not a finite
/// number).
pub fn clamp_zoom(level: f64) -> f64 {
    if level.is_finite() {
        level.clamp(zoom::MIN, zoom::MAX)
    } else {
        1.0
    }
}

/// A memory budget in MiB clamped to [`BUDGET_MIN_MIB`]..=[`BUDGET_MAX_MIB`].
pub fn clamp_budget(mib: i64) -> u32 {
    mib.clamp(i64::from(BUDGET_MIN_MIB), i64::from(BUDGET_MAX_MIB)) as u32
}

/// A zoom level as the percentage written in the settings file: a whole
/// number, or with one decimal for a pinch zoom between whole percents.
fn percent_text(level: f64) -> String {
    let percent = (level * 1000.0).round() / 10.0;
    if percent.fract() == 0.0 {
        format!("{percent:.0}")
    } else {
        format!("{percent:.1}")
    }
}

/// The zoom steps as the list of percentages in the settings file's comment.
fn step_list() -> String {
    zoom::STEPS
        .iter()
        .map(|step| percent_text(*step))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The factor "physical size" scales the page by on a monitor `width_px`
/// logical pixels and `width_mm` millimetres wide: its logical pixels per
/// inch over [`REFERENCE_PPI`], so 96 logical pixels are one inch on it.
/// Rounded to hundredths (so a monitor reporting a millimetre more or less
/// does not re-render everything), clamped to
/// [`PHYSICAL_MIN`]..=[`PHYSICAL_MAX`], and 1.0 when the monitor reports no
/// believable size (narrower than [`MIN_MONITOR_MM`], or no pixels).
pub fn physical_factor(width_px: i32, width_mm: i32) -> f64 {
    if width_px <= 0 || width_mm < MIN_MONITOR_MM {
        return 1.0;
    }
    let ppi = f64::from(width_px) / (f64::from(width_mm) / 25.4);
    let factor = (ppi / REFERENCE_PPI * 100.0).round() / 100.0;
    factor.clamp(PHYSICAL_MIN, PHYSICAL_MAX)
}

/// The settings file under the user's configuration folder `base`
/// (`glib::user_config_dir()`, i.e. `$XDG_CONFIG_HOME` or `~/.config`).
pub fn config_path(base: &Path) -> PathBuf {
    base.join(DIR_NAME).join(FILE_NAME)
}

/// What [`load_or_create`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The settings to use (the defaults when the file was missing or could
    /// not be read).
    pub settings: Settings,
    /// True when the file did not exist and was created with the defaults.
    pub created: bool,
    /// What went wrong reading or creating the file, for a warning; the
    /// viewer runs on with [`Loaded::settings`] either way.
    pub problem: Option<String>,
}

/// Reads the settings file at `path`; a missing file is created with every
/// key at its default (and its folder with it). An existing file is never
/// changed here, even if some of its values are invalid: they take their
/// defaults until a setting is changed and the file saved. A file that is
/// not a regular file, too large, not UTF-8 or not a key file at all gives
/// the defaults and a problem to report; so does failing to create a
/// missing one (a read-only home folder).
pub fn load_or_create(path: &Path) -> Loaded {
    let problem = |message: String| Loaded {
        settings: Settings::default(),
        created: false,
        problem: Some(message),
    };
    match crate::read_limited(path, MAX_FILE_BYTES) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => match Settings::parse_checked(&text) {
                Ok(settings) => Loaded {
                    settings,
                    created: false,
                    problem: None,
                },
                Err(error) => problem(format!("invalid settings file, using defaults: {error}")),
            },
            Err(_) => problem("settings file is not UTF-8 text, using defaults".to_string()),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let settings = Settings::default();
            match save(path, &settings) {
                Ok(()) => Loaded {
                    settings,
                    created: true,
                    problem: None,
                },
                Err(error) => problem(format!("cannot create settings file: {error}")),
            }
        }
        Err(error) => problem(format!(
            "cannot read settings file, using defaults: {error}"
        )),
    }
}

/// Writes `settings` to the settings file at `path`, creating its folder if
/// needed. The text goes to a temporary file in the same folder first,
/// which then replaces the old file in one step, so a crash or a full disk
/// never leaves a half-written settings file.
pub fn save(path: &Path, settings: &Settings) -> io::Result<()> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?;
    fs::create_dir_all(folder)?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let mut temporary_name = std::ffi::OsString::from(".");
    temporary_name.push(name);
    temporary_name.push(format!(".{}.tmp", std::process::id()));
    let temporary = folder.join(temporary_name);
    let written = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(settings.serialize().as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Percentages are written whole, or with one decimal when between
    /// whole percents.
    #[test]
    fn percent_text_rounds_to_tenths() {
        assert_eq!(percent_text(1.0), "100");
        assert_eq!(percent_text(0.67), "67");
        assert_eq!(percent_text(1.234), "123.4");
        assert_eq!(percent_text(3.0), "300");
    }

    /// The comment lists every zoom step as a percentage.
    #[test]
    fn step_list_names_every_step() {
        assert_eq!(
            step_list(),
            "50, 67, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300"
        );
    }

    /// A temporary file left by a failed save is removed: saving into a
    /// path whose name is a folder fails at the rename, and only the folder
    /// remains.
    #[test]
    fn failed_save_removes_its_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.ini");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("keep"), "x").unwrap();
        assert!(save(&path, &Settings::default()).is_err());
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("settings.ini")]);
    }

    /// A path with no folder or no file name cannot be saved to.
    #[test]
    fn save_needs_a_folder_and_a_name() {
        assert!(save(Path::new("settings.ini"), &Settings::default()).is_err());
        assert!(save(Path::new("/"), &Settings::default()).is_err());
    }
}
