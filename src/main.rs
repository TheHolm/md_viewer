//! The GTK4/libadwaita front-end of `md_viewer`.
//!
//! Deliberately thin: it parses the command line, builds a window around a
//! read-only text view, and maps the library's blocks onto it: text blocks
//! become tagged text, tables, code blocks and diagrams become widgets
//! anchored in the text. Graphics are rendered by the library's worker pool
//! (`md_viewer::progressive`) and blocks are appended as they complete. All
//! Markdown handling lives in the library (`src/lib.rs`).

use adw::prelude::*;
use clap::Parser;
use gtk4::glib::translate::IntoGlib;
use gtk4::{gdk, gio, glib, pango};
use md_viewer::graphics::{self, Image, RasterSettings, Rendered};
use md_viewer::links::{self, Anchors, FileFacts, LinkAction, LinkRanges, Resolved};
use md_viewer::menu::{self, Item};
use md_viewer::progressive::{self, Job, Phase, Pool, Progress};
use md_viewer::search::{self, Matcher, SearchMode, Unit};
use md_viewer::settings::{self, ColorScheme, Settings};
use md_viewer::zoom::{self, Zoom};
use md_viewer::{
    label_text, Align, Block, Diagram, ImageRef, ImageState, Inline, LabelLink, LabelText, Math,
    Origin, Style, StyledRun, Table, Target, APP_ID,
};
use md_viewer::{layout, CodeBlock};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

/// The name of the text tag that centres display math on its line.
const DISPLAY_MATH_TAG: &str = "math-display";

/// The text tag marking a matched search string.
const SEARCH_MATCH_TAG: &str = "search-match";

/// The text tag marking the current search match.
const SEARCH_CURRENT_TAG: &str = "search-current";

/// The colour a matched search string is drawn in, as 8-bit RGB
/// (`#rrggbb`); Pango attributes need `layout::pango_channel` to widen them
/// to 16 bits.
const SEARCH_MATCH_RGB: (u8, u8, u8) = (255, 213, 0);
const SEARCH_CURRENT_RGB: (u8, u8, u8) = (255, 145, 0);

/// The text colour drawn on a highlighted label (black on the light
/// background, readable in both themes).
const SEARCH_TEXT_RGB: (u8, u8, u8) = (0, 0, 0);

/// How often rendered graphics are collected from the workers while a
/// document loads, in milliseconds (about once a frame).
const POLL_MS: u64 = 16;

/// How long after the last zoom step graphics are re-rendered, in
/// milliseconds; until then they are shown stretched.
const REZOOM_DELAY_MS: u64 = 150;

/// How long after the last change the settings file is saved, in
/// milliseconds (a pinch or a spin button changes settings many times a
/// second; the file is written once they settle, and at the latest when the
/// application quits).
const SAVE_DELAY_MS: u64 = 500;

/// How often, and how many times, the theme's text colour is checked
/// after the desktop switches between light and dark (GTK recomputes the
/// styles on a later frame, not when the switch is announced).
const THEME_POLL_MS: u64 = 50;
const THEME_POLL_TRIES: u32 = 20;

/// Styling for the widgets the document is built from (tables, code cards,
/// diagrams, the loading cover). Colours derive from the theme's text
/// colour, so light and dark themes both work; diagrams sit on a white card
/// in either theme, because Mermaid's colours assume a light background.
const CSS: &str = r#"
.md-table {
  border: 1px solid alpha(currentColor, 0.25);
  border-radius: 6px;
}
.md-cell {
  border-right: 1px solid alpha(currentColor, 0.15);
  border-bottom: 1px solid alpha(currentColor, 0.15);
}
.md-cell:not(.md-cell-text) {
  padding: 6px 10px;
}
.md-cell-text > label {
  padding: 6px 10px;
}
.md-cell.md-last-column {
  border-right: none;
}
.md-cell.md-last-row {
  border-bottom: none;
}
.md-cell.md-header {
  background-color: alpha(currentColor, 0.08);
}
.md-cell.md-stripe {
  background-color: alpha(currentColor, 0.03);
}
.md-cell.md-cell-selected {
  background-color: alpha(@accent_bg_color, 0.35);
}
.md-diagram {
  background-color: #ffffff;
  border: 1px solid alpha(currentColor, 0.2);
  border-radius: 6px;
  padding: 12px;
}
.md-diagram.md-search-hit {
  box-shadow: 0 0 0 2px alpha(#f5c211, 0.55);
}
.md-diagram.md-search-current {
  box-shadow: 0 0 0 3px alpha(#f08c00, 0.65);
}
.md-image.md-search-hit {
  box-shadow: 0 0 0 2px alpha(#f5c211, 0.55);
}
.md-image.md-search-current {
  box-shadow: 0 0 0 3px alpha(#f08c00, 0.65);
}
.md-code {
  background-color: alpha(currentColor, 0.06);
  border: 1px solid alpha(currentColor, 0.15);
  border-radius: 6px;
}
.md-code-header {
  padding: 2px 2px 0px 10px;
}
.md-code-text {
  padding: 2px 10px 10px 10px;
}
.md-loading-cover {
  background-color: @view_bg_color;
}
"#;

/// Command line arguments. `--version` prints the contents of the `VERSION`
/// file (via `md_viewer::version`), not the copy in `Cargo.toml`.
#[derive(Parser, Debug)]
#[command(version = md_viewer::version(), about = "View a Markdown document")]
struct Args {
    /// The Markdown file to view. Without it the window starts empty, with
    /// a button to open a document.
    file: Option<PathBuf>,
}

/// Parses the command line and runs the application.
///
/// The arguments are parsed with clap before GTK starts, and GTK is then
/// given only the program name, so GApplication never tries to interpret
/// them itself.
fn main() -> glib::ExitCode {
    let args = Args::parse();
    let app = adw::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    // Before GTK starts, so a SIGTERM during a slow start (a busy machine)
    // also quits cleanly instead of killing the process.
    quit_on_signals(&app);
    app.connect_startup(|app| {
        load_settings();
        load_css();
        gtk4::Window::set_default_icon_name(APP_ID);
        app.set_accels_for_action("win.open", &["<Control>o"]);
        app.set_accels_for_action("win.find", &["<Control>f"]);
        app.set_accels_for_action("window.close", &["<Control>w"]);
        app.set_accels_for_action(
            "win.zoom-in",
            &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
        );
        app.set_accels_for_action("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]);
        app.set_accels_for_action("win.zoom-reset", &["<Control>0", "<Control>KP_0"]);
        app.set_accels_for_action("win.preferences", &["<Control>comma"]);
    });
    // A settings change still waiting to be saved is saved before quitting.
    app.connect_shutdown(|_| prefs().flush());
    app.connect_activate(move |app| {
        let window = DocWindow::new(app);
        if let Some(file) = &args.file {
            open_file(&window, file.clone(), Origin::CommandLine);
        }
    });
    app.run_with_args(&[env!("CARGO_PKG_NAME")])
}

/// Reads the settings file (creating it with the defaults on first run,
/// see `settings::load_or_create`) and makes it the application's settings.
/// A file that cannot be read or created is reported on stderr once; the
/// viewer then runs on the defaults. Run at startup, after the command line
/// was parsed, so `--help` and `--version` create nothing.
fn load_settings() {
    let path = settings::config_path(&glib::user_config_dir());
    let loaded = settings::load_or_create(&path);
    if let Some(problem) = &loaded.problem {
        eprintln!("{}", settings_warning(&path, problem));
    }
    prefs().install(loaded.settings, Some(path));
}

/// The warning printed when the settings file at `path` cannot be read,
/// created or saved (hidden characters in the path written out).
fn settings_warning(path: &Path, problem: &str) -> String {
    format!(
        "md_viewer: {}: {problem}",
        md_viewer::hidden::display_safe(&path.display().to_string())
    )
}

/// The application's settings, shared by every window (GTK runs on one
/// thread, so one instance per thread is one per application), where they
/// are saved, and the windows that follow them.
#[derive(Default)]
struct Prefs {
    /// The current settings.
    settings: Cell<Settings>,
    /// The settings file, or `None` to keep the settings in memory only
    /// (before startup, and in the unit tests, which must never write the
    /// user's settings).
    path: RefCell<Option<PathBuf>>,
    /// A save waiting for changes to settle (see [`SAVE_DELAY_MS`]).
    save_pending: RefCell<Option<glib::SourceId>>,
    /// True once a failed save was reported, so it is reported only once.
    save_failed: Cell<bool>,
    /// Every window, to apply a changed setting to.
    windows: RefCell<Vec<Weak<DocWindow>>>,
    /// True once the light/dark switch is followed (see
    /// [`Prefs::watch_theme`]).
    watching_theme: Cell<bool>,
}

thread_local! {
    /// The settings of the application running on this thread.
    static PREFS: Rc<Prefs> = Rc::new(Prefs::default());
}

/// The application's settings (see [`Prefs`]).
fn prefs() -> Rc<Prefs> {
    PREFS.with(Rc::clone)
}

impl Prefs {
    /// Takes `settings`, read at startup, saving later changes to `path`
    /// (none: memory only), and applies the colour scheme.
    fn install(&self, settings: Settings, path: Option<PathBuf>) {
        self.settings.set(settings.normalized());
        self.path.replace(path);
        apply_color_scheme(settings.color_scheme);
    }

    /// The current settings.
    fn get(&self) -> Settings {
        self.settings.get()
    }

    /// Adds `window` to the windows that follow changed settings.
    fn register(&self, window: &Rc<DocWindow>) {
        let mut windows = self.windows.borrow_mut();
        windows.retain(|window| window.strong_count() > 0);
        windows.push(Rc::downgrade(window));
    }

    /// The windows still open.
    fn windows(&self) -> Vec<Rc<DocWindow>> {
        self.windows
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }

    /// Changes the settings with `change` (values are moved into range),
    /// applies what changed to every window at once and saves the file
    /// shortly after. Returns true if anything changed.
    fn update(&self, change: impl FnOnce(&mut Settings)) -> bool {
        let old = self.get();
        let mut new = old;
        change(&mut new);
        let new = new.normalized();
        if new == old {
            return false;
        }
        self.settings.set(new);
        if new.color_scheme != old.color_scheme {
            apply_color_scheme(new.color_scheme);
        }
        for window in self.windows() {
            if new.default_zoom != old.default_zoom {
                window.set_zoom_home(new.default_zoom);
            }
            if new.physical_size != old.physical_size {
                window.update_physical();
            }
            if new.budget_mib != old.budget_mib {
                window.set_budget(new.budget_bytes());
            }
        }
        self.schedule_save();
        true
    }

    /// Remembers `level` as the zoom last chosen in any window; it is saved
    /// only while "remember zoom" is on (otherwise it is only kept in case
    /// that is switched on).
    fn note_zoom(&self, level: f64) {
        let mut settings = self.get();
        let level = settings::clamp_zoom(level);
        if settings.last_zoom == level {
            return;
        }
        settings.last_zoom = level;
        self.settings.set(settings);
        if settings.remember_zoom {
            self.schedule_save();
        }
    }

    /// Saves the settings once changes have settled for [`SAVE_DELAY_MS`]
    /// (nothing is saved without a settings file).
    fn schedule_save(&self) {
        if self.path.borrow().is_none() {
            return;
        }
        if let Some(pending) = self.save_pending.take() {
            pending.remove();
        }
        let pending = glib::timeout_add_local_once(Duration::from_millis(SAVE_DELAY_MS), || {
            let prefs = prefs();
            prefs.save_pending.replace(None);
            prefs.save_now();
        });
        self.save_pending.replace(Some(pending));
    }

    /// Saves a change still waiting to be saved, now.
    fn flush(&self) {
        if let Some(pending) = self.save_pending.take() {
            pending.remove();
            self.save_now();
        }
    }

    /// Writes the settings file; a failure is reported on stderr the first
    /// time only.
    fn save_now(&self) {
        let Some(path) = self.path.borrow().clone() else {
            return;
        };
        if let Err(error) = settings::save(&path, &self.get()) {
            if !self.save_failed.replace(true) {
                let problem = format!("cannot save settings: {error}");
                eprintln!("{}", settings_warning(&path, &problem));
            }
        }
    }

    /// Follows the desktop (or the colour scheme setting) switching between
    /// light and dark, or into high contrast: every window draws its
    /// formulas again in the new text colour (see
    /// [`DocWindow::follow_theme`]). Connected once, for the first window.
    fn watch_theme(&self) {
        if self.watching_theme.replace(true) {
            return;
        }
        let manager = adw::StyleManager::default();
        let follow = |_: &adw::StyleManager| {
            for window in prefs().windows() {
                window.follow_theme();
            }
        };
        manager.connect_dark_notify(follow);
        manager.connect_high_contrast_notify(follow);
    }
}

/// Makes the application light, dark or follow the desktop.
fn apply_color_scheme(scheme: ColorScheme) {
    adw::StyleManager::default().set_color_scheme(adw_color_scheme(scheme));
}

/// libadwaita's name for a colour scheme setting.
fn adw_color_scheme(scheme: ColorScheme) -> adw::ColorScheme {
    match scheme {
        ColorScheme::System => adw::ColorScheme::Default,
        ColorScheme::Light => adw::ColorScheme::ForceLight,
        ColorScheme::Dark => adw::ColorScheme::ForceDark,
    }
}

/// The Preferences dialog and its rows (kept so the tests can work them;
/// the application itself only presents the dialog).
#[cfg_attr(not(test), allow(dead_code))]
struct PrefsDialog {
    /// The dialog itself.
    dialog: adw::PreferencesDialog,
    /// Light, dark or follow the system.
    scheme: adw::ComboRow,
    /// The default zoom, one of the zoom steps.
    default_zoom: adw::ComboRow,
    /// Whether new windows open at the zoom last used.
    remember_zoom: adw::SwitchRow,
    /// Whether the page keeps its physical size across monitors.
    physical_size: adw::SwitchRow,
    /// The memory budget per document, in MiB.
    budget: adw::SpinRow,
    /// The footer line: version, author and the GitHub address, as text.
    about: gtk4::Label,
}

/// Builds the Preferences dialog showing the current settings; every change
/// in it applies at once to every window and is saved (see
/// [`Prefs::update`]).
fn preferences_dialog() -> PrefsDialog {
    let current = prefs().get();

    let schemes: Vec<&str> = ColorScheme::ALL
        .iter()
        .map(|scheme| scheme.label())
        .collect();
    let scheme = adw::ComboRow::builder()
        .title("Style")
        .model(&gtk4::StringList::new(&schemes))
        .selected(
            ColorScheme::ALL
                .iter()
                .position(|scheme| *scheme == current.color_scheme)
                .unwrap_or(0) as u32,
        )
        .build();
    scheme.connect_selected_notify(|row| {
        if let Some(scheme) = ColorScheme::ALL.get(row.selected() as usize) {
            prefs().update(|settings| settings.color_scheme = *scheme);
        }
    });

    let steps: Vec<String> = zoom::STEPS
        .iter()
        .map(|step| format!("{}%", (step * 100.0).round()))
        .collect();
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    let default_zoom = adw::ComboRow::builder()
        .title("Default Zoom")
        .subtitle("New windows open at it; Ctrl+0 returns to it")
        .model(&gtk4::StringList::new(&steps))
        .selected(
            zoom::STEPS
                .iter()
                .position(|step| *step == settings::nearest_step(current.default_zoom))
                .unwrap_or(0) as u32,
        )
        .build();
    default_zoom.connect_selected_notify(|row| {
        if let Some(step) = zoom::STEPS.get(row.selected() as usize) {
            prefs().update(|settings| settings.default_zoom = *step);
        }
    });

    let remember_zoom = adw::SwitchRow::builder()
        .title("Remember Last Zoom")
        .subtitle("Open new windows at the zoom last used instead")
        .active(current.remember_zoom)
        .build();
    remember_zoom.connect_active_notify(|row| {
        let active = row.is_active();
        prefs().update(|settings| settings.remember_zoom = active);
    });

    let physical_size = adw::SwitchRow::builder()
        .title("Same Physical Size on Every Monitor")
        .subtitle("Scale the page by each monitor's pixel density, from the size it reports")
        .active(current.physical_size)
        .build();
    physical_size.connect_active_notify(|row| {
        let active = row.is_active();
        prefs().update(|settings| settings.physical_size = active);
    });

    let budget = adw::SpinRow::with_range(
        f64::from(settings::BUDGET_MIN_MIB),
        f64::from(settings::BUDGET_MAX_MIB),
        64.0,
    );
    budget.set_title("Memory per Document (MiB)");
    budget.set_subtitle(
        "Pictures far from the view are dropped beyond it, and drawn again when scrolled to",
    );
    budget.set_digits(0);
    budget.set_value(f64::from(current.budget_mib));
    budget.connect_value_notify(|row| {
        let mib = row.value().round() as i64;
        prefs().update(|settings| settings.budget_mib = settings::clamp_budget(mib));
    });

    let appearance = adw::PreferencesGroup::builder().title("Appearance").build();
    appearance.add(&scheme);
    let zoom_group = adw::PreferencesGroup::builder().title("Zoom").build();
    zoom_group.add(&default_zoom);
    zoom_group.add(&remember_zoom);
    zoom_group.add(&physical_size);
    let memory = adw::PreferencesGroup::builder().title("Memory").build();
    memory.add(&budget);
    // A quiet footer: the version, the author and where the source is, as
    // plain text (not a link: the viewer opens nothing).
    let about = gtk4::Label::builder()
        .label(md_viewer::about_line())
        .selectable(true)
        .css_classes(["dim-label", "caption"])
        .halign(gtk4::Align::Center)
        .justify(gtk4::Justification::Center)
        .wrap(true)
        .margin_top(12)
        .build();
    let footer = adw::PreferencesGroup::new();
    footer.add(&about);
    let page = adw::PreferencesPage::new();
    page.add(&appearance);
    page.add(&zoom_group);
    page.add(&memory);
    page.add(&footer);
    let dialog = adw::PreferencesDialog::builder()
        .title("Preferences")
        .build();
    dialog.add(&page);
    PrefsDialog {
        dialog,
        scheme,
        default_zoom,
        remember_zoom,
        physical_size,
        budget,
        about,
    }
}

/// SIGINT and SIGTERM (the same numbers on Linux and FreeBSD).
const QUIT_SIGNALS: [i32; 2] = [2, 15];

/// Makes SIGINT (Ctrl+C in a terminal) and SIGTERM quit the application
/// cleanly through the main loop instead of killing the process outright.
/// The windows are closed first, so they disappear at once even if the
/// process itself cannot end yet (a thread stuck reading a file on a FUSE
/// mount that never answers keeps it alive until the mount answers).
fn quit_on_signals(app: &adw::Application) {
    for signal in QUIT_SIGNALS {
        let app = app.downgrade();
        glib_unix::unix_signal_add_local(signal, move || {
            if let Some(app) = app.upgrade() {
                for window in app.windows() {
                    window.close();
                }
                app.quit();
            }
            glib::ControlFlow::Continue
        });
    }
}

/// The name of the controllers that let go of the spot held after a zoom
/// (see `Session::release_anchor_on_input`), so the tests can find them.
const RELEASE_CONTROLLER: &str = "md-release-anchor";

/// Installs `css` for the whole application through `provider`.
fn add_css(provider: &gtk4::CssProvider, css: &str) {
    provider.load_from_string(css);
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Removes a provider added with [`add_css`] from the display (a closed
/// window's zoom CSS), so it is freed rather than kept for the rest of the
/// run.
fn remove_css(provider: &gtk4::CssProvider) {
    if let Some(display) = gdk::Display::default() {
        gtk4::style_context_remove_provider_for_display(&display, provider);
    }
}

/// Installs the document widget styling for the whole application.
fn load_css() {
    add_css(&gtk4::CssProvider::new(), CSS);
}

/// The widgets whose size follows the width of the document view.
///
/// Widgets anchored in a text view are only given their minimum size, so
/// each one's size request is recomputed from its content and the view
/// width on every frame; GTK caches measurements, so this is cheap, and a
/// request is only changed when the computed size differs. Doing it every
/// frame (rather than once) also picks up the final sizes after styling,
/// font and zoom changes.
#[derive(Default)]
struct Resizable {
    /// The horizontal scrollers around tables, with the last fit worked out
    /// for each (see [`layout::table_fit`]).
    tables: RefCell<Vec<(gtk4::ScrolledWindow, Cell<Option<TableFit>>)>>,
    /// Pictures (diagrams and standalone images) with their natural logical
    /// size (at the current zoom); scaled down (keeping the aspect ratio) when
    /// the view is narrower.
    pictures: RefCell<Vec<(gtk4::Picture, f32, f32)>>,
    /// Code cards with their nesting depth, as wide as the view allows.
    codes: RefCell<Vec<(gtk4::Box, usize)>>,
}

/// What a table's size was worked out from, and the result, so the search
/// for the narrowest width that gives the least height runs again only when
/// the view or the table's content (its narrowest and widest layouts)
/// changes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct TableFit {
    /// The view width the fit is for.
    view_width: i32,
    /// The table's narrowest width, wrapped as far as it goes.
    minimum: i32,
    /// The table's width with every cell on one line.
    natural: i32,
    /// The scroller's size and the width the table is laid out at.
    result: ((i32, i32), i32),
}

impl Resizable {
    /// Re-sizes every registered widget for a view `width` pixels wide;
    /// returns true if any size changed.
    fn update(&self, width: i32) -> bool {
        let mut changed = false;
        for (scroller, fit) in self.tables.borrow().iter() {
            let Some(grid) = scroller.child() else {
                continue;
            };
            let (minimum, natural, _, _) = grid.measure(gtk4::Orientation::Horizontal, -1);
            let cached = fit.get().filter(|fit| {
                (fit.view_width, fit.minimum, fit.natural) == (width, minimum, natural)
            });
            let result = cached.map_or_else(
                || {
                    // The table takes the room that cuts its height, and
                    // no more; a table too wide for the view scrolls.
                    let result = layout::table_fit(minimum, natural, width, |at| {
                        grid.measure(gtk4::Orientation::Vertical, at).1
                    });
                    fit.set(Some(TableFit {
                        view_width: width,
                        minimum,
                        natural,
                        result,
                    }));
                    result
                },
                |fit| fit.result,
            );
            let (size, _table_width) = result;
            if scroller.size_request() != size {
                scroller.set_size_request(size.0, size.1);
                changed = true;
            }
        }
        for (picture, natural_width, natural_height) in self.pictures.borrow().iter() {
            let size = layout::diagram_size(*natural_width, *natural_height, width);
            if picture.size_request() != size {
                picture.set_size_request(size.0, size.1);
                changed = true;
            }
        }
        for (card, indent) in self.codes.borrow().iter() {
            let card_width = layout::code_card_width(width, *indent);
            if card.size_request() != (card_width, -1) {
                card.set_size_request(card_width, -1);
                changed = true;
            }
        }
        changed
    }
}

/// Where a rendered graphic is shown, so a re-render (after a zoom) can
/// replace its picture in place.
struct Slot {
    /// The paintable showing the graphic.
    texture: ScaledTexture,
    /// The tag lowering an inline formula onto the baseline, if any.
    rise: Option<gtk4::TextTag>,
    /// The picture's entry in [`Resizable::pictures`], for a diagram or a
    /// standalone image (which are sized to the view width).
    picture: Option<usize>,
    /// The buffer offset the graphic (or its table) is at.
    offset: i32,
    /// How far the graphic reaches below the baseline, in pixels.
    depth: Cell<f32>,
    /// The bytes of pixels the graphic holds (0 once dropped).
    bytes: Cell<usize>,
    /// The bytes of its pixels when last drawn (kept when dropped).
    size: Cell<usize>,
    /// Identifies its pixel buffer (shared between graphics showing the
    /// same rendering, which the budget counts once).
    key: Cell<usize>,
    /// When it was last drawn (see [`Session::arrivals`]).
    arrived: Cell<u64>,
    /// Whether it holds its pixels, or was dropped to stay within the
    /// document's memory budget.
    held: Cell<Held>,
}

/// Whether a graphic on the page holds its pixels (see
/// [`Session::enforce_budget`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// Drawn with its pixels.
    Drawn,
    /// Dropped: a spinner of the same size stands in until it is near the
    /// view again.
    Dropped,
    /// Dropped, and asked to be rendered again in the run with this
    /// generation.
    Requested(u64),
    /// Not drawn because the graphics near the view already fill the
    /// document's budget; says so in its place.
    Limited,
    /// Still being rendered: its block went on the page without waiting
    /// for it (see [`Session::force_stalled`]), and a spinner stands in
    /// until it arrives.
    Pending,
    /// Was still being rendered when its block went on the page, then
    /// failed; says why in its place.
    Failed,
}

/// How many text lines square the spinner is that stands in for a display
/// formula, diagram or standalone image still being rendered (inline ones
/// get one line).
const BLOCK_PENDING_LINES: f64 = 2.0;

/// What a graphic over the document's memory budget shows in its place.
const DOCUMENT_LIMIT_MESSAGE: &str = "can't render: document memory limit reached";

impl Slot {
    /// A slot for a graphic shown by `texture` at buffer `offset`, with its
    /// baseline `rise` tag (inline math), its index among the resizable
    /// pictures (diagrams and standalone images) and its `depth` below the
    /// baseline; it holds no pixels until the session records them.
    fn new(
        texture: ScaledTexture,
        rise: Option<gtk4::TextTag>,
        picture: Option<usize>,
        offset: i32,
        depth: f32,
    ) -> Slot {
        Slot {
            texture,
            rise,
            picture,
            offset,
            depth: Cell::new(depth),
            bytes: Cell::new(0),
            size: Cell::new(0),
            key: Cell::new(0),
            arrived: Cell::new(0),
            held: Cell::new(Held::Drawn),
        }
    }

    /// Shows `image` in place of the current picture.
    fn apply(&self, image: &Image, resizable: &Resizable) {
        self.texture.set_image(image);
        self.depth.set(image.depth);
        self.update_extras(image.logical_width(), image.logical_height(), resizable);
    }

    /// Stretches the current picture by `ratio` until a sharp one arrives.
    fn stretch(&self, ratio: f64, resizable: &Resizable) {
        let (width, height) = self.texture.scale_size(ratio);
        self.depth.set(self.depth.get() * ratio as f32);
        self.update_extras(width, height, resizable);
    }

    /// Updates the baseline offset and the picture's natural size after the
    /// picture changed size.
    fn update_extras(&self, width: f32, height: f32, resizable: &Resizable) {
        if let Some(rise) = &self.rise {
            rise.set_rise(layout::math_rise(self.depth.get(), pango::SCALE));
        }
        if let Some(index) = self.picture {
            if let Some(entry) = resizable.pictures.borrow_mut().get_mut(index) {
                entry.1 = width;
                entry.2 = height;
            }
        }
    }
}

/// One rendered result from a worker: generation, graphic id and result.
type Delivery = (u64, usize, Rendered);

/// What the window shows for a search, to update the find bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SearchSummary {
    /// The number of matches found.
    total: usize,
    /// The 1-based number of the current match (0 when there is none).
    current: usize,
    /// True when the query could not be matched (an invalid regex).
    error: bool,
    /// True while content that could still add matches (diagram labels, or
    /// blocks not yet rendered) is still being drawn.
    pending: bool,
}

/// Where a match can be highlighted.
enum SearchTarget {
    /// A label (a table cell or a code card) whose substrings can be marked.
    /// `runs` are the base style runs of the label's text, used to rebuild
    /// the label's attribute list.
    Label {
        label: gtk4::Label,
        runs: Vec<StyledRun>,
    },
    /// A whole diagram card, marked by a CSS class.
    Diagram(gtk4::Box),
    /// A whole image (a standalone paragraph picture or a table-cell picture)
    /// in its box, marked by the same CSS class as a diagram.
    Image(gtk4::Box),
    /// Text with nothing on the page to highlight (an inline paragraph image,
    /// which is a paintable, not a widget): a match still counts and gets a
    /// scrollbar mark, but shows no highlight.
    Unhighlighted,
}

/// One searchable piece of text, in document order.
struct SearchEntry {
    /// The text searched.
    text: String,
    /// The buffer offset the piece is at (its anchor), for ordering and
    /// scrolling.
    offset: i32,
    /// The order within the same offset, so ties keep document order.
    order: usize,
    /// What to highlight.
    target: SearchTarget,
    /// True while the label carries search highlights, so they can be
    /// cleared back to the base styling when the query changes.
    highlighted: Cell<bool>,
}

/// A found match and where it is.
struct SearchMatch {
    /// The buffer offset, for ordering, scrolling and scrollbar marks.
    offset: i32,
    /// The order within the same offset.
    order: usize,
    /// The part of the document the match is in.
    target: MatchTarget,
}

/// The part of the document a match is in.
enum MatchTarget {
    /// A range of the text buffer, in character offsets.
    Buffer { chars: std::ops::Range<i32> },
    /// A byte range in entry `entry`'s text.
    Entry {
        entry: usize,
        range: std::ops::Range<usize>,
    },
    /// Text in a block not on the page yet (searched from the parsed
    /// document, so it counts before it is rendered).
    Block { block: usize },
}

/// The state of the find bar for one session.
#[derive(Default)]
struct Search {
    /// The query as typed.
    query: String,
    /// How the query is matched; kept when the query is cleared.
    mode: SearchMode,
    /// The compiled query, `None` when there is no query or it is invalid.
    matcher: Option<Matcher>,
    /// True when the query could not be matched (an invalid regex).
    error: bool,
    /// Every searchable widget on the page, in document order.
    entries: Vec<SearchEntry>,
    /// The render-independent text of the whole parsed document, in document
    /// order, so matches in blocks not yet rendered are found too.
    units: Vec<Unit>,
    /// Every match, sorted by document position.
    matches: Vec<SearchMatch>,
    /// The index in `matches` of the current match, if any.
    current: Option<usize>,
    /// The next `order` to hand out, for ordering within one offset.
    next_order: usize,
}

/// A document being shown in a window: its view, the blocks not on the page
/// yet, and the rendering of its graphics (see `md_viewer::progressive`).
struct Session {
    /// The document view.
    view: gtk4::TextView,
    /// The scroller around the view.
    scrolled: gtk4::ScrolledWindow,
    /// Hides the page behind a spinner until the first screen is full.
    cover: gtk4::Revealer,
    /// The spinner on the cover, shown after a short delay.
    cover_spinner: adw::Spinner,
    /// The window's header bar spinner, shown while more is loading.
    header_spinner: adw::Spinner,
    /// The widgets that follow the view's width.
    resizable: Rc<Resizable>,
    /// The document's blocks; the graphics of those not on the page yet
    /// are filled in as they arrive.
    blocks: RefCell<Vec<Block>>,
    /// Every graphic of the document, by id.
    jobs: Vec<Job>,
    /// Which graphics are rendered and which blocks are on the page.
    progress: RefCell<Progress>,
    /// Where each graphic on the page is shown, by id (`None` for graphics
    /// shown as their source, or not on the page yet).
    slots: RefCell<Vec<Option<Slot>>>,
    /// The id of the next graphic to be put on the page.
    next_id: Cell<usize>,
    /// What the window shows (cover, header spinner, nothing).
    phase: Cell<Phase>,
    /// The workers rendering graphics, if any are running.
    pool: RefCell<Option<Pool>>,
    /// Identifies the current rendering run; results of older runs (before
    /// a zoom) are dropped.
    generation: Cell<u64>,
    /// How many graphics of the current run have not arrived yet.
    outstanding: Cell<usize>,
    /// How many graphics (a prefix of [`Session::jobs`], in document order)
    /// have been submitted for the current run. Graphics beyond it are left
    /// unrendered until the user scrolls near them.
    frontier: Cell<usize>,
    /// How many worker threads the pool is started with (one per CPU, capped
    /// at the number of graphics); kept for re-creating the pool.
    threads: usize,
    /// The settings of the current run.
    settings: Cell<RasterSettings>,
    /// The zoom the pictures on the page are currently sized for.
    shown_zoom: Cell<f32>,
    /// A re-render waiting for zooming to settle, if any.
    rezoom: RefCell<Option<glib::SourceId>>,
    /// The spot kept at the top of the window while zooming: a mark at the
    /// start of its line, how far into the line it is, and until when.
    anchor: RefCell<Option<(gtk4::TextMark, f64, std::time::Instant)>>,
    /// Results from the workers.
    receiver: mpsc::Receiver<Delivery>,
    /// The sending end the workers get a copy of.
    sender: Mutex<mpsc::Sender<Delivery>>,
    /// True while results are being collected regularly.
    polling: Cell<bool>,
    /// The state of the find bar for this document.
    search: RefCell<Search>,
    /// The strip over the scrollbar that marks matches.
    marks: gtk4::DrawingArea,
    /// Reports the outcome of a search to the window.
    search_changed: Box<dyn Fn(SearchSummary)>,
    /// The path of the document, for resolving relative link destinations.
    document: PathBuf,
    /// The clickable ranges of the text buffer, in character offsets.
    links: RefCell<LinkRanges>,
    /// Each heading's anchor and the buffer offset of its first character.
    anchors: RefCell<Anchors>,
    /// An anchor requested before its heading was appended; scrolled to as
    /// soon as the heading appears.
    pending_anchor: RefCell<Option<String>>,
    /// When the search was last refreshed (see [`Session::request_refresh`]).
    last_refresh: Cell<Option<std::time::Instant>>,
    /// True while a delayed search refresh is waiting.
    refresh_waiting: Cell<bool>,
    /// True while the frame callback runs (see [`Session::wake_ticks`]).
    ticking: Cell<bool>,
    /// How many frames in a row the frame callback found nothing to do.
    idle_frames: Cell<u32>,
    /// Every heading of the document by anchor, with its block index (see
    /// `links::heading_blocks`), so a link can render up to a heading not
    /// on the page yet.
    heading_blocks: Anchors,
    /// The largest zoom every graphic shown so far can be drawn at (see
    /// `Image::max_zoom`); infinite until one is shown.
    zoom_limit: Cell<f64>,
    /// True when `zoom_limit` was lowered and the window has not been told.
    limit_dirty: Cell<bool>,
    /// True after the window moved to a monitor with another scale (see
    /// [`Session::rescale`]) until the user next changes the zoom: while
    /// set, a lower zoom limit stops zooming in further but never zooms
    /// the window out.
    keep_zoom: Cell<bool>,
    /// The bytes of pixels the graphics on the page hold (see
    /// [`Session::enforce_budget`]).
    held_bytes: Cell<usize>,
    /// The most bytes of pixels the page may hold: the memory budget of
    /// the settings (see [`Session::set_budget`]; tests set their own).
    budget: Cell<usize>,
    /// True while a [`Session::schedule_budget`] run is waiting.
    budget_pending: Cell<bool>,
    /// How many times a graphic was drawn, numbering them for the budget
    /// (newest first when limiting).
    arrivals: Cell<u64>,
    /// Tells the window the document's new zoom limit, and whether it must
    /// keep its zoom level even if that is above the limit (see
    /// `keep_zoom`).
    limit_changed: Box<dyn Fn(f64, bool)>,
    /// A block (searched before it was rendered) to scroll to once it is on
    /// the page.
    pending_scroll: RefCell<Option<usize>>,
    /// Opens a resolved link that is not a same-document anchor (the window
    /// launches external links and opens linked Markdown documents).
    open_link: Box<dyn Fn(LinkAction)>,
    /// A weak handle to this session, set once it is wrapped in `Rc`, so
    /// callbacks attached to child widgets (table-cell labels) can reach it.
    weak_self: RefCell<Option<Weak<Session>>>,
    /// The links of every widget that has some of its own (a table-cell
    /// label, a linked picture's card), for the right-click menu.
    widget_links: RefCell<Vec<WidgetLinks>>,
    /// The table cell marked as selected by the right-click menu's Select
    /// All, for a cell that is several widgets (`Session::select_cell`).
    selected_cell: RefCell<Option<glib::WeakRef<gtk4::Widget>>>,
    /// What link tooltips found out about local files, by path (see
    /// [`Session::link_tooltip`]).
    file_checks: RefCell<std::collections::HashMap<PathBuf, FileCheck>>,
    /// The next block, while it waits for graphics that have all been
    /// handed to the workers, and since when (see
    /// [`Session::force_stalled`]).
    stalled: Cell<Option<(usize, std::time::Instant)>>,
    /// The pixel bytes stored for each graphic whose block is not on the
    /// page yet (see `progressive::store_waiting`).
    waiting_bytes: RefCell<std::collections::HashMap<usize, usize>>,
}

impl Session {
    /// Starts showing `blocks` with graphics rendered with `settings`: the
    /// first batch of graphics is submitted, and blocks are appended as they
    /// complete (more graphics are submitted as the user scrolls near the
    /// end of what is rendered, see [`Session::advance_frontier`]).
    fn start(self: &Rc<Self>, settings: RasterSettings) {
        self.settings.set(settings);
        let text_limit = layout::text_zoom_limit(settings.font_px, settings.scale, settings.max_px);
        if text_limit < self.zoom_limit.get() {
            self.zoom_limit.set(text_limit);
        }
        self.limit_dirty.set(true);
        self.shown_zoom.set(settings.zoom);
        self.frontier.set(0);
        self.generation.set(self.generation.get() + 1);
        self.outstanding.set(0);
        self.pool.replace(None);
        self.append_ready();
        self.update_status();
        self.advance_frontier();
        self.report_limit();
    }

    /// Submits `jobs` to the worker pool (creating the pool if this run has
    /// none yet), counting them as outstanding and collecting their results.
    fn submit_batch(self: &Rc<Self>, jobs: Vec<Job>) {
        if jobs.is_empty() {
            return;
        }
        self.outstanding.set(self.outstanding.get() + jobs.len());
        if self.pool.borrow().is_none() {
            let generation = self.generation.get();
            let settings = self.settings.get();
            let threads = self.threads;
            let sender = Mutex::new(self.sender.lock().expect("sender").clone());
            let pool = Pool::start(jobs, settings, threads, move |id, rendered| {
                if let Ok(sender) = sender.lock() {
                    let _ = sender.send((generation, id, rendered));
                }
            });
            self.pool.replace(Some(pool));
        } else if let Some(pool) = self.pool.borrow().as_ref() {
            pool.submit(jobs);
        }
        self.poll_regularly();
    }

    /// Submits the next batch of graphics when the rendered content is too
    /// short for the view: either nothing has been submitted yet, or the
    /// bottom of the rendered content is closer than
    /// [`layout::FRONTIER_LOOKAHEAD`] window heights below the viewport.
    fn advance_frontier(self: &Rc<Self>) {
        if self.rezoom.borrow().is_some() || self.frontier.get() >= self.jobs.len() {
            return;
        }
        if !self.need_more() {
            return;
        }
        self.submit_next_batch();
    }

    /// Submits the next [`layout::FRONTIER_BATCH`] graphics, whatever the
    /// view, advancing the frontier.
    fn submit_next_batch(self: &Rc<Self>) {
        if self.frontier.get() >= self.jobs.len() {
            return;
        }
        let start = self.frontier.get();
        let end = (start + layout::FRONTIER_BATCH).min(self.jobs.len());
        let jobs = self.jobs[start..end].to_vec();
        self.frontier.set(end);
        self.submit_batch(jobs);
    }

    /// Renders up to and including `block`, so a search match there can be
    /// shown (see [`Session::scroll_current`]).
    fn render_to(self: &Rc<Self>, block: usize) {
        if self.rezoom.borrow().is_some() {
            return;
        }
        while self.frontier.get() < self.jobs.len() {
            if self.frontier.get() > 0 && self.jobs[self.frontier.get() - 1].block >= block {
                break;
            }
            self.submit_next_batch();
        }
    }

    /// True when more graphics should be rendered: the first batch has not
    /// been submitted yet, or the rendered content is not yet
    /// [`layout::FRONTIER_LOOKAHEAD`] window heights past the bottom of the
    /// viewport.
    fn need_more(&self) -> bool {
        if self.frontier.get() == 0 {
            return true;
        }
        let adjustment = self.scrolled.vadjustment();
        let page = adjustment.page_size();
        let viewport_bottom = adjustment.value() + page;
        let (top, height) = self.view.line_yrange(&self.view.buffer().end_iter());
        let content_bottom = f64::from(top + height);
        layout::needs_more(
            content_bottom,
            viewport_bottom,
            page,
            layout::FRONTIER_LOOKAHEAD,
        )
    }

    /// Collects results every [`POLL_MS`] until nothing is outstanding.
    fn poll_regularly(self: &Rc<Self>) {
        if self.polling.replace(true) {
            return;
        }
        let session = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(POLL_MS), move || {
            let Some(session) = session.upgrade() else {
                return glib::ControlFlow::Break;
            };
            session.poll();
            if session.busy() {
                glib::ControlFlow::Continue
            } else {
                session.polling.set(false);
                glib::ControlFlow::Break
            }
        });
    }

    /// True while graphics are being rendered or a re-render is waiting.
    fn busy(&self) -> bool {
        self.outstanding.get() > 0 || self.rezoom.borrow().is_some()
    }

    /// Takes every result that has arrived: graphics on the page get their
    /// new picture, the others are stored with their block; then appends
    /// the blocks that became complete and, if the page is still too short,
    /// submits more graphics.
    fn poll(self: &Rc<Self>) {
        while let Ok((generation, id, rendered)) = self.receiver.try_recv() {
            if generation != self.generation.get() {
                continue;
            }
            self.outstanding
                .set(self.outstanding.get().saturating_sub(1));
            if self.progress.borrow().is_shown(id) {
                if let Some(Some(slot)) = self.slots.borrow().get(id) {
                    match &rendered {
                        Ok(image) => {
                            self.redraw_slot(slot, image);
                            if self.anchor.borrow().is_some() {
                                self.hold_anchor();
                            }
                        }
                        Err(reason) if slot.held.get() == Held::Pending => {
                            self.fail_slot(slot, reason);
                        }
                        Err(_) => {}
                    }
                }
            } else {
                let job = &self.jobs[id];
                let waiting = {
                    let mut waiting = self.waiting_bytes.borrow_mut();
                    waiting.remove(&id);
                    waiting.values().sum()
                };
                let rendered = progressive::store_waiting(
                    rendered,
                    self.held_bytes.get(),
                    waiting,
                    self.budget.get(),
                );
                if let Ok(image) = &rendered {
                    self.waiting_bytes
                        .borrow_mut()
                        .insert(id, image.pixels.len());
                }
                progressive::place(
                    &mut self.blocks.borrow_mut(),
                    job.block,
                    job.location,
                    rendered,
                );
                self.progress.borrow_mut().complete(id);
            }
        }
        self.append_ready();
        self.force_stalled();
        if let Some(pool) = self.pool.borrow().as_ref() {
            pool.rescue();
        }
        // Once the new lines are laid out, so distances from the view are
        // real.
        self.schedule_budget();
        self.update_status();
        self.advance_frontier();
        self.report_limit();
    }

    /// Appends every block that is complete and follows the ones shown.
    fn append_ready(&self) {
        let ready = self.progress.borrow_mut().take_ready();
        self.append_blocks(ready);
    }

    /// Puts the next block on the page without waiting any longer for its
    /// graphics, once it has waited [`progressive::STALL_MS`] with all of
    /// them handed to the workers (a file on a stalled mount, a very slow
    /// diagram): its missing graphics show a spinner, filled in when they
    /// arrive, and the blocks after it follow as usual. Nothing is forced
    /// while a zoom is settling (that run's results were cancelled) or
    /// while the block's graphics are not all submitted yet (they are
    /// rendered lazily, not slowly).
    fn force_stalled(&self) {
        let next = {
            let progress = self.progress.borrow();
            (!progress.all_shown()).then(|| progress.shown())
        };
        let end = next.map(|next| self.jobs.partition_point(|job| job.block <= next));
        let waiting = match (next, end) {
            (Some(next), Some(end))
                if self.rezoom.borrow().is_none() && self.frontier.get() >= end =>
            {
                next
            }
            _ => {
                self.stalled.set(None);
                return;
            }
        };
        match self.stalled.get() {
            Some((block, since)) if block == waiting => {
                if since.elapsed() < Duration::from_millis(progressive::STALL_MS) {
                    return;
                }
            }
            _ => {
                self.stalled.set(Some((waiting, std::time::Instant::now())));
                return;
            }
        }
        self.stalled.set(None);
        let forced = self.progress.borrow_mut().force_next();
        if let Some(block) = forced {
            self.append_blocks(block..block + 1);
            self.append_ready();
        }
    }

    /// Shows in `slot`, a graphic that was still being rendered when its
    /// block went on the page, why it could not be rendered (`reason`),
    /// sized to the message.
    fn fail_slot(&self, slot: &Slot, reason: &str) {
        self.wake_ticks();
        let text = format!("⚠ could not be rendered: {reason}");
        let max_width = f64::from(self.view.width().max(1)) * 0.9;
        slot.texture
            .show_failure(self.view.upcast_ref(), &text, max_width);
        let (width, height) = slot.texture.logical_size();
        slot.depth.set(0.0);
        slot.update_extras(width, height, &self.resizable);
        slot.held.set(Held::Failed);
    }

    /// Appends the blocks `ready` (the next ones in order) to the page.
    fn append_blocks(&self, ready: std::ops::Range<usize>) {
        if ready.is_empty() {
            return;
        }
        self.wake_ticks();
        {
            // Their graphics now count as on the page.
            let first = self.jobs.partition_point(|job| job.block < ready.start);
            let end = self.jobs.partition_point(|job| job.block < ready.end);
            let mut waiting = self.waiting_bytes.borrow_mut();
            for id in first..end {
                waiting.remove(&id);
            }
        }
        for index in ready {
            let offset = self.view.buffer().end_iter().offset();
            self.insert_block(index);
            progressive::clear_graphics(&mut self.blocks.borrow_mut()[index]);
            if self.pending_scroll.borrow().as_ref() == Some(&index) {
                self.pending_scroll.replace(None);
                let mut iter = self.view.buffer().iter_at_offset(offset);
                self.view.scroll_to_iter(&mut iter, 0.15, true, 0.0, 0.3);
            }
        }
        self.resizable.update(self.scrolled.width());
        self.request_refresh();
    }

    /// Refreshes an active search after blocks were appended, at most once
    /// every [`layout::SEARCH_REFRESH_MS`] while the document loads (each
    /// refresh redoes the whole search) and at once when the last block is
    /// on the page; requests in between are merged into one later refresh.
    fn request_refresh(&self) {
        if self.search.borrow().query.is_empty() {
            return;
        }
        let done = self.progress.borrow().all_shown();
        let since = self.last_refresh.get().map(|at| at.elapsed());
        match layout::refresh_delay(since, done) {
            None => self.refresh_now(),
            Some(_) if self.refresh_waiting.get() => {}
            Some(delay) => {
                self.refresh_waiting.set(true);
                let weak = self.weak_self.borrow().clone();
                glib::timeout_add_local_once(delay, move || {
                    if let Some(session) = weak.as_ref().and_then(Weak::upgrade) {
                        session.refresh_waiting.set(false);
                        session.refresh_now();
                    }
                });
            }
        }
    }

    /// Refreshes the search now, noting when.
    fn refresh_now(&self) {
        self.last_refresh.set(Some(std::time::Instant::now()));
        self.refresh_search();
    }

    /// Moves to the next loading phase, revealing the page once the first
    /// screen is full, and shows the header spinner while more is coming.
    fn update_status(&self) {
        // The adjustment's upper bound is never below the window height, so
        // the page's real height is measured at the end of the buffer.
        let window_height = self.scrolled.vadjustment().page_size();
        let (end_top, end_height) = self.view.line_yrange(&self.view.buffer().end_iter());
        let page_height = f64::from(end_top + end_height);
        let all_shown = self.progress.borrow().all_shown();
        let phase = self.phase.get().next(all_shown, page_height, window_height);
        if phase != Phase::FirstScreen && self.cover.reveals_child() {
            self.cover.set_reveal_child(false);
            self.cover.set_can_target(false);
            self.cover_spinner.set_visible(false);
        }
        self.phase.set(phase);
        let loading = phase != Phase::FirstScreen
            && (self.outstanding.get() > 0 || self.rezoom.borrow().is_some());
        self.header_spinner.set_visible(loading);
    }

    /// Remembers the spot at the top of the window (the line there and how
    /// far into it), unless a spot is already being held, and keeps it in
    /// place for [`layout::ANCHOR_HOLD_MS`] from now (see `keep_anchor`).
    fn hold_anchor(&self) {
        self.wake_ticks();
        let until = std::time::Instant::now() + Duration::from_millis(layout::ANCHOR_HOLD_MS);
        if let Some(anchor) = self.anchor.borrow_mut().as_mut() {
            anchor.2 = until;
            return;
        }
        let top = self.scrolled.vadjustment().value();
        let (iter, _) = self.view.line_at_y(top as i32);
        let (line_top, line_height) = self.view.line_yrange(&iter);
        let fraction = layout::anchor_fraction(top, line_top.into(), line_height.into());
        let mark = self.view.buffer().create_mark(None, &iter, true);
        self.anchor.replace(Some((mark, fraction, until)));
    }

    /// Scrolls so the held spot (see `hold_anchor`) is at the top of the
    /// window again, as zooming and new pictures change the size of the
    /// lines above it; lets go of it once its time is up.
    fn keep_anchor(&self) {
        let mut anchor = self.anchor.borrow_mut();
        let Some((mark, fraction, until)) = anchor.as_ref() else {
            return;
        };
        let buffer = self.view.buffer();
        if std::time::Instant::now() > *until {
            buffer.delete_mark(mark);
            *anchor = None;
            return;
        }
        let iter = buffer.iter_at_mark(mark);
        let (line_top, line_height) = self.view.line_yrange(&iter);
        let target = layout::anchored_scroll(line_top.into(), line_height.into(), *fraction);
        let adjustment = self.scrolled.vadjustment();
        if (adjustment.value() - target).abs() > 0.5 {
            adjustment.set_value(target);
        }
    }

    /// Runs the per-frame work (sizing tables, pictures and code cards to
    /// the view, keeping the held spot in place) from the next frame on,
    /// until [`layout::IDLE_FRAMES`] frames in a row change nothing and no
    /// spot is held; then the frame callback stops, so an idle window costs
    /// nothing. Called whenever something it acts on may have changed: the
    /// view's size or content, a new or redrawn graphic, a zoom.
    fn wake_ticks(&self) {
        self.idle_frames.set(0);
        if self.ticking.replace(true) {
            return;
        }
        let weak = self.weak_self.borrow().clone();
        self.view.add_tick_callback(move |_, _| {
            let Some(session) = weak.as_ref().and_then(Weak::upgrade) else {
                return glib::ControlFlow::Break;
            };
            // The scroller's width, not the view's: the view cannot be
            // narrower than the widgets anchored in it, so it would never
            // show the window getting narrower.
            let resized = session.resizable.update(session.scrolled.width());
            session.keep_anchor();
            let busy = resized || session.anchor.borrow().is_some();
            let idle = if busy {
                0
            } else {
                session.idle_frames.get() + 1
            };
            session.idle_frames.set(idle);
            if idle >= layout::IDLE_FRAMES {
                session.ticking.set(false);
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    /// Lets go of the held spot as soon as the user scrolls by other means
    /// than the mouse wheel (which the window's zoom controller handles): a
    /// scrolling key, pressing on the scrollbar (dragging it, clicking its
    /// trough or arrows), or a touch drag on the page. Only input counts:
    /// GTK moving the scroll value itself (as a zoom changes the page
    /// height) must not let go.
    fn release_anchor_on_input(self: &Rc<Self>) {
        let keys = gtk4::EventControllerKey::new();
        keys.set_name(Some(RELEASE_CONTROLLER));
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let scrolls = key.name().is_some_and(|name| layout::is_scroll_key(&name));
            if let (true, Some(session)) = (scrolls, weak.upgrade()) {
                session.release_anchor();
            }
            glib::Propagation::Proceed
        });
        self.scrolled.add_controller(keys);

        let bar = gtk4::GestureClick::new();
        bar.set_name(Some(RELEASE_CONTROLLER));
        bar.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        bar.connect_pressed(move |_, _, _, _| {
            if let Some(session) = weak.upgrade() {
                session.release_anchor();
            }
        });
        self.scrolled.vscrollbar().add_controller(bar);

        let touch = gtk4::GestureDrag::new();
        touch.set_name(Some(RELEASE_CONTROLLER));
        touch.set_touch_only(true);
        touch.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        touch.connect_drag_begin(move |_, _, _| {
            if let Some(session) = weak.upgrade() {
                session.release_anchor();
            }
        });
        self.scrolled.add_controller(touch);
    }

    /// Lets go of the held spot at once (the user scrolled).
    fn release_anchor(&self) {
        if let Some((mark, _, _)) = self.anchor.take() {
            self.view.buffer().delete_mark(&mark);
        }
    }

    /// Records where the next graphic, rendered as `image`, is shown, and
    /// lowers the document's zoom limit to the image's.
    fn add_graphic(&self, image: &Image, slot: Slot) {
        self.note_limit(image);
        self.hold_pixels(&slot, image);
        self.add_slot(Some(slot));
    }

    /// Notes that `slot` now shows `image`'s pixels (see
    /// [`Session::enforce_budget`]).
    fn hold_pixels(&self, slot: &Slot, image: &Image) {
        slot.bytes.set(image.pixels.len());
        slot.size.set(image.pixels.len());
        slot.key.set(std::sync::Arc::as_ptr(&image.pixels) as usize);
        let arrived = self.arrivals.get() + 1;
        self.arrivals.set(arrived);
        slot.arrived.set(arrived);
        slot.held.set(Held::Drawn);
    }

    /// Shows `image` (a re-render) in `slot`.
    fn redraw_slot(&self, slot: &Slot, image: &Image) {
        self.wake_ticks();
        self.note_limit(image);
        slot.apply(image, &self.resizable);
        self.hold_pixels(slot, image);
    }

    /// The graphics on the page holding their pixels, as the budget sees
    /// them (`progressive::Held`).
    fn held_graphics(&self) -> Vec<progressive::Held> {
        self.slots
            .borrow()
            .iter()
            .enumerate()
            .filter_map(|(id, slot)| {
                let slot = slot.as_ref()?;
                (slot.held.get() == Held::Drawn).then(|| progressive::Held {
                    id,
                    key: slot.key.get(),
                    bytes: slot.bytes.get(),
                    distance: self.distance_from_view(slot.offset),
                    arrived: slot.arrived.get(),
                })
            })
            .collect()
    }

    /// Keeps the page's pixels within the document's budget
    /// ([`graphics::DOCUMENT_BUDGET`]), each shared buffer counted once
    /// (`progressive::plan_budget`): the graphics farthest from the view
    /// are dropped, keeping their size and showing a spinner until they are
    /// near the view again ([`Session::redraw_near`]); graphics on or
    /// within [`layout::KEEP_SCREENS`] screens of the view are never
    /// dropped. If those alone exceed the budget, the newest of them show
    /// "can't render: document memory limit reached" instead, and are tried
    /// again once there is room.
    fn enforce_budget(&self) {
        let held = self.held_graphics();
        self.held_bytes.set(progressive::held_bytes(&held));
        if self.held_bytes.get() <= self.budget.get() {
            return;
        }
        let (drops, limited) = progressive::plan_budget(&held, self.budget.get());
        {
            let slots = self.slots.borrow();
            let release = |id: usize, state: Held| {
                if let Some(Some(slot)) = slots.get(id) {
                    match state {
                        Held::Limited => slot
                            .texture
                            .show_message(self.view.upcast_ref(), DOCUMENT_LIMIT_MESSAGE),
                        _ => slot.texture.show_spinner(self.view.upcast_ref()),
                    }
                    slot.bytes.set(0);
                    slot.held.set(state);
                }
            };
            for id in drops {
                release(id, Held::Dropped);
            }
            for id in limited {
                release(id, Held::Limited);
            }
        }
        self.held_bytes
            .set(progressive::held_bytes(&self.held_graphics()));
    }

    /// Runs [`Session::enforce_budget`] and [`Session::redraw_near`] once
    /// the main loop is idle: the page's layout (and so where each graphic
    /// is) settles after scrolling and as lines are measured, and the
    /// adjustment signals that report it may come in the middle of a
    /// layout pass. Several requests before then run once.
    fn schedule_budget(self: &Rc<Self>) {
        if self.budget_pending.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(session) = weak.upgrade() {
                session.budget_pending.set(false);
                session.enforce_budget();
                session.redraw_near();
            }
        });
    }

    /// Asks again for the dropped graphics that are now on or near the
    /// view (within [`layout::KEEP_SCREENS`] screens), so they are drawn
    /// before they are seen, and for graphics over the document limit
    /// wherever they are, as soon as they fit in the room left once the
    /// near ones are counted (the nearest first). A request from an earlier
    /// run (since cancelled by a zoom) is made again.
    fn redraw_near(self: &Rc<Self>) {
        if self.rezoom.borrow().is_some() {
            return;
        }
        let generation = self.generation.get();
        let mut room = self.budget.get().saturating_sub(self.held_bytes.get());
        let mut ids = Vec::new();
        let mut limited = Vec::new();
        {
            let slots = self.slots.borrow();
            for (id, slot) in slots.iter().enumerate() {
                let Some(slot) = slot else {
                    continue;
                };
                let again = match slot.held.get() {
                    // A pending graphic is already on its way.
                    Held::Drawn | Held::Pending | Held::Failed => false,
                    Held::Dropped => true,
                    Held::Requested(asked) => asked != generation,
                    Held::Limited => {
                        limited.push((self.distance_from_view(slot.offset), id, slot.size.get()));
                        false
                    }
                };
                if again && self.distance_from_view(slot.offset) == 0.0 {
                    room = room.saturating_sub(slot.size.get());
                    ids.push(id);
                }
            }
            // Only once it fits, so it is not refused again.
            limited.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, id, size) in limited {
                if room >= size {
                    room -= size;
                    ids.push(id);
                }
            }
            for id in &ids {
                if let Some(Some(slot)) = slots.get(*id) {
                    slot.held.set(Held::Requested(generation));
                }
            }
        }
        let jobs = ids.into_iter().map(|id| self.jobs[id].clone()).collect();
        self.submit_batch(jobs);
    }

    /// How far (in pixels) the line at buffer `offset` is from the view
    /// widened by [`layout::KEEP_SCREENS`] window heights each way; 0 when
    /// it is within that.
    fn distance_from_view(&self, offset: i32) -> f64 {
        let adjustment = self.scrolled.vadjustment();
        let page = adjustment.page_size();
        let (top, height) = self
            .view
            .line_yrange(&self.view.buffer().iter_at_offset(offset));
        layout::distance_from_view(
            f64::from(top),
            f64::from(top + height),
            adjustment.value(),
            adjustment.value() + page,
            page * layout::KEEP_SCREENS,
        )
    }

    /// Lowers the document's zoom limit to `image`'s, if that is lower; the
    /// window hears of it from [`Session::report_limit`].
    fn note_limit(&self, image: &Image) {
        let limit = f64::from(image.max_zoom);
        if limit < self.zoom_limit.get() {
            self.zoom_limit.set(limit);
            self.limit_dirty.set(true);
        }
    }

    /// Tells the window the document's zoom limit if it changed since the
    /// last report. Called once nothing on the page is borrowed (the window
    /// may zoom out at once, which re-renders and restretches the graphics).
    fn report_limit(&self) {
        if self.limit_dirty.replace(false) {
            (self.limit_changed)(self.zoom_limit.get(), self.keep_zoom.get());
        }
    }

    /// Records where the next graphic is shown (`None` if it is shown as
    /// its source).
    fn add_slot(&self, slot: Option<Slot>) {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        if let Some(entry) = self.slots.borrow_mut().get_mut(id) {
            *entry = slot;
        }
    }

    /// The paintable for a graphic going on the page, and its image: the
    /// rendered `result`, or - for a graphic still being rendered, whose
    /// block went on the page without it (see [`Session::force_stalled`]) -
    /// a spinner `lines` text lines square, filled in when the graphic
    /// arrives. The reason for a graphic that failed (shown as its source or
    /// placeholder instead).
    fn graphic_texture<'a>(
        &self,
        result: &'a Option<Rendered>,
        lines: f64,
    ) -> Result<(ScaledTexture, Option<&'a Image>), &'a str> {
        match result {
            Some(Ok(image)) if !progressive::has_pixels(image) => {
                let texture = ScaledTexture::pending(
                    f64::from(image.logical_width()),
                    f64::from(image.logical_height()),
                    self.view.upcast_ref(),
                );
                Ok((texture, Some(image)))
            }
            Some(Ok(image)) => Ok((ScaledTexture::new(image), Some(image))),
            Some(Err(reason)) => Err(reason),
            None => {
                let size = layout::pending_size(self.base_px(), self.shown_zoom.get(), lines);
                let texture = ScaledTexture::pending(size, size, self.view.upcast_ref());
                Ok((texture, None))
            }
        }
    }

    /// The text size graphics are rendered for, in pixels at 100%.
    fn base_px(&self) -> f32 {
        self.settings.get().font_px
    }

    /// Records where the next graphic is shown: with its pixels if it is
    /// rendered (`image`, see [`Session::add_graphic`]), or as still being
    /// rendered, to be filled in when it arrives.
    fn place_graphic(&self, image: Option<&Image>, slot: Slot) {
        match image {
            // Stored without its pixels (no room in the budget while its
            // block waited): dropped, drawn when near the view.
            Some(image) if !progressive::has_pixels(image) => {
                self.note_limit(image);
                let (width, height) = (u64::from(image.width), u64::from(image.height));
                slot.size
                    .set(usize::try_from(width * height * 4).unwrap_or(usize::MAX));
                slot.held.set(Held::Dropped);
                self.add_slot(Some(slot));
            }
            Some(image) => self.add_graphic(image, slot),
            None => {
                slot.held.set(Held::Pending);
                self.add_slot(Some(slot));
            }
        }
    }

    /// Appends block `index` to the page.
    fn insert_block(&self, index: usize) {
        let blocks = self.blocks.borrow();
        let buffer = self.view.buffer();
        match &blocks[index] {
            Block::Text(inlines) => {
                self.insert_inlines(&buffer, inlines);
            }
            Block::Table(table) => {
                let offset = buffer.end_iter().offset();
                let widget = self.table_widget(table, offset);
                let anchor = buffer.create_child_anchor(&mut buffer.end_iter());
                self.view.add_child_at_anchor(&widget, &anchor);
                self.resizable
                    .tables
                    .borrow_mut()
                    .push((widget, Cell::new(None)));
            }
            Block::Mermaid(diagram) => self.insert_diagram(diagram),
            Block::Code(code) => self.insert_code(code),
        }
    }

    /// Inserts a Mermaid diagram at the end of the buffer: the picture on a
    /// white card, scaled down to fit the view (a spinner while it is still
    /// being rendered, see [`Session::graphic_texture`]). A diagram that
    /// could not be rendered is shown as its source in a code block, with
    /// the reason.
    fn insert_diagram(&self, diagram: &Diagram) {
        let buffer = self.view.buffer();
        let (texture, image) = match self.graphic_texture(&diagram.image, BLOCK_PENDING_LINES) {
            Ok(shown) => shown,
            Err(reason) => {
                self.add_slot(None);
                insert_styled(&buffer, &diagram.source, &[Style::CodeBlock]);
                insert_styled(
                    &buffer,
                    &format!("\n⚠ diagram could not be rendered: {reason}"),
                    &[Style::Image],
                );
                return;
            }
        };
        let picture = gtk4::Picture::for_paintable(&texture);
        picture.set_can_shrink(true);
        picture.set_content_fit(gtk4::ContentFit::Contain);
        let card = gtk4::Box::builder()
            .css_classes(["md-diagram"])
            .halign(gtk4::Align::Start)
            .build();
        card.append(&picture);
        let offset = buffer.end_iter().offset();
        let anchor = buffer.create_child_anchor(&mut buffer.end_iter());
        self.view.add_child_at_anchor(&card, &anchor);
        if let Some(image) = image {
            let labels = image
                .labels
                .iter()
                .filter(|label| !label.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            self.add_diagram_entry(&card, labels, offset);
        }
        let (width, height) = texture.logical_size();
        let mut pictures = self.resizable.pictures.borrow_mut();
        let slot = Slot::new(texture, None, Some(pictures.len()), offset, 0.0);
        self.place_graphic(image, slot);
        pictures.push((picture, width, height));
    }

    /// Inserts a code card at the end of the buffer: a header with the
    /// language and a copy button over the code, which scrolls sideways
    /// when its lines are longer than the card is wide.
    fn insert_code(&self, code: &CodeBlock) {
        let (card, text) = code_card(code);
        let buffer = self.view.buffer();
        let offset = buffer.end_iter().offset();
        let anchor = buffer.create_child_anchor(&mut buffer.end_iter());
        self.view.add_child_at_anchor(&card, &anchor);
        self.add_label_entry(
            &text,
            LabelText {
                text: text.text().to_string(),
                runs: Vec::new(),
                links: Vec::new(),
            },
            offset,
        );
        self.resizable.codes.borrow_mut().push((card, code.indent));
    }

    /// Inserts `inlines` at the end of `buffer`, tagging each with its styles.
    /// An image alone in the block is shown as a picture scaled to the view
    /// width; one among text is shown inline.
    fn insert_inlines(&self, buffer: &gtk4::TextBuffer, inlines: &[Inline]) {
        let standalone: Vec<bool> = (0..inlines.len())
            .map(|at| {
                matches!(inlines[at], Inline::Image(_))
                    && md_viewer::image_is_standalone(inlines, at)
            })
            .collect();
        let mut headings = links::heading_starts(inlines).into_iter().peekable();
        for (at, inline) in inlines.iter().enumerate() {
            if let Some((_, text)) = headings.next_if(|(start, _)| *start == at) {
                self.record_heading(&text, buffer.end_iter().offset());
            }
            match inline {
                Inline::Text(span) => {
                    let start = buffer.end_iter().offset();
                    insert_styled(buffer, &span.text, &span.styles);
                    if let Some(dest) = &span.link {
                        let end = buffer.end_iter().offset();
                        self.links
                            .borrow_mut()
                            .push(start as usize, end as usize, dest.clone());
                    }
                }
                Inline::Math(math) => self.insert_math(buffer, math),
                Inline::Image(image) => self.insert_image(buffer, image, standalone[at]),
            }
        }
    }

    /// Inserts a rendered formula at the end of `buffer`: inline math is
    /// lowered so its baseline lines up with the text, display math is
    /// centred (a spinner while it is still being rendered, see
    /// [`Session::graphic_texture`]). A formula that could not be rendered
    /// is shown as its source in code style, followed by a note saying why
    /// (`Math::failure_note`).
    fn insert_math(&self, buffer: &gtk4::TextBuffer, math: &Math) {
        let lines = if math.display {
            BLOCK_PENDING_LINES
        } else {
            1.0
        };
        let (texture, image) = match self.graphic_texture(&math.image, lines) {
            Ok(shown) => shown,
            Err(reason) => {
                self.add_slot(None);
                let style = if math.display {
                    Style::CodeBlock
                } else {
                    Style::Code
                };
                insert_styled(buffer, &math.source(), &[style]);
                insert_styled(buffer, &math.failure_note(reason), &[Style::Image]);
                return;
            }
        };
        let depth = image.map_or(0.0, |image| image.depth);
        let start = buffer.end_iter().offset();
        buffer.insert_paintable(&mut buffer.end_iter(), &texture);
        let range = (buffer.iter_at_offset(start), buffer.end_iter());
        let rise = gtk4::TextTag::builder()
            .rise(layout::math_rise(depth, pango::SCALE))
            .build();
        buffer.tag_table().add(&rise);
        buffer.apply_tag(&rise, &range.0, &range.1);
        if math.display {
            buffer.apply_tag_by_name(DISPLAY_MATH_TAG, &range.0, &range.1);
        }
        self.place_graphic(image, Slot::new(texture, Some(rise), None, start, depth));
    }

    /// Inserts an image at the end of `buffer`. A local image that loaded is
    /// shown as a picture (standalone, scaled to the view width, in a box so
    /// it can be highlighted) or as an inline paintable, with a spinner in
    /// its place while it is still being loaded (see
    /// [`Session::graphic_texture`]); anything else - a network destination,
    /// an unsupported scheme, a missing or broken file - is shown as a
    /// placeholder saying why. Images that are not local files are not
    /// rendered by the worker pool, so they add no slot. A picture whose
    /// image is part of a link is clickable, and every picture's alt text is
    /// searchable.
    fn insert_image(&self, buffer: &gtk4::TextBuffer, image: &ImageRef, standalone: bool) {
        if !matches!(image.state, ImageState::Local(_)) {
            self.insert_image_placeholder(buffer, image, image.failure_reason());
            return;
        }
        let lines = if standalone { BLOCK_PENDING_LINES } else { 1.0 };
        let Ok((texture, rendered)) = self.graphic_texture(&image.image, lines) else {
            self.add_slot(None);
            self.insert_image_placeholder(buffer, image, image.failure_reason());
            return;
        };
        if standalone {
            let picture = gtk4::Picture::for_paintable(&texture);
            picture.set_can_shrink(true);
            picture.set_content_fit(gtk4::ContentFit::Contain);
            let card = gtk4::Box::builder()
                .css_classes(["md-image"])
                .halign(gtk4::Align::Start)
                .build();
            card.append(&picture);
            let offset = buffer.end_iter().offset();
            let anchor = buffer.create_child_anchor(&mut buffer.end_iter());
            self.view.add_child_at_anchor(&card, &anchor);
            self.add_image_entry(&image.alt, offset, SearchTarget::Image(card.clone()));
            if let Some(dest) = &image.link {
                self.make_picture_clickable(&card, dest, &image.alt);
            }
            let (width, height) = texture.logical_size();
            let mut pictures = self.resizable.pictures.borrow_mut();
            let slot = Slot::new(texture, None, Some(pictures.len()), offset, 0.0);
            self.place_graphic(rendered, slot);
            pictures.push((picture, width, height));
        } else {
            let start = buffer.end_iter().offset();
            buffer.insert_paintable(&mut buffer.end_iter(), &texture);
            // The picture is a single U+FFFC character in the buffer; a link
            // over it makes the text view open it on click.
            if let Some(dest) = &image.link {
                self.links
                    .borrow_mut()
                    .push(start as usize, start as usize + 1, dest.clone());
            }
            self.add_image_entry(&image.alt, start, SearchTarget::Unhighlighted);
            self.place_graphic(rendered, Slot::new(texture, None, None, start, 0.0));
        }
    }

    /// Inserts the `[image: <alt> — <reason>]` placeholder for `image` at the
    /// end of `buffer`, clickable when the image is part of a link.
    fn insert_image_placeholder(
        &self,
        buffer: &gtk4::TextBuffer,
        image: &ImageRef,
        reason: Option<&str>,
    ) {
        let start = buffer.end_iter().offset();
        insert_styled(buffer, &image.placeholder(reason), &[Style::Image]);
        if let Some(dest) = &image.link {
            let end = buffer.end_iter().offset();
            self.links
                .borrow_mut()
                .push(start as usize, end as usize, dest.clone());
        }
    }

    /// Builds the widget for `table` (at buffer `offset`): a bordered grid
    /// of labels (one per cell, keeping the cells' inline styles), inside a
    /// horizontal scroller that only scrolls when the table is wider than
    /// the document.
    fn table_widget(&self, table: &Table, offset: i32) -> gtk4::ScrolledWindow {
        let grid = gtk4::Grid::builder()
            .css_classes(["md-table"])
            .overflow(gtk4::Overflow::Hidden)
            .build();
        let rows = std::iter::once(&table.header).chain(table.rows.iter());
        let row_count = table.rows.len() + 1;
        for (row_index, row) in rows.enumerate() {
            for (column, cell) in row.iter().enumerate() {
                let classes = layout::cell_classes(row_index, column, table.columns(), row_count);
                let alignment = table.alignments[column];
                let cell_widget = self.cell_widget(cell, alignment, &classes, offset);
                grid.attach(&cell_widget, column as i32, row_index as i32, 1, 1);
            }
        }
        let scroller = gtk4::ScrolledWindow::builder()
            .child(&grid)
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            // External: no vertical scrollbar, and the child's height
            // (measured without a width, so far too tall for wrapping cells)
            // is not forced on the scroller; `Resizable` sets the real height
            // instead.
            .vscrollbar_policy(gtk4::PolicyType::External)
            .build();
        pass_vertical_scrolls(&scroller, &self.scrolled);
        scroller
    }

    /// Builds one table cell. A cell with only text (or only a network or
    /// unsupported image) is a single wrapping label showing it as Pango
    /// markup, aligned according to the column. A cell with formulas or local
    /// images is a single non-wrapping row of labels and pictures (see
    /// [`rich_cell_widget`]).
    fn cell_widget(
        &self,
        cell: &[Inline],
        alignment: Align,
        classes: &[&str],
        offset: i32,
    ) -> gtk4::Widget {
        if cell.iter().any(|inline| match inline {
            Inline::Math(_) => true,
            // Only local images are graphics (they need slots for the worker
            // results); a network or unsupported image is plain placeholder
            // text and keeps the wrapping label path.
            Inline::Image(image) => matches!(image.state, ImageState::Local(_)),
            Inline::Text(_) => false,
        }) {
            return self.rich_cell_widget(cell, alignment, classes, offset);
        }
        let justify = match alignment {
            Align::None | Align::Left => gtk4::Justification::Left,
            Align::Center => gtk4::Justification::Center,
            Align::Right => gtk4::Justification::Right,
        };
        let content = label_text(cell);
        let label = gtk4::Label::builder()
            .label(&content.text)
            .wrap(true)
            // Word wrapping keeps a cell at least as wide as its longest
            // word, so short cells are never broken mid-word.
            .wrap_mode(pango::WrapMode::Word)
            .selectable(true)
            .xalign(layout::align_fraction(alignment))
            .justify(justify)
            .halign(gtk4::Align::Fill)
            .valign(gtk4::Align::Fill)
            .build();
        set_base_attributes(&label, &content.runs);
        self.make_label_clickable(&label, &content);
        self.add_label_entry(&label, content, offset);
        // The label fills the whole cell (the cell's padding is the
        // label's own, see `.md-cell-text`), so a drag that starts anywhere
        // in the cell selects its text: GTK starts a selection only on the
        // label itself.
        let mut classes = classes.to_vec();
        classes.push("md-cell-text");
        let frame = gtk4::Box::builder().css_classes(classes).build();
        label.set_hexpand(true);
        frame.append(&label);
        frame.upcast()
    }

    /// Builds a table cell that holds formulas or images: a single
    /// (non-wrapping) row of labels for the text and pictures for the
    /// formulas and images. Formulas and images that could not be rendered
    /// show their source or a placeholder instead.
    fn rich_cell_widget(
        &self,
        cell: &[Inline],
        alignment: Align,
        classes: &[&str],
        offset: i32,
    ) -> gtk4::Widget {
        let halign = match alignment {
            Align::None | Align::Left => gtk4::Align::Start,
            Align::Center => gtk4::Align::Center,
            Align::Right => gtk4::Align::End,
        };
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .halign(halign)
            .hexpand(true)
            .build();
        for inline in cell {
            match inline {
                // A formula is a graphic (it has a job), so it needs a slot
                // even when it shows its source.
                Inline::Math(math) => match self.graphic_texture(&math.image, 1.0) {
                    Ok((texture, image)) => {
                        let picture = gtk4::Picture::for_paintable(&texture);
                        picture.set_can_shrink(false);
                        picture.set_valign(gtk4::Align::Center);
                        row.append(&picture);
                        let depth = image.map_or(0.0, |image| image.depth);
                        self.place_graphic(image, Slot::new(texture, None, None, offset, depth));
                    }
                    Err(_) => {
                        self.add_slot(None);
                        row.append(&self.cell_label(inline, offset));
                    }
                },
                // A local image is a graphic: a picture if it loaded (or a
                // spinner while it loads), a placeholder (with a slot)
                // otherwise. A network or unsupported image is not rendered
                // by the workers, so it gets no slot.
                Inline::Image(image) if matches!(image.state, ImageState::Local(_)) => {
                    match self.graphic_texture(&image.image, 1.0) {
                        Ok((texture, rendered)) => {
                            let picture = gtk4::Picture::for_paintable(&texture);
                            picture.set_can_shrink(false);
                            picture.set_valign(gtk4::Align::Center);
                            let card = gtk4::Box::builder()
                                .css_classes(["md-image"])
                                .valign(gtk4::Align::Center)
                                .build();
                            card.append(&picture);
                            row.append(&card);
                            let target = SearchTarget::Image(card.clone());
                            self.add_image_entry(&image.alt, offset, target);
                            if let Some(dest) = &image.link {
                                self.make_picture_clickable(&card, dest, &image.alt);
                            }
                            let slot = Slot::new(texture, None, None, offset, 0.0);
                            self.place_graphic(rendered, slot);
                        }
                        Err(_) => {
                            self.add_slot(None);
                            row.append(&self.cell_label(inline, offset));
                        }
                    }
                }
                _ => {
                    row.append(&self.cell_label(inline, offset));
                }
            }
        }
        let mut classes = classes.to_vec();
        classes.push(RICH_CELL_CLASS);
        let frame = gtk4::Box::builder().css_classes(classes).build();
        frame.append(&row);
        frame.upcast()
    }

    /// Builds a non-wrapping table label for one inline element (text, or the
    /// source/placeholder of a formula or image), clickable and searchable
    /// like any cell text.
    fn cell_label(&self, inline: &Inline, offset: i32) -> gtk4::Label {
        let content = label_text(std::slice::from_ref(inline));
        let label = gtk4::Label::builder()
            .label(&content.text)
            .selectable(true)
            .valign(gtk4::Align::Center)
            .build();
        set_base_attributes(&label, &content.runs);
        self.make_label_clickable(&label, &content);
        self.add_label_entry(&label, content, offset);
        label
    }

    /// Shows the document at zoom `level`: pictures are stretched at once,
    /// the rendering run stops, and a new one starts once zooming has
    /// settled for [`REZOOM_DELAY_MS`].
    fn zoom_to(self: &Rc<Self>, level: f32) {
        // The user chose a zoom: lower limits may zoom out again.
        self.keep_zoom.set(false);
        let ratio = f64::from(level) / f64::from(self.shown_zoom.get());
        self.shown_zoom.set(level);
        for slot in self.slots.borrow().iter().flatten() {
            slot.stretch(ratio, &self.resizable);
        }
        // Stop the current run: its results are for the old zoom.
        self.generation.set(self.generation.get() + 1);
        self.pool.replace(None);
        self.outstanding.set(0);
        if let Some(pending) = self.rezoom.take() {
            pending.remove();
        }
        let session = Rc::downgrade(self);
        let pending = glib::timeout_add_local_once(Duration::from_millis(REZOOM_DELAY_MS), {
            move || {
                if let Some(session) = session.upgrade() {
                    session.rezoom.replace(None);
                    session.rerender();
                }
            }
        });
        self.rezoom.replace(Some(pending));
        self.update_status();
        self.poll_regularly();
    }

    /// Re-renders the graphics of the current run at the new zoom (with the
    /// size limit of the monitor the window is on now), see
    /// [`Session::restart_run`].
    fn rerender(self: &Rc<Self>) {
        let mut settings = self.settings.get();
        settings.zoom = self.shown_zoom.get();
        // The window may have moved to another monitor since.
        settings.max_px = screen_max_px(&self.view);
        self.settings.set(settings);
        self.restart_run();
    }

    /// Follows a move to a monitor with another device `scale` (fractional
    /// with fractional scaling) or size limit `max_px`; does nothing if
    /// neither changed. As GNOME does for every window, graphics keep their
    /// logical size: the ones drawn (and those not on the page yet) are
    /// rendered again with as many device pixels as the new scale needs.
    /// The zoom limit is worked out again from the text and the graphics
    /// as they are redrawn, and it can rise; while it is below the current
    /// zoom, the window is not zoomed out (see `keep_zoom`). Returns true if
    /// anything changed.
    ///
    /// `keep` is false when the window only now found its first monitor:
    /// the limit then applies as usual, zooming out if needed.
    fn rescale(self: &Rc<Self>, scale: f32, max_px: [u32; 2], keep: bool) -> bool {
        let mut settings = self.settings.get();
        if settings.scale == scale && settings.max_px == max_px {
            return false;
        }
        settings.scale = scale;
        settings.max_px = max_px;
        self.settings.set(settings);
        self.keep_zoom.set(keep);
        self.zoom_limit.set(layout::text_zoom_limit(
            settings.font_px,
            settings.scale,
            settings.max_px,
        ));
        self.limit_dirty.set(true);
        self.report_limit();
        // A zoom still settling re-renders with these settings shortly.
        if self.rezoom.borrow().is_none() {
            self.restart_run();
        }
        true
    }

    /// Follows a change of the theme's text colour to `color` (the desktop
    /// or the colour scheme setting switched between light and dark):
    /// formulas are drawn in it, so the graphics drawn (and those waiting
    /// below the page) are rendered again, and the "memory limit" messages
    /// are laid out again in the new colour. Does nothing if the colour is
    /// the one the graphics are drawn in; returns true if it changed.
    fn recolor(self: &Rc<Self>, color: [u8; 3]) -> bool {
        let mut settings = self.settings.get();
        if settings.color == color {
            return false;
        }
        settings.color = color;
        self.settings.set(settings);
        for slot in self.slots.borrow().iter().flatten() {
            if slot.held.get() == Held::Limited {
                slot.texture
                    .show_message(self.view.upcast_ref(), DOCUMENT_LIMIT_MESSAGE);
            }
        }
        // A zoom still settling re-renders with these settings shortly.
        if self.rezoom.borrow().is_none() {
            self.restart_run();
        }
        true
    }

    /// Sets the memory budget to `bytes` (changed in the settings): a lower
    /// one drops the graphics farthest from the view, a higher one draws
    /// again those dropped or held back near it, and graphics rendered from
    /// now on are refused only above it. Returns true if it changed.
    fn set_budget(self: &Rc<Self>, bytes: usize) -> bool {
        if self.budget.get() == bytes {
            return false;
        }
        self.budget.set(bytes);
        let mut settings = self.settings.get();
        settings.budget = bytes;
        self.settings.set(settings);
        self.schedule_budget();
        true
    }

    /// Starts a new rendering run with the current settings, cancelling the
    /// one in progress: the graphics already submitted (those on the page
    /// plus those waiting below it) are rendered again, in the order
    /// visible first, then below, then above the window. Graphics beyond
    /// the frontier are left for later, rendered lazily when scrolled near.
    fn restart_run(self: &Rc<Self>) {
        let frontier = self.frontier.get();
        let unshown = self.progress.borrow_mut().reset_unshown(frontier);
        let shown: Vec<(usize, i32)> = self
            .slots
            .borrow()
            .iter()
            .enumerate()
            .filter_map(|(id, slot)| {
                let slot = slot.as_ref()?;
                match slot.held.get() {
                    // A pending graphic's result from the cancelled run
                    // will never arrive, so it is rendered again too.
                    Held::Drawn | Held::Pending => {}
                    Held::Failed => return None,
                    // Asked for again when near the view (and, if limited,
                    // once there is room).
                    Held::Requested(_) => {
                        slot.held.set(Held::Dropped);
                        return None;
                    }
                    Held::Dropped | Held::Limited => return None,
                }
                Some((id, slot.offset))
            })
            .collect();
        let order = progressive::zoom_order(&shown, self.first_visible_offset(), &unshown);
        let jobs = order.into_iter().map(|id| self.jobs[id].clone()).collect();
        self.generation.set(self.generation.get() + 1);
        self.outstanding.set(0);
        self.pool.replace(None);
        self.submit_batch(jobs);
        self.redraw_near();
        self.update_status();
    }

    /// The buffer offset at the top of the visible part of the view.
    fn first_visible_offset(&self) -> i32 {
        let top = self.view.visible_rect().y();
        self.view.line_at_y(top).0.offset()
    }

    /// Registers `content`, shown in `label` at buffer `offset`, as searchable.
    fn add_label_entry(&self, label: &gtk4::Label, content: LabelText, offset: i32) {
        let mut search = self.search.borrow_mut();
        let order = search.next_order;
        search.next_order += 1;
        search.entries.push(SearchEntry {
            text: content.text,
            offset,
            order,
            target: SearchTarget::Label {
                label: label.clone(),
                runs: content.runs,
            },
            highlighted: Cell::new(false),
        });
    }

    /// Registers a whole diagram `card` as searchable for its label `text`.
    fn add_diagram_entry(&self, card: &gtk4::Box, text: String, offset: i32) {
        if text.is_empty() {
            return;
        }
        let mut search = self.search.borrow_mut();
        let order = search.next_order;
        search.next_order += 1;
        search.entries.push(SearchEntry {
            text,
            offset,
            order,
            target: SearchTarget::Diagram(card.clone()),
            highlighted: Cell::new(false),
        });
    }

    /// Registers an image's `alt` text as searchable at buffer `offset`, with
    /// `target` saying what to highlight (the picture's box, or nothing for an
    /// inline picture). Empty alt text adds nothing.
    fn add_image_entry(&self, alt: &str, offset: i32, target: SearchTarget) {
        if alt.is_empty() {
            return;
        }
        let mut search = self.search.borrow_mut();
        let order = search.next_order;
        search.next_order += 1;
        search.entries.push(SearchEntry {
            text: alt.to_string(),
            offset,
            order,
            target,
            highlighted: Cell::new(false),
        });
    }

    /// Registers a heading with `text`, starting at buffer `offset`, under
    /// its anchor; scrolls to it if a pending anchor names it.
    fn record_heading(&self, text: &str, offset: i32) {
        let Some(slug) = self.anchors.borrow_mut().register(text, offset) else {
            return;
        };
        if self.pending_anchor.borrow().as_deref() == Some(slug.as_str()) {
            self.pending_anchor.borrow_mut().take();
            let mut iter = self.view.buffer().iter_at_offset(offset);
            self.view.scroll_to_iter(&mut iter, 0.15, true, 0.0, 0.3);
        }
    }

    /// Opens the link under buffer position `x, y` (widget coordinates), if
    /// any, for a primary click with no selection.
    fn click_at(&self, x: f64, y: f64) {
        if self.view.buffer().has_selection() {
            return;
        }
        let Some((dest, shown)) = self.link_at(x, y) else {
            return;
        };
        self.click_link_shown(&dest, &shown);
    }

    /// Shows a pointer cursor over the link under `x, y`, if any.
    fn point_at(&self, x: f64, y: f64) {
        let over_link = self.link_at(x, y).is_some();
        self.view
            .set_cursor_from_name(if over_link { Some("pointer") } else { None });
    }

    /// The link at buffer position `x, y` (widget coordinates): its
    /// destination and the text it shows.
    fn link_at(&self, x: f64, y: f64) -> Option<(String, String)> {
        let (bx, by) = self.view.window_to_buffer_coords(
            gtk4::TextWindowType::Widget,
            x.round() as i32,
            y.round() as i32,
        );
        let iter = self.view.iter_at_location(bx, by)?;
        let offset = iter.offset() as usize;
        let links = self.links.borrow();
        let (range, dest) = links.range_at(offset)?;
        let buffer = self.view.buffer();
        let shown = buffer.text(
            &buffer.iter_at_offset(range.start as i32),
            &buffer.iter_at_offset(range.end as i32),
            false,
        );
        Some((dest.to_string(), shown.to_string()))
    }

    /// [`Session::click_link_shown`] for a link with no text of its own
    /// (the tests click destinations directly).
    #[cfg(test)]
    fn click_link(&self, dest: &str) {
        self.click_link_shown(dest, "");
    }

    /// Acts on a link `dest` whose text reads `shown`: a same-document
    /// anchor scrolls to its heading, everything else is handed to the
    /// window; a web link whose text names another site asks first
    /// (`links::link_action_shown`). A local file is looked at again first,
    /// in the background ([`file_facts_in_background`]), so the decision
    /// uses the file as it is now and a stalled disk never freezes the
    /// window; the link opens once that is done.
    fn click_link_shown(&self, dest: &str, shown: &str) {
        match links::resolve_link(&self.document, dest) {
            Resolved::Anchor(fragment) => {
                let this = self.weak_self.borrow().as_ref().and_then(Weak::upgrade);
                if let Some(this) = this {
                    this.scroll_to_anchor(&fragment);
                }
            }
            Resolved::File(path) => {
                let weak = self.weak_self.borrow().clone();
                file_facts_in_background(path.clone(), move |facts| {
                    let Some(session) = weak.as_ref().and_then(Weak::upgrade) else {
                        return;
                    };
                    session
                        .file_checks
                        .borrow_mut()
                        .insert(path.clone(), FileCheck::Done(facts.clone()));
                    let action = links::link_action(Resolved::File(path), |_| facts);
                    (session.open_link.as_ref())(action);
                });
            }
            other => (self.open_link.as_ref())(links::link_action_shown(other, shown, |_| None)),
        }
    }

    /// [`Session::link_tooltip_shown`] for a link with no text of its own.
    #[cfg(test)]
    fn link_tooltip(&self, dest: &str, widget: &gtk4::Widget) -> String {
        self.link_tooltip_shown(dest, "", widget)
    }

    /// The tooltip of the link `dest`, whose text reads `shown`, shown over
    /// `widget`: what a click does, including why a link is refused or asks
    /// first (see [`Session::click_link_shown`]). A local file is looked at
    /// in the background the first time (the tooltip says it is being
    /// checked meanwhile, and is shown again over `widget` once the result
    /// is in); the result is kept for later tooltips.
    fn link_tooltip_shown(&self, dest: &str, shown: &str, widget: &gtk4::Widget) -> String {
        let resolved = links::resolve_link(&self.document, dest);
        let Resolved::File(path) = &resolved else {
            let action = links::link_action_shown(resolved, shown, |_| None);
            return links::link_tooltip(dest, &action);
        };
        let state = self.file_checks.borrow().get(path).cloned();
        match state {
            Some(FileCheck::Done(facts)) => {
                links::link_tooltip(dest, &links::link_action(resolved, |_| facts))
            }
            Some(FileCheck::Checking) => links::checking_tooltip(path),
            None => {
                self.check_file(path.clone(), widget);
                links::checking_tooltip(path)
            }
        }
    }

    /// Looks at the local file `path` in the background for a link
    /// tooltip, then asks `widget` to show its tooltip again.
    fn check_file(&self, path: PathBuf, widget: &gtk4::Widget) {
        self.file_checks
            .borrow_mut()
            .insert(path.clone(), FileCheck::Checking);
        let weak = self.weak_self.borrow().clone();
        let widget = widget.downgrade();
        file_facts_in_background(path.clone(), move |facts| {
            if let Some(session) = weak.as_ref().and_then(Weak::upgrade) {
                session
                    .file_checks
                    .borrow_mut()
                    .insert(path, FileCheck::Done(facts));
            }
            if let Some(widget) = widget.upgrade() {
                widget.trigger_tooltip_query();
            }
        });
    }

    /// Scrolls to the heading named `fragment`; an empty fragment (`#`)
    /// scrolls to the top. A heading not on the page yet is rendered up to
    /// and scrolled to once appended; a fragment naming no heading at all
    /// does nothing (and leaves nothing pending).
    fn scroll_to_anchor(self: &Rc<Self>, fragment: &str) {
        self.pending_anchor.replace(None);
        if fragment.is_empty() {
            self.scrolled.vadjustment().set_value(0.0);
            return;
        }
        let offset = self.anchors.borrow().lookup(fragment);
        if let Some(offset) = offset {
            let mut iter = self.view.buffer().iter_at_offset(offset);
            self.view.scroll_to_iter(&mut iter, 0.15, true, 0.0, 0.3);
        } else if let Some(block) = self.heading_blocks.lookup(fragment) {
            *self.pending_anchor.borrow_mut() = Some(fragment.to_string());
            self.render_to(usize::try_from(block).unwrap_or(0));
        }
    }

    /// Makes the links inside a label's `content` clickable: a click is
    /// mapped to a byte offset with the label's layout and resolved against
    /// the document; a pointer cursor and a tooltip with the raw destination
    /// show while over a link.
    fn make_label_clickable(&self, label: &gtk4::Label, content: &LabelText) {
        if content.links.is_empty() {
            return;
        }
        let weak = self
            .weak_self
            .borrow()
            .clone()
            .expect("session weak handle set after construction");
        // The handlers get the label from their controller: holding it in
        // the closures would make label -> controller -> closure -> label a
        // cycle that keeps every clickable label alive after its window.
        let links = content.links.clone();
        self.register_links(label.upcast_ref(), links.clone(), None);
        // A selectable label claims every press for its own selection
        // gesture, which cancels a gesture of ours on it. So the click is
        // watched with a capture-phase legacy controller instead, which sees
        // the raw button events without claiming them: selecting, dragging
        // and focus work as GTK does them, and the link opens on release if
        // the click selected nothing (see `label_click_target`).
        let click = gtk4::EventControllerLegacy::new();
        click.set_propagation_phase(gtk4::PropagationPhase::Capture);
        {
            let weak = weak.clone();
            let links = links.clone();
            let pressed: RefCell<Option<(String, String)>> = RefCell::new(None);
            click.connect_event(move |controller, event| {
                let kind = event.event_type();
                if !matches!(
                    kind,
                    gdk::EventType::ButtonPress | gdk::EventType::ButtonRelease
                ) {
                    return glib::Propagation::Proceed;
                }
                let primary = event
                    .downcast_ref::<gdk::ButtonEvent>()
                    .is_some_and(|button| button.button() == gdk::BUTTON_PRIMARY);
                let Some(label) = controller.widget().and_downcast::<gtk4::Label>() else {
                    return glib::Propagation::Proceed;
                };
                let Some((x, y)) = event_label_point(&label, event) else {
                    return glib::Propagation::Proceed;
                };
                if !primary {
                    return glib::Propagation::Proceed;
                }
                if kind == gdk::EventType::ButtonPress {
                    *pressed.borrow_mut() = label_link_at(&label, &links, x, y);
                }
                let start = if kind == gdk::EventType::ButtonRelease {
                    pressed.borrow_mut().take()
                } else {
                    None
                };
                let release = kind == gdk::EventType::ButtonRelease;
                let (weak, links) = (weak.clone(), links.clone());
                // After the label's own handlers have run: they set the
                // text cursor and finish (or clear) the selection.
                glib::idle_add_local_once(move || {
                    if release {
                        let target = label_click_target(&label, &links, start, x, y);
                        if let (Some((dest, shown)), Some(session)) = (target, weak.upgrade()) {
                            session.click_link_shown(&dest, &shown);
                        }
                    }
                    let over_link = label_link_at(&label, &links, x, y).is_some();
                    label.set_cursor_from_name(if over_link { Some("pointer") } else { None });
                });
                glib::Propagation::Proceed
            });
        }
        label.add_controller(click);
        let motion = gtk4::EventControllerMotion::new();
        {
            let links = links.clone();
            motion.connect_motion(move |controller, x, y| {
                let Some(label) = controller.widget().and_downcast::<gtk4::Label>() else {
                    return;
                };
                let over_link = label_link_at(&label, &links, x, y).is_some();
                label.set_cursor_from_name(if over_link { Some("pointer") } else { None });
            });
        }
        label.add_controller(motion);
        label.set_has_tooltip(true);
        label.connect_query_tooltip(move |label, x, y, _, tooltip| {
            let Some(session) = weak.upgrade() else {
                return false;
            };
            match label_link_at(label, &links, f64::from(x), f64::from(y)) {
                Some((dest, shown)) if !dest.is_empty() => {
                    let widget = label.upcast_ref();
                    tooltip.set_text(Some(&session.link_tooltip_shown(&dest, &shown, widget)));
                    true
                }
                _ => false,
            }
        });
    }

    /// Makes a whole image `card` open `dest` when clicked, with a pointer
    /// cursor and a tooltip saying what a click does (worked out when
    /// hovered, so it is current), like a link in text. The image is the
    /// link's content, so the whole picture is the target.
    fn make_picture_clickable(&self, card: &gtk4::Box, dest: &str, alt: &str) {
        let weak = self
            .weak_self
            .borrow()
            .clone()
            .expect("session weak handle set after construction");
        let dest = dest.to_string();
        let alt = alt.to_string();
        let link = LabelLink {
            range: 0..0,
            dest: dest.clone(),
        };
        self.register_links(card.upcast_ref(), vec![link], Some(alt.clone()));
        let click = gtk4::GestureClick::new();
        {
            let weak = weak.clone();
            let (dest, alt) = (dest.clone(), alt.clone());
            click.connect_released(move |gesture, presses, _, _| {
                if gesture.current_button() != gdk::BUTTON_PRIMARY || !layout::opens_link(presses) {
                    return;
                }
                if let Some(session) = weak.upgrade() {
                    session.click_link_shown(&dest, &alt);
                }
            });
        }
        card.add_controller(click);
        card.set_cursor_from_name(Some("pointer"));
        card.set_has_tooltip(true);
        card.connect_query_tooltip(move |card, _, _, _, tooltip| {
            let Some(session) = weak.upgrade() else {
                return false;
            };
            let tooltip_text = session.link_tooltip_shown(&dest, &alt, card.upcast_ref());
            tooltip.set_text(Some(&tooltip_text));
            true
        });
    }

    /// Remembers `links` (and, for a picture's card, its `alt` text) as the
    /// links of `widget`, for [`Session::menu_target`].
    fn register_links(&self, widget: &gtk4::Widget, links: Vec<LabelLink>, alt: Option<String>) {
        let mut registry = self.widget_links.borrow_mut();
        registry.retain(|entry| entry.widget.upgrade().is_some());
        registry.push(WidgetLinks {
            widget: widget.downgrade(),
            links,
            alt,
        });
    }

    /// The links registered for `widget` and its alt text, if any.
    fn links_of(&self, widget: &gtk4::Widget) -> Option<(Vec<LabelLink>, Option<String>)> {
        self.widget_links
            .borrow()
            .iter()
            .find(|entry| entry.widget.upgrade().as_ref() == Some(widget))
            .map(|entry| (entry.links.clone(), entry.alt.clone()))
    }

    /// Takes over the right mouse button in the document: a capture-phase
    /// controller on the scroller sees the press and release before any
    /// widget below and, when the pointer is over something with a menu
    /// ([`Session::show_context_menu`]), stops both, so GTK's own popups on
    /// the text view and on selectable labels never open. A gesture on those
    /// widgets could not do this: they claim the press themselves.
    fn install_context_menu(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let swallow = Cell::new(false);
        let controller = gtk4::EventControllerLegacy::new();
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        controller.connect_event(move |_, event| {
            let kind = event.event_type();
            if !matches!(
                kind,
                gdk::EventType::ButtonPress | gdk::EventType::ButtonRelease
            ) {
                return glib::Propagation::Proceed;
            }
            let secondary = event
                .downcast_ref::<gdk::ButtonEvent>()
                .is_some_and(|button| button.button() == gdk::BUTTON_SECONDARY);
            if !secondary {
                return glib::Propagation::Proceed;
            }
            if kind == gdk::EventType::ButtonRelease {
                return if swallow.replace(false) {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                };
            }
            let Some(session) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let Some((x, y)) = event_widget_point(session.scrolled.upcast_ref(), event) else {
                return glib::Propagation::Proceed;
            };
            swallow.set(session.show_context_menu(x, y));
            if swallow.get() {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.scrolled.add_controller(controller);
        // Any new press in the document starts a new selection of its own,
        // which ends a cell the menu's Select All has marked.
        let weak = Rc::downgrade(self);
        let press = gtk4::GestureClick::new();
        press.set_button(gdk::BUTTON_PRIMARY);
        press.set_propagation_phase(gtk4::PropagationPhase::Capture);
        press.connect_pressed(move |_, _, _, _| {
            if let Some(session) = weak.upgrade() {
                session.mark_cell(None);
            }
        });
        self.scrolled.add_controller(press);
    }

    /// Shows the right-click menu for what is at `x, y` (the scroller's
    /// coordinates); false, and nothing shown, over a scrollbar or anything
    /// else with no menu.
    fn show_context_menu(self: &Rc<Self>, x: f64, y: f64) -> bool {
        let Some(picked) = self.scrolled.pick(x, y, gtk4::PickFlags::DEFAULT) else {
            return false;
        };
        let Some(target) = self.menu_target(&picked, x, y) else {
            return false;
        };
        self.popup_menu(target, x, y);
        true
    }

    /// Works out what a right click at `x, y` (the scroller's coordinates)
    /// is on, given the `picked` widget under the pointer: walking up from
    /// it, the first picture or diagram card, code card or table cell wins,
    /// and reaching the text view means the document's text. `None` over a
    /// scrollbar or outside the view.
    fn menu_target(&self, picked: &gtk4::Widget, x: f64, y: f64) -> Option<MenuTarget> {
        let view: &gtk4::Widget = self.view.upcast_ref();
        let mut label: Option<gtk4::Label> = None;
        let mut current = Some(picked.clone());
        while let Some(widget) = current {
            if widget.is::<gtk4::Scrollbar>() {
                return None;
            }
            if widget.has_css_class("md-image") || widget.has_css_class("md-diagram") {
                return Some(self.picture_target(&widget));
            }
            if widget.has_css_class("md-code") {
                return code_target(&widget);
            }
            if widget.has_css_class("md-cell") {
                return Some(self.cell_target(&widget, label.as_ref(), x, y));
            }
            if label.is_none() {
                label = widget.downcast_ref::<gtk4::Label>().cloned();
            }
            if &widget == view {
                return Some(self.text_target(x, y));
            }
            if &widget == self.scrolled.upcast_ref::<gtk4::Widget>() {
                return None;
            }
            current = widget.parent();
        }
        None
    }

    /// The target for a standalone picture or diagram `card`.
    fn picture_target(&self, card: &gtk4::Widget) -> MenuTarget {
        let texture = card
            .first_child()
            .and_downcast::<gtk4::Picture>()
            .and_then(|picture| picture.paintable())
            .and_downcast::<ScaledTexture>()
            .and_then(|paintable| paintable.pixels());
        let link = self.links_of(card).and_then(|(links, alt)| {
            let link = links.first()?;
            Some((link.dest.clone(), alt.unwrap_or_default()))
        });
        MenuTarget {
            context: menu::Context {
                surface: menu::Surface::Picture,
                link: link.is_some(),
                image: Some(texture.is_some()),
                selection: false,
            },
            kind: MenuKind::Picture { texture },
            link,
        }
    }

    /// The target for a table `cell` (its frame): every label in it, and the
    /// link under the pointer when it is over the `label` that has links.
    fn cell_target(
        &self,
        cell: &gtk4::Widget,
        label: Option<&gtk4::Label>,
        x: f64,
        y: f64,
    ) -> MenuTarget {
        let labels = labels_below(cell);
        let link = label.and_then(|label| {
            let (links, _) = self.links_of(label.upcast_ref())?;
            let point = self
                .scrolled
                .compute_point(label, &gtk4::graphene::Point::new(x as f32, y as f32))?;
            label_link_at(label, &links, f64::from(point.x()), f64::from(point.y()))
        });
        MenuTarget {
            context: menu::Context {
                surface: menu::Surface::Cell,
                link: link.is_some(),
                image: None,
                selection: self.cell_marked(cell)
                    || labels
                        .iter()
                        .any(|label| label.selection_bounds().is_some()),
            },
            kind: MenuKind::Cell {
                cell: cell.clone(),
                labels,
            },
            link,
        }
    }

    /// The target for the document's text at `x, y` (the scroller's
    /// coordinates): a link under the pointer, or an inline picture.
    fn text_target(&self, x: f64, y: f64) -> MenuTarget {
        let point = self
            .scrolled
            .compute_point(&self.view, &gtk4::graphene::Point::new(x as f32, y as f32))
            .map_or((x, y), |point| (f64::from(point.x()), f64::from(point.y())));
        let link = self.link_at(point.0, point.1);
        let texture = self.inline_picture_at(point.0, point.1);
        MenuTarget {
            context: menu::Context {
                surface: menu::Surface::Text,
                link: link.is_some(),
                image: texture.as_ref().map(|texture| texture.is_some()),
                selection: self.view.buffer().has_selection(),
            },
            kind: MenuKind::Text {
                texture: texture.flatten(),
            },
            link,
        }
    }

    /// The inline picture under the view position `x, y`: `Some(texture)`
    /// (`None` inside while it shows a spinner or message) when the pointer
    /// is over one, `None` when it is not.
    fn inline_picture_at(&self, x: f64, y: f64) -> Option<Option<gdk::Texture>> {
        let (bx, by) = self.view.window_to_buffer_coords(
            gtk4::TextWindowType::Widget,
            x.round() as i32,
            y.round() as i32,
        );
        let iter = self.view.iter_at_location(bx, by)?;
        // GTK rounds to the nearest character boundary, so the picture
        // under the pointer may be the character before the iterator.
        let mut before = iter.clone();
        before.backward_char();
        [before, iter].into_iter().find_map(|iter| {
            let paintable = iter.paintable()?.downcast::<ScaledTexture>().ok()?;
            let area = self.view.iter_location(&iter);
            let inside = bx >= area.x()
                && bx < area.x() + area.width()
                && by >= area.y()
                && by < area.y() + area.height();
            inside.then(|| paintable.pixels())
        })
    }

    /// Opens the menu for `target` pointing at `x, y` (the scroller's
    /// coordinates) and returns it. Its popover is parented to the scroller
    /// and removed again once it closes.
    fn popup_menu(self: &Rc<Self>, target: MenuTarget, x: f64, y: f64) -> gtk4::PopoverMenu {
        let (model, actions) = self.context_menu(&Rc::new(target));
        let popover = gtk4::PopoverMenu::from_model(Some(&model));
        popover.insert_action_group(MENU_ACTIONS, Some(&actions));
        popover.set_has_arrow(false);
        popover.set_halign(gtk4::Align::Start);
        popover.set_parent(&self.scrolled);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|popover| {
            let popover = popover.clone();
            glib::idle_add_local_once(move || popover.unparent());
        });
        popover.popup();
        popover
    }

    /// The menu model for `target` and the actions behind it, in the group
    /// [`MENU_ACTIONS`]: one action per item, enabled as
    /// [`menu::enabled`] says. The items are one flat list: GTK 4.18 cut
    /// the last item of a popover menu that had sections and separators.
    fn context_menu(
        self: &Rc<Self>,
        target: &Rc<MenuTarget>,
    ) -> (gio::Menu, gio::SimpleActionGroup) {
        let model = gio::Menu::new();
        let actions = gio::SimpleActionGroup::new();
        for item in menu::items(&target.context) {
            model.append(
                Some(item.label()),
                Some(&format!("{MENU_ACTIONS}.{}", item.action())),
            );
            let action = gio::SimpleAction::new(item.action(), None);
            action.set_enabled(menu::enabled(item, &target.context));
            let weak = Rc::downgrade(self);
            let target = target.clone();
            action.connect_activate(move |_, _| {
                if let Some(session) = weak.upgrade() {
                    session.run_menu_item(item, &target);
                }
            });
            actions.add_action(&action);
        }
        (model, actions)
    }

    /// Does what the menu item `item` says for `target`.
    fn run_menu_item(&self, item: Item, target: &MenuTarget) {
        let clipboard = self.view.clipboard();
        match item {
            Item::Copy => match &target.kind {
                MenuKind::Text { .. } => self.view.emit_copy_clipboard(),
                MenuKind::Cell { cell, labels } => {
                    let text: String = if self.cell_marked(cell) {
                        labels
                            .iter()
                            .map(|label| label.text().to_string())
                            .collect()
                    } else {
                        labels.iter().filter_map(selected_text).collect()
                    };
                    if !text.is_empty() {
                        clipboard.set_text(&text);
                    }
                }
                MenuKind::Code { label, .. } => {
                    if let Some(text) = selected_text(label) {
                        clipboard.set_text(&text);
                    }
                }
                MenuKind::Picture { .. } => {}
            },
            Item::SelectAll => match &target.kind {
                MenuKind::Text { .. } => {
                    self.mark_cell(None);
                    self.view.emit_select_all(true);
                }
                MenuKind::Cell { cell, labels } => match labels.as_slice() {
                    [label] if !cell.has_css_class(RICH_CELL_CLASS) => self.select_label(label),
                    _ => self.select_cell(cell),
                },
                MenuKind::Code { label, .. } => self.select_label(label),
                MenuKind::Picture { .. } => {}
            },
            Item::CopyCode => {
                if let MenuKind::Code { card, .. } = &target.kind {
                    if let Some(button) = widgets_below(card)
                        .into_iter()
                        .find_map(|widget| widget.downcast::<gtk4::Button>().ok())
                    {
                        button.emit_clicked();
                    }
                }
            }
            Item::CopyImage => match &target.kind {
                MenuKind::Text { texture } | MenuKind::Picture { texture } => {
                    if let Some(texture) = texture {
                        clipboard.set_texture(texture);
                    }
                }
                MenuKind::Cell { .. } | MenuKind::Code { .. } => {}
            },
            Item::OpenLink => {
                if let Some((dest, shown)) = &target.link {
                    self.click_link_shown(dest, shown);
                }
            }
            Item::CopyLink => {
                if let Some((dest, _)) = &target.link {
                    clipboard.set_text(dest);
                }
            }
        }
    }

    /// Selects all of one code block's text, or of a plain table cell's: its
    /// single label. GTK keeps one selection per display (a selected label
    /// owns the primary selection, and taking it deselects the previous
    /// owner), so selecting this label is also what deselects every other
    /// label; the text view's selection is dropped too, and a cell mark.
    fn select_label(&self, label: &gtk4::Label) {
        self.mark_cell(None);
        label.select_region(0, -1);
        self.collapse_text_selection();
    }

    /// Drops the text view's selection, if any. After a label has been
    /// selected, not before: releasing the primary selection and taking it
    /// again at once races with the X server, which then tells GTK the
    /// label has lost it and deselects it.
    fn collapse_text_selection(&self) {
        let buffer = self.view.buffer();
        if buffer.has_selection() {
            buffer.place_cursor(&buffer.iter_at_mark(&buffer.get_insert()));
        }
    }

    /// Selects all of a table `cell` that is a row of several labels and
    /// pictures. GTK cannot select several labels at once (see
    /// [`Session::select_label`]), so the cell is marked instead: it is
    /// drawn selected (`md-cell-selected`) until the next press in the
    /// document or another Select All, and Copy takes all its text.
    fn select_cell(&self, cell: &gtk4::Widget) {
        self.collapse_text_selection();
        for label in labels_below(self.view.upcast_ref()) {
            if label.selection_bounds().is_some() {
                label.select_region(0, 0);
            }
        }
        self.mark_cell(Some(cell));
    }

    /// Marks `cell` as selected (see [`Session::select_cell`]) and unmarks
    /// the cell marked before; `None` just unmarks.
    fn mark_cell(&self, cell: Option<&gtk4::Widget>) {
        let old = self
            .selected_cell
            .replace(cell.map(|cell| cell.downgrade()));
        if let Some(old) = old.and_then(|old| old.upgrade()) {
            old.remove_css_class(CELL_SELECTED_CLASS);
        }
        if let Some(cell) = cell {
            cell.add_css_class(CELL_SELECTED_CLASS);
        }
    }

    /// Whether `cell` is the cell marked selected.
    fn cell_marked(&self, cell: &gtk4::Widget) -> bool {
        self.selected_cell
            .borrow()
            .as_ref()
            .and_then(|marked| marked.upgrade())
            .as_ref()
            == Some(cell)
    }

    /// Runs a search for `query` in `mode`, replacing the current one, and
    /// reports the outcome to the window.
    fn search(self: &Rc<Self>, query: &str, mode: SearchMode) -> SearchSummary {
        {
            let mut search = self.search.borrow_mut();
            search.query = query.to_string();
            search.mode = mode;
            search.error = false;
            search.matcher = None;
            search.matches.clear();
            search.current = None;
        }
        if !query.is_empty() {
            match Matcher::new(query, mode) {
                Ok(matcher) => {
                    self.search.borrow_mut().matcher = Some(matcher);
                    self.collect_matches();
                }
                Err(_) => {
                    self.search.borrow_mut().error = true;
                }
            }
        }
        self.choose_current_near_view();
        self.apply_highlights();
        self.scroll_current();
        self.marks.queue_draw();
        let summary = self.summary();
        (self.search_changed)(summary);
        summary
    }

    /// Steps the current match forward or backward, wrapping around.
    fn navigate(self: &Rc<Self>, forward: bool) -> SearchSummary {
        // Step through up-to-date matches, not ones from before blocks
        // that were appended since.
        if self.refresh_waiting.get() {
            self.refresh_now();
        }
        {
            let mut search = self.search.borrow_mut();
            search.current = search::next_index(search.current, search.matches.len(), forward);
        }
        self.apply_highlights();
        self.scroll_current();
        self.marks.queue_draw();
        let summary = self.summary();
        (self.search_changed)(summary);
        summary
    }

    /// Clears the query and its highlights, keeping the mode.
    fn clear_search(&self) {
        {
            let mut search = self.search.borrow_mut();
            search.query.clear();
            search.matcher = None;
            search.error = false;
            search.matches.clear();
            search.current = None;
        }
        self.apply_highlights();
        self.marks.queue_draw();
        let summary = self.summary();
        (self.search_changed)(summary);
    }

    /// Re-runs the search after more blocks were appended, keeping the
    /// current match where it still exists.
    fn refresh_search(&self) {
        if self.search.borrow().query.is_empty() || self.search.borrow().error {
            return;
        }
        let previous = {
            let search = self.search.borrow();
            search
                .current
                .and_then(|index| search.matches.get(index).map(|m| (m.offset, m.order)))
        };
        self.collect_matches();
        {
            let search = self.search.borrow();
            let new_current = previous.and_then(|(offset, order)| {
                search
                    .matches
                    .iter()
                    .position(|m| m.offset == offset && m.order == order)
            });
            drop(search);
            self.search.borrow_mut().current = new_current;
        }
        self.apply_highlights();
        self.marks.queue_draw();
        let summary = self.summary();
        (self.search_changed)(summary);
    }

    /// Fills `search.matches` from the whole text buffer, every indexed
    /// entry, and the parsed text of blocks not on the page yet (so a search
    /// covers the whole document while it is still being rendered).
    fn collect_matches(&self) {
        let buffer = self.view.buffer();
        let text = searchable_text(&buffer);
        let matcher = self.search.borrow().matcher.clone();
        let Some(matcher) = matcher else {
            return;
        };
        let mut search = self.search.borrow_mut();
        search.matches.clear();
        search.current = None;
        let byte_ranges = matcher.find(&text);
        for chars in search::char_ranges(&text, &byte_ranges) {
            search.matches.push(SearchMatch {
                offset: chars.start as i32,
                order: 0,
                target: MatchTarget::Buffer {
                    chars: chars.start as i32..chars.end as i32,
                },
            });
        }
        let mut entry_matches = Vec::new();
        for (index, entry) in search.entries.iter().enumerate() {
            for range in matcher.find(&entry.text) {
                entry_matches.push(SearchMatch {
                    offset: entry.offset,
                    order: entry.order,
                    target: MatchTarget::Entry {
                        entry: index,
                        range,
                    },
                });
            }
        }
        search.matches.extend(entry_matches);
        // The blocks not on the page yet: their text is searched from the
        // parsed document, and every such match sorts after the rendered
        // ones (a sentinel offset), ordered by block.
        let shown = self.progress.borrow().shown();
        let mut block_matches = Vec::new();
        for unit in search.units.iter().filter(|unit| unit.block >= shown) {
            for _ in matcher.find(&unit.text) {
                block_matches.push(SearchMatch {
                    offset: i32::MAX,
                    order: unit.block,
                    target: MatchTarget::Block { block: unit.block },
                });
            }
        }
        search.matches.extend(block_matches);
        search.matches.sort_by_key(|m| (m.offset, m.order));
    }

    /// Picks the current match: the first at or after the top of the
    /// window, or the first match overall.
    fn choose_current_near_view(&self) {
        let mut search = self.search.borrow_mut();
        if search.matches.is_empty() {
            search.current = None;
            return;
        }
        let positions: Vec<i32> = search.matches.iter().map(|m| m.offset).collect();
        let start = self.first_visible_offset();
        search.current = Some(search::first_at_or_after(&positions, start).unwrap_or(0));
    }

    /// Applies (or clears) the match and current-match highlighting.
    fn apply_highlights(&self) {
        let buffer = self.view.buffer();
        let start = buffer.start_iter();
        let end = buffer.end_iter();
        buffer.remove_tag_by_name(SEARCH_MATCH_TAG, &start, &end);
        buffer.remove_tag_by_name(SEARCH_CURRENT_TAG, &start, &end);
        let search = self.search.borrow();
        let current = search.current;
        let mut grouped: Vec<Vec<(std::ops::Range<usize>, bool)>> =
            vec![Vec::new(); search.entries.len()];
        for (index, m) in search.matches.iter().enumerate() {
            match &m.target {
                MatchTarget::Buffer { chars } => {
                    let tag = if Some(index) == current {
                        SEARCH_CURRENT_TAG
                    } else {
                        SEARCH_MATCH_TAG
                    };
                    let start = buffer.iter_at_offset(chars.start);
                    let end = buffer.iter_at_offset(chars.end);
                    buffer.apply_tag_by_name(tag, &start, &end);
                }
                MatchTarget::Entry { entry, range } => {
                    grouped[*entry].push((range.clone(), Some(index) == current));
                }
                // A match in a block not on the page yet has nothing to
                // highlight until the block is rendered.
                MatchTarget::Block { .. } => {}
            }
        }
        for (entry, ranges) in search.entries.iter().zip(grouped) {
            match &entry.target {
                SearchTarget::Label { label, runs } => {
                    if ranges.is_empty() {
                        if entry.highlighted.get() {
                            set_base_attributes(label, runs);
                            entry.highlighted.set(false);
                        }
                    } else {
                        set_label_attributes(label, runs, &ranges);
                        entry.highlighted.set(true);
                    }
                }
                SearchTarget::Diagram(card) | SearchTarget::Image(card) => {
                    card.remove_css_class("md-search-hit");
                    card.remove_css_class("md-search-current");
                    if !ranges.is_empty() {
                        let current = ranges.iter().any(|(_, is_current)| *is_current);
                        card.add_css_class(if current {
                            "md-search-current"
                        } else {
                            "md-search-hit"
                        });
                    }
                }
                SearchTarget::Unhighlighted => {}
            }
        }
    }

    /// Scrolls the current match into view, a little below the top. A match
    /// in a block not on the page yet first renders up to that block and is
    /// scrolled to once it is appended.
    fn scroll_current(self: &Rc<Self>) {
        let search = self.search.borrow();
        let Some(current) = search.current else {
            return;
        };
        let Some(m) = search.matches.get(current) else {
            return;
        };
        if let MatchTarget::Block { block } = &m.target {
            let block = *block;
            drop(search);
            self.render_to(block);
            *self.pending_scroll.borrow_mut() = Some(block);
            return;
        }
        let offset = m.offset;
        drop(search);
        let mut iter = self.view.buffer().iter_at_offset(offset);
        self.view.scroll_to_iter(&mut iter, 0.15, true, 0.0, 0.3);
    }

    /// The current outcome of the search.
    fn summary(&self) -> SearchSummary {
        let search = self.search.borrow();
        SearchSummary {
            total: search.matches.len(),
            current: search.current.map_or(0, |current| current + 1),
            error: search.error,
            pending: !self.progress.borrow().all_shown(),
        }
    }

    /// Draws the scrollbar marks for the matches.
    fn draw_marks(&self, cr: &gtk4::cairo::Context, width: f64, height: f64) {
        let search = self.search.borrow();
        if search.matches.is_empty() {
            return;
        }
        let buffer = self.view.buffer();
        let (end_top, end_height) = self.view.line_yrange(&buffer.end_iter());
        let total = f64::from(end_top + end_height);
        if total <= 0.0 || height <= 0.0 {
            return;
        }
        let current = search.current;
        let mark_height = layout::SEARCH_MARK_HEIGHT;
        for (index, m) in search.matches.iter().enumerate() {
            // A match in a block not rendered yet has no position on the
            // page, so it gets no mark (the "…" in the find bar says more
            // results are still coming).
            if matches!(m.target, MatchTarget::Block { .. }) {
                continue;
            }
            let iter = buffer.iter_at_offset(m.offset);
            let (top, line_height) = self.view.line_yrange(&iter);
            let centre = f64::from(top) + f64::from(line_height) / 2.0;
            let fraction = (centre / total).clamp(0.0, 1.0);
            let y = layout::search_mark_y(fraction, height, mark_height);
            if Some(index) == current {
                cr.set_source_rgba(1.0, 0.57, 0.0, 0.9);
                cr.rectangle(0.0, y, width, mark_height);
            } else {
                cr.set_source_rgba(0.95, 0.78, 0.1, 0.65);
                cr.rectangle(width / 2.0 - 1.5, y, 3.0, mark_height);
            }
            let _ = cr.fill();
        }
    }
}

/// Makes mostly vertical scrolling over `inner` (a table's scroller, which
/// would otherwise take it: an External scrollbar policy still counts as
/// scrollable) scroll the document in `outer` instead. Horizontal
/// scrolling still scrolls the table.
fn pass_vertical_scrolls(inner: &gtk4::ScrolledWindow, outer: &gtk4::ScrolledWindow) {
    let controller = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
    controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let outer = outer.downgrade();
    controller.connect_scroll(move |controller, dx, dy| {
        let Some(outer) = outer.upgrade().filter(|_| dy.abs() > dx.abs()) else {
            return glib::Propagation::Proceed;
        };
        let adjustment = outer.vadjustment();
        let pixels = controller.unit() == gdk::ScrollUnit::Surface;
        let delta = layout::scroll_pixels(dy, pixels, adjustment.page_size());
        adjustment.set_value(adjustment.value() + delta);
        glib::Propagation::Stop
    });
    inner.add_controller(controller);
}

/// Builds a code card: a header row with the language (if any) and a copy
/// button, over the code in a horizontal scroller. Returns the card and its
/// code label (which the find bar searches).
fn code_card(code: &CodeBlock) -> (gtk4::Box, gtk4::Label) {
    let header = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .css_classes(["md-code-header"])
        .build();
    let language = gtk4::Label::builder()
        .label(code.language.as_deref().unwrap_or(""))
        .css_classes(["dim-label", "caption", "monospace"])
        .halign(gtk4::Align::Start)
        .hexpand(true)
        .build();
    header.append(&language);
    let hidden = md_viewer::hidden::hidden_in_code(&code.text);
    if !hidden.is_empty() {
        header.append(&hidden_badge(&hidden));
    }
    header.append(&copy_button(code.clipboard_text()));

    // Shown with its hidden characters written out; the copy button copies
    // the code as written.
    let text = gtk4::Label::builder()
        .label(md_viewer::hidden::code_display(&code.text))
        .css_classes(["monospace", CODE_TEXT_CLASS])
        .selectable(true)
        .xalign(0.0)
        .halign(gtk4::Align::Start)
        .build();
    let scroller = gtk4::ScrolledWindow::builder()
        .child(&text)
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        // Never: the scroller is exactly as tall as the code, and vertical
        // scrolling passes through to the document.
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .build();
    let card = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .css_classes(["md-code"])
        .halign(gtk4::Align::Start)
        .margin_start(layout::CODE_INDENT * code.indent.min(md_viewer::MAX_LIST_INDENT) as i32)
        .overflow(gtk4::Overflow::Hidden)
        .build();
    card.append(&header);
    card.append(&scroller);
    (card, text)
}

/// The warning shown in a code card's header when its code contains
/// invisible or reordering characters (`hidden`, see
/// `md_viewer::hidden::hidden_in_code`): a label whose tooltip lists them.
/// The copy button still copies the code exactly.
fn hidden_badge(hidden: &[char]) -> gtk4::Label {
    gtk4::Label::builder()
        .label("⚠ hidden characters")
        .css_classes(["caption", "warning", HIDDEN_BADGE_CLASS])
        .tooltip_text(md_viewer::hidden::hidden_warning(hidden))
        .margin_end(6)
        .valign(gtk4::Align::Center)
        .build()
}

/// The CSS class of a code card's hidden-characters warning.
const HIDDEN_BADGE_CLASS: &str = "md-hidden-badge";

/// A flat button that copies `text` to the clipboard, briefly showing a
/// check mark afterwards.
fn copy_button(text: &str) -> gtk4::Button {
    let button = gtk4::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text("Copy")
        .css_classes(["flat"])
        .valign(gtk4::Align::Center)
        .build();
    let text = text.to_string();
    button.connect_clicked(move |button| {
        button.clipboard().set_text(&text);
        button.set_icon_name("object-select-symbolic");
        let button = button.downgrade();
        glib::timeout_add_local_once(Duration::from_millis(layout::COPY_FEEDBACK_MS), move || {
            if let Some(button) = button.upgrade() {
                button.set_icon_name("edit-copy-symbolic");
            }
        });
    });
    button
}

/// Numbers windows, for each window's zoom CSS class.
static WINDOW_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One viewer window: a header bar with an "Open" button over either the
/// empty start page or a document.
struct DocWindow {
    /// The application this window belongs to, for opening new windows.
    app: adw::Application,
    /// The top-level window.
    window: adw::ApplicationWindow,
    /// Holds the header bar; its content is the start page or the document.
    toolbar: adw::ToolbarView,
    /// The header bar spinner, shown while a document is still loading.
    spinner: adw::Spinner,
    /// The header bar's zoom percentage (hidden at the default zoom);
    /// clicking it resets the zoom.
    zoom_indicator: gtk4::Button,
    /// The document shown, or `None` while the window shows the start page.
    document: RefCell<Option<PathBuf>>,
    /// The document being shown, if any.
    session: RefCell<Option<Rc<Session>>>,
    /// The window's zoom; it carries over to the next document opened in
    /// the window. Its home level is the settings' default zoom.
    zoom: Cell<Zoom>,
    /// The "physical size" factor the page is scaled by on top of the zoom
    /// (see [`DocWindow::effective_zoom`]): 1.0 unless the setting is on.
    physical: Cell<f64>,
    /// The zoom level at the start of a pinch gesture.
    pinch_start: Cell<f64>,
    /// The CSS class that applies this window's zoom to its document view.
    zoom_class: String,
    /// Holds the CSS for `zoom_class`.
    zoom_css: gtk4::CssProvider,
    /// The text size at 100% zoom, in pixels.
    base_px: f32,
    /// The find bar and its widgets.
    search_bar: gtk4::SearchBar,
    search_entry: gtk4::SearchEntry,
    search_status: gtk4::Label,
    search_prev: gtk4::Button,
    search_next: gtk4::Button,
    search_mode_button: gtk4::MenuButton,
    /// The find bar's matching mode, kept for the window (and its future
    /// documents); a new window starts with smart case.
    mode: Cell<SearchMode>,
    /// Whether the window re-renders its document for a new monitor (see
    /// [`DocWindow::follow_monitor`]); off in the unit tests.
    follows_monitor: Cell<bool>,
    /// Whether the window was on a known monitor when last checked.
    on_monitor: Cell<bool>,
}

impl DocWindow {
    /// Builds and shows a window with the empty start page, and installs
    /// its actions: `win.open` (the header bar button, the start page button
    /// and Ctrl+O), `win.preferences` (the main menu and Ctrl+,) and the
    /// zoom actions, plus Ctrl+scroll and pinch zooming. The window opens at
    /// the zoom the settings say (the default zoom, or the last one used)
    /// and follows changed settings.
    fn new(app: &adw::Application) -> Rc<Self> {
        let open_button = gtk4::Button::builder()
            .icon_name("document-open-symbolic")
            .tooltip_text("Open a Document (Ctrl+O)")
            .action_name("win.open")
            .build();
        let spinner = adw::Spinner::builder()
            .tooltip_text("Loading…")
            .visible(false)
            .width_request(16)
            .height_request(16)
            .build();
        let zoom_indicator = gtk4::Button::builder()
            .tooltip_text("Reset Zoom (Ctrl+0)")
            .action_name("win.zoom-reset")
            .css_classes(["flat"])
            .visible(false)
            .build();
        let menu = gio::Menu::new();
        menu.append(Some("_Preferences"), Some("win.preferences"));
        let menu_button = gtk4::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .tooltip_text("Main Menu")
            .menu_model(&menu)
            .primary(true)
            .build();
        let header = adw::HeaderBar::new();
        header.pack_start(&open_button);
        header.pack_end(&menu_button);
        header.pack_end(&spinner);
        header.pack_end(&zoom_indicator);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&start_page()));

        let search_entry = gtk4::SearchEntry::builder()
            .placeholder_text("Search document")
            .width_chars(24)
            .hexpand(true)
            .build();
        let search_status = gtk4::Label::builder().css_classes(["dim-label"]).build();
        let search_prev = gtk4::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text("Previous match")
            .css_classes(["flat"])
            .sensitive(false)
            .build();
        let search_next = gtk4::Button::builder()
            .icon_name("go-down-symbolic")
            .tooltip_text("Next match (Enter)")
            .css_classes(["flat"])
            .sensitive(false)
            .build();
        let search_mode_button = gtk4::MenuButton::builder()
            .label(SearchMode::SmartCase.short())
            .tooltip_text("Search mode")
            .css_classes(["flat"])
            .build();
        let search_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .margin_start(12)
            .margin_end(12)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        search_box.append(&search_entry);
        search_box.append(&search_status);
        search_box.append(&search_prev);
        search_box.append(&search_next);
        search_box.append(&search_mode_button);
        let search_bar = gtk4::SearchBar::builder()
            .child(&search_box)
            .show_close_button(true)
            .build();
        search_bar.connect_entry(&search_entry);

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(md_viewer::APP_NAME)
            .default_width(800)
            .default_height(900)
            .content(&toolbar)
            .build();
        let base_px = window
            .pango_context()
            .font_description()
            .and_then(|font| {
                layout::font_size_px(font.size(), font.is_size_absolute(), pango::SCALE)
            })
            .unwrap_or(layout::DEFAULT_FONT_PX);
        let number = WINDOW_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let current = prefs().get();
        let mut zoom = Zoom::with_home(current.default_zoom);
        zoom.set(current.initial_zoom());
        let this = Rc::new(DocWindow {
            app: app.clone(),
            window,
            toolbar,
            spinner,
            zoom_indicator,
            document: RefCell::new(None),
            session: RefCell::new(None),
            zoom: Cell::new(zoom),
            physical: Cell::new(1.0),
            pinch_start: Cell::new(1.0),
            zoom_class: format!("md-zoom-{number}"),
            zoom_css: gtk4::CssProvider::new(),
            base_px,
            search_bar,
            search_entry,
            search_status,
            search_prev,
            search_next,
            search_mode_button,
            mode: Cell::new(SearchMode::SmartCase),
            // The unit tests render with fixed settings and call
            // `Session::rescale` themselves.
            follows_monitor: Cell::new(!cfg!(test)),
            on_monitor: Cell::new(false),
        });
        add_css(
            &this.zoom_css,
            &zoom::css(&this.zoom_class, base_px, this.effective_zoom()),
        );
        this.update_zoom_indicator();

        // The open action holds the only strong reference to the window
        // state, so the state lives exactly as long as the window: removing
        // the action when the window closes breaks the window -> action ->
        // state cycle. Everything else holds weak references.
        let open = gio::SimpleAction::new("open", None);
        let state = this.clone();
        open.connect_activate(move |_, _| choose_file(&state));
        this.window.add_action(&open);
        let preferences = gio::SimpleAction::new("preferences", None);
        let state = Rc::downgrade(&this);
        preferences.connect_activate(move |_, _| {
            if let Some(state) = state.upgrade() {
                preferences_dialog().dialog.present(Some(&state.window));
            }
        });
        this.window.add_action(&preferences);
        prefs().register(&this);
        prefs().watch_theme();
        this.install_zoom();
        this.install_search();
        this.follow_monitors();
        let zoom_css = this.zoom_css.clone();
        this.window.connect_close_request(move |window| {
            window.remove_action("open");
            remove_css(&zoom_css);
            glib::Propagation::Proceed
        });
        this.window.present();
        this
    }

    /// Follows the window's monitor: once the window has a surface, a change
    /// of its scale (moving to a monitor with another scale) or entering
    /// another monitor re-renders the document's graphics for it (see
    /// [`DocWindow::follow_monitor`]).
    fn follow_monitors(self: &Rc<Self>) {
        let state = Rc::downgrade(self);
        self.window.connect_realize(move |window| {
            let Some(surface) = window.surface() else {
                return;
            };
            let weak = state.clone();
            surface.connect_scale_notify(move |_| {
                if let Some(state) = weak.upgrade() {
                    state.follow_monitor();
                }
            });
            let weak = state.clone();
            surface.connect_enter_monitor(move |_, _| {
                if let Some(state) = weak.upgrade() {
                    state.follow_monitor();
                }
            });
            if let Some(state) = state.upgrade() {
                state.follow_monitor();
            }
        });
    }

    /// Installs the find action (Ctrl+F), the mode popover and the key
    /// bindings for `/`, `n`, `N` and Escape, and the find bar's signals.
    fn install_search(self: &Rc<Self>) {
        let find = gio::SimpleAction::new("find", None);
        let state = Rc::downgrade(self);
        find.connect_activate(move |_, _| {
            if let Some(state) = state.upgrade() {
                state.open_search();
            }
        });
        self.window.add_action(&find);

        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let state = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, keyval, _, modifiers| {
            let Some(state) = state.upgrade() else {
                return glib::Propagation::Proceed;
            };
            state.handle_key(keyval, modifiers)
        });
        self.window.add_controller(keys);

        let weak = Rc::downgrade(self);
        self.search_entry.connect_search_changed(move |entry| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            let query = entry.text().to_string();
            let mode = state.mode.get();
            let session = state.session.borrow().clone();
            if let Some(session) = session {
                session.search(&query, mode);
            }
        });

        let weak = Rc::downgrade(self);
        self.search_entry.connect_activate(move |_| {
            if let Some(state) = weak.upgrade() {
                state.navigate_from_key(true);
            }
        });
        let weak = Rc::downgrade(self);
        self.search_entry.connect_next_match(move |_| {
            if let Some(state) = weak.upgrade() {
                state.navigate_from_key(true);
            }
        });
        let weak = Rc::downgrade(self);
        self.search_entry.connect_previous_match(move |_| {
            if let Some(state) = weak.upgrade() {
                state.navigate_from_key(false);
            }
        });
        let weak = Rc::downgrade(self);
        self.search_entry.connect_stop_search(move |_| {
            if let Some(state) = weak.upgrade() {
                state.search_bar.set_search_mode(false);
            }
        });

        let weak = Rc::downgrade(self);
        self.search_prev.connect_clicked(move |_| {
            if let Some(state) = weak.upgrade() {
                state.navigate_from_key(false);
            }
        });
        let weak = Rc::downgrade(self);
        self.search_next.connect_clicked(move |_| {
            if let Some(state) = weak.upgrade() {
                state.navigate_from_key(true);
            }
        });

        let weak = Rc::downgrade(self);
        self.search_bar
            .connect_search_mode_enabled_notify(move |bar| {
                if !bar.is_search_mode() {
                    if let Some(state) = weak.upgrade() {
                        state.focus_view();
                    }
                }
            });

        let popover = gtk4::Popover::new();
        let choices = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .build();
        let mut group: Option<gtk4::CheckButton> = None;
        for (index, mode) in SearchMode::ALL.iter().enumerate() {
            let button = gtk4::CheckButton::with_label(mode.label());
            if index == 0 {
                button.set_active(true);
            } else {
                button.set_group(group.as_ref());
            }
            if group.is_none() {
                group = Some(button.clone());
            }
            let weak = Rc::downgrade(self);
            let mode = *mode;
            button.connect_toggled(move |button| {
                if button.is_active() {
                    if let Some(state) = weak.upgrade() {
                        state.set_search_mode(mode);
                    }
                }
            });
            choices.append(&button);
        }
        popover.set_child(Some(&choices));
        self.search_mode_button.set_popover(Some(&popover));
    }

    /// Installs the zoom actions, Ctrl+scroll and the pinch gesture.
    fn install_zoom(self: &Rc<Self>) {
        type Change = fn(&mut Zoom) -> bool;
        let actions: [(&str, Change); 3] = [
            ("zoom-in", Zoom::zoom_in),
            ("zoom-out", Zoom::zoom_out),
            ("zoom-reset", Zoom::reset),
        ];
        for (name, change) in actions {
            let action = gio::SimpleAction::new(name, None);
            let state = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(state) = state.upgrade() {
                    state.change_zoom(change);
                }
            });
            self.window.add_action(&action);
        }

        let scroll = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::VERTICAL);
        scroll.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let state = Rc::downgrade(self);
        scroll.connect_scroll(move |controller, _, dy| {
            let control = controller
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            let Some(state) = state.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !control {
                if let Some(session) = state.session.borrow().as_ref() {
                    session.release_anchor();
                }
                return glib::Propagation::Proceed;
            }
            let pixels = controller.unit() == gdk::ScrollUnit::Surface;
            let clicks = zoom::wheel_clicks(dy, pixels);
            state.change_zoom(|zoom| zoom.scroll(clicks));
            glib::Propagation::Stop
        });
        self.toolbar.add_controller(scroll);

        let pinch = gtk4::GestureZoom::new();
        let state = Rc::downgrade(self);
        pinch.connect_begin(move |_, _| {
            if let Some(state) = state.upgrade() {
                state.pinch_start.set(state.zoom.get().level());
            }
        });
        let state = Rc::downgrade(self);
        pinch.connect_scale_changed(move |_, scale| {
            if let Some(state) = state.upgrade() {
                let level = state.pinch_start.get() * scale;
                state.change_zoom(|zoom| zoom.set(level));
            }
        });
        self.toolbar.add_controller(pinch);
    }

    /// Applies the user's `change` to the zoom (see [`DocWindow::apply_zoom`]),
    /// remembering the new level as the zoom last used.
    fn change_zoom(&self, change: impl FnOnce(&mut Zoom) -> bool) {
        self.apply_zoom(change, true);
    }

    /// Applies `change` to the zoom; if the level changed, resizes the text
    /// and re-renders the document's graphics, keeping the line at the top
    /// of the window in place. A change the user made (`by_user`, not the
    /// document's ceiling or a new default) is remembered in the settings.
    fn apply_zoom(&self, change: impl FnOnce(&mut Zoom) -> bool, by_user: bool) {
        let mut zoom = self.zoom.get();
        let changed = change(&mut zoom);
        self.zoom.set(zoom);
        self.update_zoom_indicator();
        if !changed {
            return;
        }
        if by_user {
            prefs().note_zoom(zoom.level());
        }
        self.show_zoom();
    }

    /// Resizes the text and the document's graphics to the effective zoom,
    /// keeping the line at the top of the window in place.
    fn show_zoom(&self) {
        let level = self.effective_zoom();
        let session = self.session.borrow().clone();
        if let Some(session) = &session {
            session.hold_anchor();
        }
        self.zoom_css
            .load_from_string(&zoom::css(&self.zoom_class, self.base_px, level));
        if let Some(session) = session {
            session.zoom_to(level as f32);
        }
    }

    /// The zoom the page is drawn at: the window's zoom times the
    /// "physical size" factor (1.0 unless that setting is on).
    fn effective_zoom(&self) -> f64 {
        self.zoom.get().level() * self.physical.get()
    }

    /// Makes `home` the level a zoom reset returns to (the default zoom was
    /// changed in the settings). A window at the old default moves to the
    /// new one; one zoomed elsewhere stays.
    fn set_zoom_home(&self, home: f64) {
        let mut zoom = self.zoom.get();
        let at_home = zoom.at_home();
        zoom.set_home(home);
        self.zoom.set(zoom);
        if at_home {
            self.apply_zoom(Zoom::reset, false);
        } else {
            self.update_zoom_indicator();
        }
    }

    /// Works the "physical size" factor out again for the monitor the
    /// window is on (1.0 when the setting is off), see
    /// [`DocWindow::set_physical`].
    fn update_physical(&self) {
        let factor = if prefs().get().physical_size {
            monitor_factor(&self.window)
        } else {
            1.0
        };
        self.set_physical(factor);
    }

    /// Scales the page by `factor` on top of the zoom (the "physical size"
    /// setting): the text and graphics resize like a zoom (stretched at
    /// once, sharp shortly after) while the zoom shown stays the same, and
    /// the ceiling follows, since the document's limits apply to the page
    /// as drawn. Returns true if the factor changed.
    fn set_physical(&self, factor: f64) -> bool {
        let factor = if factor.is_finite() && factor > 0.0 {
            factor
        } else {
            1.0
        };
        if (factor - self.physical.get()).abs() < 1e-9 {
            return false;
        }
        self.physical.set(factor);
        self.show_zoom();
        let limit = self.session.borrow().as_ref().map(|s| s.zoom_limit.get());
        if let Some(limit) = limit {
            self.limit_zoom(limit, true);
        }
        true
    }

    /// Gives the document shown the memory budget of `bytes` (changed in the
    /// settings), see [`Session::set_budget`].
    fn set_budget(&self, bytes: usize) {
        let session = self.session.borrow().clone();
        if let Some(session) = session {
            session.set_budget(bytes);
        }
    }

    /// Follows a light/dark switch: once GTK has recomputed the styles (on
    /// a later frame, so the text colour is checked every
    /// [`THEME_POLL_MS`] up to [`THEME_POLL_TRIES`] times), the document's
    /// formulas are drawn again in the new text colour (see
    /// [`Session::recolor`]).
    fn follow_theme(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let mut tries = 0;
        glib::timeout_add_local(Duration::from_millis(THEME_POLL_MS), move || {
            tries += 1;
            let Some(window) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let session = window.session.borrow().clone();
            let Some(session) = session else {
                return glib::ControlFlow::Break;
            };
            if session.recolor(text_color(&session.view)) || tries >= THEME_POLL_TRIES {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    /// Sets the zoom ceiling to `limit`, the largest zoom the document's
    /// graphics allow (as drawn, so it is divided by the "physical size"
    /// factor for the window's zoom); if the window is zoomed in further,
    /// it zooms out to the ceiling (keeping the line at the top of the
    /// window in place), unless `keep` is set (after a move to a monitor
    /// with another scale), in which case the ceiling stops at the current
    /// level instead.
    fn limit_zoom(&self, limit: f64, keep: bool) {
        let limit = limit / self.physical.get();
        if keep {
            let mut zoom = self.zoom.get();
            zoom.set_ceiling_keeping_level(limit);
            self.zoom.set(zoom);
            self.update_zoom_indicator();
        } else {
            self.apply_zoom(|zoom| zoom.set_ceiling(limit), false);
        }
    }

    /// Re-renders the current document's graphics for the scale and size
    /// limit of the monitor the window is on now, if either changed (see
    /// [`Session::rescale`]), and works the "physical size" factor out
    /// again for it. Only a move from a known monitor keeps the zoom level:
    /// the window finding its first monitor (the document may have started
    /// with the fallback size limit) is not a move.
    fn follow_monitor(&self) {
        if !self.follows_monitor.get() {
            return;
        }
        self.update_physical();
        let was_on_monitor = self.on_monitor.get();
        let session = self.session.borrow().clone();
        if let Some(session) = session {
            self.on_monitor.set(window_monitor(&session.view).is_some());
            session.rescale(
                screen_scale(&session.view),
                screen_max_px(&session.view),
                was_on_monitor,
            );
        } else {
            self.on_monitor.set(window_monitor(&self.window).is_some());
        }
    }

    /// Shows the zoom percentage in the header bar, or hides it at the
    /// default zoom.
    fn update_zoom_indicator(&self) {
        match self.zoom.get().indicator() {
            Some(text) => {
                self.zoom_indicator.set_label(&text);
                self.zoom_indicator.set_visible(true);
            }
            None => self.zoom_indicator.set_visible(false),
        }
    }

    /// Opens the find bar over the current document and focuses its entry.
    fn open_search(&self) {
        if self.session.borrow().is_none() {
            return;
        }
        self.search_bar.set_search_mode(true);
        self.search_entry.grab_focus();
        self.search_entry.select_region(0, -1);
    }

    /// Handles a key press on the window (ignored while the search entry is
    /// focused, so typing works normally): `/` opens the find bar, `n`/`N`
    /// step between matches, and Escape hides the bar or clears the search.
    fn handle_key(&self, keyval: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let in_entry = gtk4::prelude::RootExt::focus(&self.window).is_some_and(|focus| {
            focus == *self.search_entry.upcast_ref::<gtk4::Widget>()
                || focus.is_ancestor(&self.search_entry)
        });
        if in_entry
            || self.keys_belong_elsewhere()
            || modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK)
        {
            return glib::Propagation::Proceed;
        }
        match keyval {
            gdk::Key::slash => {
                self.open_search();
                glib::Propagation::Stop
            }
            gdk::Key::n => {
                self.navigate_from_key(true);
                glib::Propagation::Stop
            }
            gdk::Key::N => {
                self.navigate_from_key(false);
                glib::Propagation::Stop
            }
            gdk::Key::Escape => {
                self.escape_search();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    }

    /// Whether keys are meant for something on top of the document rather
    /// than the find bar shortcuts: a dialog shown in the window (the error
    /// or link confirmation, where Escape is Cancel), or a popover holding
    /// the focus (the search mode menu, the text's context menu).
    fn keys_belong_elsewhere(&self) -> bool {
        if self.window.visible_dialog().is_some() {
            return true;
        }
        gtk4::prelude::RootExt::focus(&self.window).is_some_and(|focus| {
            focus.is::<gtk4::Popover>() || focus.ancestor(gtk4::Popover::static_type()).is_some()
        })
    }

    /// Steps to the next (`forward`) or previous match, if there is a query.
    fn navigate_from_key(&self, forward: bool) {
        if let Some(session) = self.session.borrow().as_ref() {
            session.navigate(forward);
        }
    }

    /// Hides the find bar (keeping the query and highlights, so `n`/`N`
    /// still work) or, when it is already hidden, clears the search.
    fn escape_search(&self) {
        if self.search_bar.is_search_mode() {
            self.search_bar.set_search_mode(false);
        } else if let Some(session) = self.session.borrow().as_ref() {
            session.clear_search();
        }
    }

    /// Puts the keyboard focus back on the document.
    fn focus_view(&self) {
        if let Some(session) = self.session.borrow().as_ref() {
            session.view.grab_focus();
        }
    }

    /// Switches the find bar to `mode`, re-running the current query.
    fn set_search_mode(self: &Rc<Self>, mode: SearchMode) {
        if self.mode.get() == mode {
            return;
        }
        self.mode.set(mode);
        self.search_mode_button.set_label(mode.short());
        self.search_mode_button.set_tooltip_text(Some(mode.label()));
        if let Some(session) = self.session.borrow().as_ref() {
            let query = self.search_entry.text().to_string();
            session.search(&query, mode);
        }
    }

    /// Updates the find bar's count and buttons from a search outcome. While
    /// more content is still being rendered (the `pending` flag), the count
    /// is followed by "…" so the user knows more results may appear.
    fn show_search_summary(&self, summary: SearchSummary) {
        if summary.error {
            self.search_entry.add_css_class("error");
            self.search_status.set_label("Invalid pattern");
            self.search_prev.set_sensitive(false);
            self.search_next.set_sensitive(false);
            return;
        }
        self.search_entry.remove_css_class("error");
        if summary.total == 0 {
            let text = if self.search_entry.text().is_empty() {
                ""
            } else if summary.pending {
                "Searching…"
            } else {
                "No results"
            };
            self.search_status.set_label(text);
            self.search_prev.set_sensitive(false);
            self.search_next.set_sensitive(false);
            return;
        }
        let text = if summary.pending {
            format!("{} of {} …", summary.current, summary.total)
        } else {
            format!("{} of {}", summary.current, summary.total)
        };
        self.search_status.set_label(&text);
        self.search_prev.set_sensitive(true);
        self.search_next.set_sensitive(true);
    }

    /// Replaces the window's content with a fresh document view titled
    /// after `path`, covered by a loading spinner, and returns the session
    /// for `blocks`. The find bar is hidden and cleared for the new
    /// document.
    fn show_document(self: &Rc<Self>, path: &Path, mut blocks: Vec<Block>) -> Rc<Session> {
        if let Some(old) = self.session.take() {
            old.pool.replace(None);
        }
        // The new document sets its own ceiling as its graphics arrive.
        let mut zoom = self.zoom.get();
        zoom.set_ceiling(f64::INFINITY);
        self.zoom.set(zoom);
        self.update_zoom_indicator();
        self.search_bar.set_search_mode(false);
        let view = gtk4::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk4::WrapMode::WordChar)
            .top_margin(12)
            .bottom_margin(12)
            .left_margin(layout::DOCUMENT_MARGIN)
            .right_margin(layout::DOCUMENT_MARGIN)
            .css_classes([self.zoom_class.as_str()])
            .build();
        create_tags(&view.buffer().tag_table());
        let scrolled = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            // External, not Never: with Never the window's minimum width is
            // the widest widget anchored in the view, so a table or code card
            // fitted to the window would stop it from getting narrower.
            .hscrollbar_policy(gtk4::PolicyType::External)
            .child(&view)
            .build();
        let cover_spinner = adw::Spinner::builder()
            .width_request(48)
            .height_request(48)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Center)
            .hexpand(true)
            .vexpand(true)
            .visible(false)
            .build();
        let cover_box = gtk4::Box::builder()
            .css_classes(["md-loading-cover"])
            .build();
        cover_box.append(&cover_spinner);
        let cover = gtk4::Revealer::builder()
            .transition_type(gtk4::RevealerTransitionType::Crossfade)
            .reveal_child(true)
            .child(&cover_box)
            .build();
        // The strip over the scrollbar's right edge that marks matches; it
        // must not catch clicks, and it sits under the cover so it is hidden
        // while the first screen loads.
        let marks = gtk4::DrawingArea::builder()
            .width_request(6)
            .halign(gtk4::Align::End)
            .valign(gtk4::Align::Fill)
            .can_target(false)
            .build();
        let overlay = gtk4::Overlay::builder().child(&scrolled).build();
        overlay.add_overlay(&marks);
        overlay.add_overlay(&cover);
        overlay.set_vexpand(true);
        overlay.set_hexpand(true);
        let content = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .build();
        content.append(&self.search_bar);
        content.append(&overlay);
        self.toolbar.set_content(Some(&content));
        self.window.set_title(Some(&md_viewer::window_title(path)));
        self.document.replace(Some(path.to_path_buf()));

        let jobs = progressive::jobs(&mut blocks);
        let threads = progressive::worker_count(
            std::thread::available_parallelism().map_or(1, usize::from),
            jobs.len(),
        );
        let units = search::document_units(&blocks);
        let (sender, receiver) = mpsc::channel();
        let search_changed = {
            let window = Rc::downgrade(self);
            Box::new(move |summary| {
                if let Some(window) = window.upgrade() {
                    window.show_search_summary(summary);
                }
            })
        };
        let open_link = {
            let window = Rc::downgrade(self);
            Box::new(move |resolved| {
                if let Some(window) = window.upgrade() {
                    window.open_link(resolved);
                }
            })
        };
        let limit_changed = {
            let window = Rc::downgrade(self);
            Box::new(move |limit, keep| {
                if let Some(window) = window.upgrade() {
                    window.limit_zoom(limit, keep);
                }
            })
        };
        let heading_blocks = links::heading_blocks(&blocks);
        let session = Rc::new(Session {
            view,
            scrolled,
            cover,
            cover_spinner,
            header_spinner: self.spinner.clone(),
            resizable: Rc::new(Resizable::default()),
            progress: RefCell::new(Progress::new(blocks.len(), &jobs)),
            slots: RefCell::new((0..jobs.len()).map(|_| None).collect()),
            blocks: RefCell::new(blocks),
            jobs,
            next_id: Cell::new(0),
            phase: Cell::new(Phase::FirstScreen),
            pool: RefCell::new(None),
            generation: Cell::new(0),
            outstanding: Cell::new(0),
            frontier: Cell::new(0),
            threads,
            settings: Cell::new(RasterSettings::default()),
            shown_zoom: Cell::new(1.0),
            rezoom: RefCell::new(None),
            anchor: RefCell::new(None),
            receiver,
            sender: Mutex::new(sender),
            polling: Cell::new(false),
            search: RefCell::new(Search {
                units,
                ..Search::default()
            }),
            marks,
            search_changed,
            document: path.to_path_buf(),
            links: RefCell::new(LinkRanges::default()),
            anchors: RefCell::new(Anchors::default()),
            pending_anchor: RefCell::new(None),
            last_refresh: Cell::new(None),
            refresh_waiting: Cell::new(false),
            ticking: Cell::new(false),
            idle_frames: Cell::new(0),
            heading_blocks,
            zoom_limit: Cell::new(f64::INFINITY),
            limit_dirty: Cell::new(false),
            keep_zoom: Cell::new(false),
            held_bytes: Cell::new(0),
            budget: Cell::new(prefs().get().budget_bytes()),
            budget_pending: Cell::new(false),
            arrivals: Cell::new(0),
            limit_changed,
            pending_scroll: RefCell::new(None),
            open_link,
            weak_self: RefCell::new(None),
            widget_links: RefCell::new(Vec::new()),
            selected_cell: RefCell::new(None),
            file_checks: RefCell::new(std::collections::HashMap::new()),
            stalled: Cell::new(None),
            waiting_bytes: RefCell::new(std::collections::HashMap::new()),
        });
        session.weak_self.replace(Some(Rc::downgrade(&session)));
        {
            session.wake_ticks();
            // The view's width shows in the horizontal adjustment.
            let weak = Rc::downgrade(&session);
            session.scrolled.hadjustment().connect_changed(move |_| {
                if let Some(session) = weak.upgrade() {
                    session.wake_ticks();
                }
            });
        }
        {
            let weak = Rc::downgrade(&session);
            session.marks.set_draw_func(move |_, cr, width, height| {
                if let Some(session) = weak.upgrade() {
                    session.draw_marks(cr, f64::from(width), f64::from(height));
                }
            });
        }
        {
            let weak = Rc::downgrade(&session);
            let click = gtk4::GestureClick::new();
            click.connect_released(move |gesture, presses, x, y| {
                if gesture.current_button() != gdk::BUTTON_PRIMARY || !layout::opens_link(presses) {
                    return;
                }
                if let Some(session) = weak.upgrade() {
                    session.click_at(x, y);
                }
            });
            session.view.add_controller(click);
        }
        {
            let weak = Rc::downgrade(&session);
            let motion = gtk4::EventControllerMotion::new();
            motion.connect_motion(move |_, x, y| {
                if let Some(session) = weak.upgrade() {
                    session.point_at(x, y);
                }
            });
            session.view.add_controller(motion);
        }
        {
            let weak = Rc::downgrade(&session);
            session.view.set_has_tooltip(true);
            session
                .view
                .connect_query_tooltip(move |_, x, y, _, tooltip| {
                    let Some(session) = weak.upgrade() else {
                        return false;
                    };
                    match session.link_at(f64::from(x), f64::from(y)) {
                        Some((dest, shown)) if !dest.is_empty() => {
                            let view = session.view.upcast_ref();
                            let text = session.link_tooltip_shown(&dest, &shown, view);
                            tooltip.set_text(Some(&text));
                            true
                        }
                        _ => false,
                    }
                });
        }
        session.install_context_menu();
        session.release_anchor_on_input();
        {
            let weak = Rc::downgrade(&session);
            session.scrolled.vadjustment().connect_changed(move |_| {
                if let Some(session) = weak.upgrade() {
                    session.marks.queue_draw();
                    session.wake_ticks();
                    session.advance_frontier();
                    session.schedule_budget();
                }
            });
            // Plain scrolling only changes the value: render more, and draw
            // dropped graphics coming near the view again.
            let weak = Rc::downgrade(&session);
            session
                .scrolled
                .vadjustment()
                .connect_value_changed(move |_| {
                    if let Some(session) = weak.upgrade() {
                        session.advance_frontier();
                        session.schedule_budget();
                    }
                });
        }
        let weak: Weak<Session> = Rc::downgrade(&session);
        glib::timeout_add_local_once(
            Duration::from_millis(progressive::SPINNER_DELAY_MS),
            move || {
                if let Some(session) = weak.upgrade() {
                    if session.phase.get() == Phase::FirstScreen {
                        session.cover_spinner.set_visible(true);
                    }
                }
            },
        );
        self.session.replace(Some(session.clone()));
        // Clearing the entry triggers a search on the new, empty session.
        self.search_entry.set_text("");
        self.search_status.set_label("");
        self.search_prev.set_sensitive(false);
        self.search_next.set_sensitive(false);
        session
    }

    /// The settings graphics are rendered with for `view`: the window's
    /// text size, the display's (possibly fractional) scale, the theme's
    /// text colour, the window's zoom (times the "physical size" factor)
    /// and the memory budget of the settings.
    fn raster_settings(&self, view: &gtk4::TextView) -> RasterSettings {
        RasterSettings {
            font_px: self.base_px,
            scale: screen_scale(view),
            color: text_color(view),
            zoom: self.effective_zoom() as f32,
            max_px: screen_max_px(view),
            budget: prefs().get().budget_bytes(),
        }
    }

    /// Opens a resolved link: web, mail and file destinations are handed to
    /// the desktop's default handler, a Markdown document opens in the
    /// viewer (a new window, scrolled to its fragment if any); a
    /// potentially dangerous file or URL asks first.
    fn open_link(self: &Rc<Self>, action: LinkAction) {
        match action {
            LinkAction::Browse(uri) | LinkAction::Mail(uri) => launch_uri(&self.window, &uri),
            LinkAction::OpenFile(path) => launch_file(&self.window, &path),
            LinkAction::AskFile(path, reason) => {
                self.confirm_open(links::shown_path(&path), &reason, Launch::File(path));
            }
            LinkAction::AskUri(uri, reason) => {
                self.confirm_open(links::shown_uri(&uri), &reason, Launch::Uri(uri));
            }
            LinkAction::Markdown(path, fragment) => {
                open_file_to(self, path, Origin::Chooser, fragment);
            }
            LinkAction::Anchor(_)
            | LinkAction::Missing(_)
            | LinkAction::Refused(_)
            | LinkAction::Nothing => {}
        }
    }

    /// Asks before opening potentially dangerous content (`shown` is the
    /// file or URL as shown to the user), saying why it is considered
    /// dangerous (`reason`); opens `target` only if the user chooses "Open
    /// Anyway" (Cancel is the default).
    fn confirm_open(&self, shown: String, reason: &str, target: Launch) {
        let dialog = confirm_dialog(&shown, reason);
        let window = self.window.clone();
        dialog.connect_response(None, move |_, response| {
            if response == OPEN_ANYWAY {
                match &target {
                    Launch::File(path) => launch_file(&window, path),
                    Launch::Uri(uri) => launch_uri(&window, uri),
                }
            }
        });
        dialog.present(Some(&self.window));
    }
}

/// What the confirmation dialog opens if the user chooses "Open Anyway".
enum Launch {
    /// A local file, in its default application.
    File(PathBuf),
    /// A web or mail URL, in the browser or mail client.
    Uri(String),
}

/// The response id of the confirmation dialog's "Open Anyway" button.
const OPEN_ANYWAY: &str = "open";

/// The dialog asking before potentially dangerous content (`shown`, a file
/// or URL as shown to the user) is opened: the reason, what is opened,
/// Cancel as the default and "Open Anyway" styled as destructive.
fn confirm_dialog(shown: &str, reason: &str) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(
        Some("Open Dangerous Content?"),
        Some(&confirm_body(shown, reason)),
    );
    dialog.add_responses(&[("cancel", "_Cancel"), (OPEN_ANYWAY, "_Open Anyway")]);
    dialog.set_response_appearance(OPEN_ANYWAY, adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog
}

/// The text of the confirmation dialog: why the content is considered
/// dangerous (`reason`, as `links` words it), what opening it means, and
/// what is opened (`shown`, with hidden characters already written out).
fn confirm_body(shown: &str, reason: &str) -> String {
    format!(
        "This link opens potentially dangerous content: {reason}.\n\n\
         It will be opened by another application, outside MD Viewer. Only \
         continue if you trust this document and where it came from.\n\n{shown}"
    )
}

/// Opens the local file at `path` in its default application.
fn launch_file(window: &adw::ApplicationWindow, path: &Path) {
    if let Some(uri) = links::file_uri(path) {
        launch_uri(window, &uri);
    }
}

/// What is known about the local file at `path` for deciding whether it is
/// safe to open (see `links::local_file_risk`); `None` if it does not
/// exist. The content types come from GIO, from the name and from the
/// first bytes (read without blocking, regular files only).
fn file_facts(path: &Path) -> Option<FileFacts> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = std::fs::metadata(path).ok()?;
    let regular = metadata.is_file();
    let (name_type, _) = gio::content_type_guess(Some(path), None);
    let head = if regular {
        md_viewer::read_head(path, 4096).unwrap_or_default()
    } else {
        Vec::new()
    };
    let data_type = if head.is_empty() {
        None
    } else {
        let (sniffed, uncertain) = gio::content_type_guess(None::<&Path>, Some(head.as_slice()));
        (!uncertain && sniffed != "application/octet-stream").then(|| sniffed.to_string())
    };
    // GIO counts every text type as possibly executable (a script); plain
    // text itself is fine, its subtypes (scripts, source) are not.
    let executable = |content_type: &str| {
        content_type != "text/plain" && gio::content_type_can_be_executable(content_type)
    };
    let can_be_executable = executable(&name_type) || data_type.as_deref().is_some_and(executable);
    Some(FileFacts {
        regular,
        executable_bit: metadata.permissions().mode() & 0o111 != 0,
        name_type: name_type.to_string(),
        data_type,
        can_be_executable,
    })
}

/// Looks at the local file `path` ([`file_facts`]) on a thread of its own
/// and calls `done` with the result on the main thread. A file on a slow or
/// stalled mount can take any time to answer; the window stays responsive
/// meanwhile, and a check that never returns only keeps its own thread.
fn file_facts_in_background(path: PathBuf, done: impl FnOnce(Option<FileFacts>) + 'static) {
    let done = glib::thread_guard::ThreadGuard::new(done);
    let context = glib::MainContext::default();
    std::thread::spawn(move || {
        let facts = file_facts(&path);
        context.invoke(move || (done.into_inner())(facts));
    });
}

/// What a link tooltip knows about a local file (see
/// [`Session::link_tooltip`]).
#[derive(Debug, Clone)]
enum FileCheck {
    /// Being looked at in the background.
    Checking,
    /// Looked at: what was found (`None` if it does not exist).
    Done(Option<FileFacts>),
}

/// Hands `uri` to the desktop's default handler (a browser, mail client or
/// file viewer).
fn launch_uri(window: &adw::ApplicationWindow, uri: &str) {
    let launcher = gtk4::UriLauncher::new(uri);
    let window = window.clone();
    let uri = uri.to_string();
    launcher.launch(Some(&window), None::<&gio::Cancellable>, move |result| {
        if let Err(error) = result {
            glib::g_warning!("md_viewer", "Could not open {uri}: {error}");
        }
    });
}

/// The page an empty window shows: an invitation to open a document.
fn start_page() -> adw::StatusPage {
    let button = gtk4::Button::builder()
        .label("Open…")
        .action_name("win.open")
        .halign(gtk4::Align::Center)
        .css_classes(["pill", "suggested-action"])
        .build();
    adw::StatusPage::builder()
        .icon_name("text-x-generic-symbolic")
        .title("Open a Markdown Document")
        .description("Or pass a file on the command line: md_viewer FILE")
        .child(&button)
        .build()
}

/// Shows the file chooser over `window` and opens the picked document,
/// in `window` itself if it is still empty and in a new window otherwise.
/// Cancelling the chooser does nothing.
fn choose_file(window: &Rc<DocWindow>) {
    let filters = gio::ListStore::new::<gtk4::FileFilter>();
    let markdown = gtk4::FileFilter::new();
    markdown.set_name(Some("Markdown"));
    for mime_type in md_viewer::MARKDOWN_MIME_TYPES {
        markdown.add_mime_type(mime_type);
    }
    for pattern in md_viewer::MARKDOWN_PATTERNS {
        markdown.add_pattern(pattern);
    }
    let all = gtk4::FileFilter::new();
    all.set_name(Some("All Files"));
    all.add_pattern("*");
    filters.append(&markdown);
    filters.append(&all);

    let dialog = gtk4::FileDialog::builder()
        .title("Open a Document")
        .modal(true)
        .filters(&filters)
        .default_filter(&markdown)
        .build();
    let folder = md_viewer::chooser_folder(window.document.borrow().as_deref());
    if let Some(folder) = folder {
        dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
    }
    let window = window.clone();
    glib::spawn_future_local(async move {
        let file = match dialog.open_future(Some(&window.window)).await {
            Ok(file) => file,
            Err(error) if error.matches(gtk4::DialogError::Dismissed) => return,
            Err(error) => return show_error(&window.window, &error.to_string()),
        };
        match file.path() {
            Some(path) => open_file(&window, path, Origin::Chooser),
            None => show_error(
                &window.window,
                &format!("Cannot open {}: not a local file", file.uri()),
            ),
        }
    });
}

/// Shows `message` in an alert dialog over `window`.
fn show_error(window: &adw::ApplicationWindow, message: &str) {
    let dialog = adw::AlertDialog::new(Some("Cannot Open Document"), Some(message));
    dialog.add_response("close", "Close");
    dialog.present(Some(window));
}

/// Reports a document that could not be opened: on stderr with exit status
/// 1 for the command line argument, in a dialog over `window` otherwise.
fn report_open_error(window: &DocWindow, origin: Origin, message: &str) {
    if origin.exits_on_error() {
        eprintln!("{message}");
        std::process::exit(1);
    }
    show_error(&window.window, message);
}

/// Opens the document at `path` from `window`.
///
/// The file is read and parsed on the I/O thread pool first, so a failure
/// is reported (see `report_open_error`) before any window changes. The
/// document is then shown in `window` or a new window
/// (`md_viewer::open_target`), and its graphics are rendered by the worker
/// pool while its blocks are appended in order (see [`Session`]).
fn open_file(window: &Rc<DocWindow>, path: PathBuf, origin: Origin) {
    open_file_to(window, path, origin, None);
}

/// Opens the document at `path` from `window`, scrolling to `fragment` (a
/// heading anchor) once it is shown, if given.
fn open_file_to(window: &Rc<DocWindow>, path: PathBuf, origin: Origin, fragment: Option<String>) {
    let window = window.clone();
    glib::spawn_future_local(async move {
        let worker_path = path.clone();
        let parsed = gio::spawn_blocking(move || {
            md_viewer::read_document(&worker_path).map(|text| {
                let mut blocks = md_viewer::render(&text);
                md_viewer::resolve_images(&mut blocks, &worker_path);
                blocks
            })
        })
        .await;
        let blocks = match parsed {
            Ok(Ok(blocks)) => blocks,
            Ok(Err(error)) => {
                let message = md_viewer::error_message(&path, &error);
                return report_open_error(&window, origin, &message);
            }
            Err(_) => {
                let message = format!("Reading {} failed unexpectedly", path.display());
                return report_open_error(&window, origin, &message);
            }
        };
        let has_document = window.document.borrow().is_some();
        let target = match md_viewer::open_target(has_document) {
            Target::SameWindow => window,
            Target::NewWindow => DocWindow::new(&window.app),
        };
        let session = target.show_document(&path, blocks);
        session.start(target.raster_settings(&session.view));
        if let Some(fragment) = fragment {
            session.scroll_to_anchor(&fragment);
        }
    });
}

/// The link in `label` at label position `x, y`, if the pointer is over
/// one: its raw destination and the text it shows. Used for clicking, the
/// pointer cursor and the hover tooltip, so all three agree on the hit.
/// `x, y` are widget coordinates; a label taller or wider than its text
/// (a table cell stretched by its row) draws the text at an offset
/// (`Label::layout_offsets`), which is subtracted before the hit test.
fn label_link_at(
    label: &gtk4::Label,
    links: &[LabelLink],
    x: f64,
    y: f64,
) -> Option<(String, String)> {
    let layout = label.layout();
    let scale = f64::from(pango::SCALE);
    let (offset_x, offset_y) = label.layout_offsets();
    let (x, y) = (x - f64::from(offset_x), y - f64::from(offset_y));
    let (hit, index, _trailing) =
        layout.xy_to_index((x * scale).round() as i32, (y * scale).round() as i32);
    if !hit {
        return None;
    }
    links
        .iter()
        .find(|link| link.range.contains(&(index as usize)))
        .map(|link| {
            let text = label.text();
            let shown = text.get(link.range.clone()).unwrap_or("").to_string();
            (link.dest.clone(), shown)
        })
}

/// The link a primary click on the selectable `label` opens, for a press on
/// the link `pressed` (its destination and text, `None` off a link) and a
/// release at label position `x, y`: the release must be on the same link
/// and the click must have selected nothing (a drag over text selects it
/// instead; run after the label has handled the release, which clears the
/// selection of a plain click). See [`layout::link_click_completes`].
fn label_click_target(
    label: &gtk4::Label,
    links: &[LabelLink],
    pressed: Option<(String, String)>,
    x: f64,
    y: f64,
) -> Option<(String, String)> {
    let released = label_link_at(label, links, x, y);
    layout::link_click_completes(
        pressed.as_ref().map(|(dest, _)| dest.as_str()),
        released.as_ref().map(|(dest, _)| dest.as_str()),
        label.selection_bounds().is_some(),
    )
    .then_some(released)
    .flatten()
}

/// The action group of the right-click menu's actions, as the menu model
/// names them (`ctx.copy`, ...).
const MENU_ACTIONS: &str = "ctx";

/// The CSS class of a table cell holding formulas or images: a row of labels
/// and pictures rather than one label.
const RICH_CELL_CLASS: &str = "md-cell-rich";

/// The CSS class of a table cell the menu's Select All has selected, for a
/// cell of several widgets (see `Session::select_cell`).
const CELL_SELECTED_CLASS: &str = "md-cell-selected";

/// The links of one widget, registered in `Session::widget_links`.
struct WidgetLinks {
    /// The widget: a table-cell label, or a linked picture's card.
    widget: glib::WeakRef<gtk4::Widget>,
    /// Its links (a card has one, covering all of it).
    links: Vec<LabelLink>,
    /// A picture's alt text, the text its link shows.
    alt: Option<String>,
}

/// What a right click is on, with everything the menu's actions need.
struct MenuTarget {
    /// What the menu is built from.
    context: menu::Context,
    /// What the actions work on.
    kind: MenuKind,
    /// The link under the pointer: its destination and the text it shows.
    link: Option<(String, String)>,
}

/// The thing a menu works on.
enum MenuKind {
    /// The document's text, with the inline picture under the pointer.
    Text { texture: Option<gdk::Texture> },
    /// A table cell (its frame) and every label in it (one for a text cell).
    Cell {
        cell: gtk4::Widget,
        labels: Vec<gtk4::Label>,
    },
    /// A code card and its code label.
    Code {
        card: gtk4::Widget,
        label: gtk4::Label,
    },
    /// A standalone picture or diagram with its pixels (`None` while it
    /// shows a spinner or message).
    Picture { texture: Option<gdk::Texture> },
}

/// The target for a code `card`, `None` if it has no code label.
fn code_target(card: &gtk4::Widget) -> Option<MenuTarget> {
    let label = labels_below(card)
        .into_iter()
        .find(|label| label.has_css_class(CODE_TEXT_CLASS))?;
    Some(MenuTarget {
        context: menu::Context {
            surface: menu::Surface::Code,
            link: false,
            image: None,
            selection: label.selection_bounds().is_some(),
        },
        kind: MenuKind::Code {
            card: card.clone(),
            label,
        },
        link: None,
    })
}

/// Every widget below `widget`, depth first.
fn widgets_below(widget: &gtk4::Widget) -> Vec<gtk4::Widget> {
    let mut found = Vec::new();
    let mut child = widget.first_child();
    while let Some(current) = child {
        found.push(current.clone());
        found.extend(widgets_below(&current));
        child = current.next_sibling();
    }
    found
}

/// The labels in `widget` and below it, or `widget` itself if it is one,
/// in order.
fn labels_below(widget: &gtk4::Widget) -> Vec<gtk4::Label> {
    let mut labels = Vec::new();
    labels.extend(widget.downcast_ref::<gtk4::Label>().cloned());
    labels.extend(
        widgets_below(widget)
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk4::Label>().ok()),
    );
    labels
}

/// The text selected in `label`, `None` when nothing is.
fn selected_text(label: &gtk4::Label) -> Option<String> {
    let (start, end) = label.selection_bounds()?;
    Some(
        label
            .text()
            .chars()
            .skip(start as usize)
            .take((end - start) as usize)
            .collect(),
    )
}

/// The position of the pointer event `event` in `label`'s own coordinates
/// (the event's are the surface's), `None` for an event with no position or
/// a label not in a window.
fn event_label_point(label: &gtk4::Label, event: &gdk::Event) -> Option<(f64, f64)> {
    event_widget_point(label.upcast_ref(), event)
}

/// The position of the pointer event `event` in `widget`'s own coordinates
/// (the event's are the surface's), `None` for an event with no position or
/// a widget not in a window.
fn event_widget_point(widget: &gtk4::Widget, event: &gdk::Event) -> Option<(f64, f64)> {
    let (x, y) = event.position()?;
    let native = widget.native()?;
    let (offset_x, offset_y) = native.surface_transform();
    let point = native.compute_point(
        widget,
        &gtk4::graphene::Point::new((x - offset_x) as f32, (y - offset_y) as f32),
    )?;
    Some((f64::from(point.x()), f64::from(point.y())))
}

/// The device scale of the window `widget` is in: the surface's fractional
/// scale (1.25, 1.5, ... with fractional scaling; GTK's integer scale factor
/// rounds those up to 2), or the widget's scale factor before the window has
/// a surface; never below 1.
fn screen_scale(widget: &impl IsA<gtk4::Widget>) -> f32 {
    let scale = widget
        .native()
        .and_then(|native| native.surface())
        .map_or_else(
            || f64::from(widget.scale_factor()),
            |surface| surface.scale(),
        );
    if scale.is_finite() {
        scale.max(1.0) as f32
    } else {
        1.0
    }
}

/// The theme's text colour on `widget`, as 8-bit RGB (formulas are drawn
/// in it).
fn text_color(widget: &impl IsA<gtk4::Widget>) -> [u8; 3] {
    let color = widget.color();
    let channel = layout::color_channel;
    [
        channel(color.red()),
        channel(color.green()),
        channel(color.blue()),
    ]
}

/// The "physical size" factor for the monitor `widget`'s window is on (see
/// `settings::physical_factor`); 1.0 before the window is on a monitor.
fn monitor_factor(widget: &impl IsA<gtk4::Widget>) -> f64 {
    window_monitor(widget).map_or(1.0, |monitor| {
        settings::physical_factor(monitor.geometry().width(), monitor.width_mm())
    })
}

/// The monitor (most of) the window `widget` is in is shown on, if known.
fn window_monitor(widget: &impl IsA<gtk4::Widget>) -> Option<gdk::Monitor> {
    widget
        .native()
        .and_then(|native| native.surface())
        .and_then(|surface| surface.display().monitor_at_surface(&surface))
}

/// The size limit for graphics shown in `widget`: [`graphics::SCREEN_MULTIPLE`]
/// times the monitor its window is on, in device pixels, or
/// [`graphics::FALLBACK_MAX_PX`] before the window is on a monitor.
fn screen_max_px(widget: &impl IsA<gtk4::Widget>) -> [u32; 2] {
    match window_monitor(widget) {
        Some(monitor) => {
            let geometry = monitor.geometry();
            graphics::max_px_for(
                geometry.width(),
                geometry.height(),
                f64::from(screen_scale(widget)),
            )
        }
        None => graphics::FALLBACK_MAX_PX,
    }
}

/// Inserts `text` at the end of `buffer` with the tags for `styles`.
fn insert_styled(buffer: &gtk4::TextBuffer, text: &str, styles: &[Style]) {
    let names: Vec<&str> = styles.iter().map(|style| style.tag_name()).collect();
    buffer.insert_with_tags_by_name(&mut buffer.end_iter(), text, &names);
}

/// The whole buffer's text with embedded objects (child anchors and
/// paintables) represented by U+FFFC, so that character indexes into the
/// string match buffer offsets. `TextBuffer::text` omits those characters,
/// which would drift every match after a table, code card, diagram or
/// formula; `slice` keeps them.
fn searchable_text(buffer: &gtk4::TextBuffer) -> String {
    buffer
        .slice(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

/// Builds the Pango attribute list for a label: the base style attributes
/// from `runs`, plus a light background for every highlighted range (a
/// stronger one for the current match). Labels are styled this way rather
/// than with markup, because mixing `use_markup` with `set_attributes`
/// makes GTK fold the attributes into the label's markup list, where they
/// cannot be cleared again.
fn label_attributes(
    runs: &[StyledRun],
    highlights: &[(std::ops::Range<usize>, bool)],
) -> pango::AttrList {
    let list = pango::AttrList::new();
    for run in runs {
        for style in &run.styles {
            insert_style_attributes(&list, *style, &run.range);
        }
    }
    for (range, current) in highlights {
        let background = if *current {
            SEARCH_CURRENT_RGB
        } else {
            SEARCH_MATCH_RGB
        };
        insert_attribute(
            &list,
            pango::AttrColor::new_background(
                layout::pango_channel(background.0),
                layout::pango_channel(background.1),
                layout::pango_channel(background.2),
            ),
            range,
        );
        insert_attribute(
            &list,
            pango::AttrColor::new_foreground(
                layout::pango_channel(SEARCH_TEXT_RGB.0),
                layout::pango_channel(SEARCH_TEXT_RGB.1),
                layout::pango_channel(SEARCH_TEXT_RGB.2),
            ),
            range,
        );
    }
    list
}

/// Applies the base styling of a label (its `runs`, with no highlights),
/// clearing any search highlights.
fn set_base_attributes(label: &gtk4::Label, runs: &[StyledRun]) {
    set_label_attributes(label, runs, &[]);
}

/// Styles `label` with its `runs` and the search `highlights`
/// ([`label_attributes`]); a label with nothing to style gets no attribute
/// list at all.
fn set_label_attributes(
    label: &gtk4::Label,
    runs: &[StyledRun],
    highlights: &[(std::ops::Range<usize>, bool)],
) {
    if runs.is_empty() && highlights.is_empty() {
        label.set_attributes(None);
    } else {
        label.set_attributes(Some(&label_attributes(runs, highlights)));
    }
}

/// The CSS class of a code card's text label.
const CODE_TEXT_CLASS: &str = "md-code-text";

/// Inserts `attribute` into `list`, covering `range` (in bytes).
fn insert_attribute(
    list: &pango::AttrList,
    attribute: impl Into<pango::Attribute>,
    range: &std::ops::Range<usize>,
) {
    let mut attribute = attribute.into();
    attribute.set_start_index(range.start as u32);
    attribute.set_end_index(range.end as u32);
    list.insert(attribute);
}

/// Inserts the Pango attributes implementing `style` over `range`; the
/// attribute equivalent of `md_viewer::markup_attributes`.
fn insert_style_attributes(list: &pango::AttrList, style: Style, range: &std::ops::Range<usize>) {
    let muted = layout::pango_color(md_viewer::MUTED_COLOR).expect("valid colour");
    match style {
        Style::Heading(_) | Style::Strong => {
            insert_attribute(list, pango::AttrInt::new_weight(pango::Weight::Bold), range)
        }
        Style::Emphasis => {
            insert_attribute(list, pango::AttrInt::new_style(pango::Style::Italic), range)
        }
        Style::Strikethrough => {
            insert_attribute(list, pango::AttrInt::new_strikethrough(true), range)
        }
        Style::Code | Style::CodeBlock => {
            insert_attribute(list, pango::AttrString::new_family("monospace"), range);
            let background = layout::pango_color(md_viewer::CODE_BACKGROUND).expect("valid colour");
            insert_attribute(
                list,
                pango::AttrColor::new_background(background.0, background.1, background.2),
                range,
            );
            insert_attribute(
                list,
                pango::AttrInt::new_background_alpha(layout::percent_alpha(
                    md_viewer::CODE_BACKGROUND_ALPHA,
                )),
                range,
            );
        }
        Style::Quote | Style::Image => {
            insert_attribute(list, pango::AttrInt::new_style(pango::Style::Italic), range);
            insert_attribute(
                list,
                pango::AttrColor::new_foreground(muted.0, muted.1, muted.2),
                range,
            );
        }
        Style::Link => {
            insert_attribute(
                list,
                pango::AttrInt::new_underline(pango::Underline::Single),
                range,
            );
            let link = layout::pango_color(md_viewer::LINK_COLOR).expect("valid colour");
            insert_attribute(
                list,
                pango::AttrColor::new_foreground(link.0, link.1, link.2),
                range,
            );
        }
        Style::Rule => insert_attribute(
            list,
            pango::AttrColor::new_foreground(muted.0, muted.1, muted.2),
            range,
        ),
    }
}

/// Registers one text tag per [`Style`] in `table`, plus the display math
/// centring tag and the two search tags.
fn create_tags(table: &gtk4::TextTagTable) {
    for style in Style::ALL {
        table.add(&tag_for(style));
    }
    table.add(
        &gtk4::TextTag::builder()
            .name(DISPLAY_MATH_TAG)
            .justification(gtk4::Justification::Center)
            .pixels_above_lines(4)
            .pixels_below_lines(4)
            .build(),
    );
    let mut match_background = gdk::RGBA::parse("#ffd500").expect("valid colour");
    match_background.set_alpha(0.45);
    table.add(
        &gtk4::TextTag::builder()
            .name(SEARCH_MATCH_TAG)
            .background_rgba(&match_background)
            .build(),
    );
    let mut current_background = gdk::RGBA::parse("#ff9100").expect("valid colour");
    current_background.set_alpha(0.6);
    table.add(
        &gtk4::TextTag::builder()
            .name(SEARCH_CURRENT_TAG)
            .background_rgba(&current_background)
            .build(),
    );
}

/// Builds the text tag implementing `style`.
fn tag_for(style: Style) -> gtk4::TextTag {
    let muted = gdk::RGBA::parse(md_viewer::MUTED_COLOR).expect("valid colour");
    let mut code_background = gdk::RGBA::parse(md_viewer::CODE_BACKGROUND).expect("valid colour");
    code_background.set_alpha(0.15);
    let link = gdk::RGBA::parse(md_viewer::LINK_COLOR).expect("valid colour");
    let builder = gtk4::TextTag::builder().name(style.tag_name());
    match style {
        Style::Heading(level) => builder
            .weight(pango::Weight::Bold.into_glib())
            .scale(layout::heading_scale(level))
            .pixels_above_lines(6),
        Style::Emphasis => builder.style(pango::Style::Italic),
        Style::Strong => builder.weight(pango::Weight::Bold.into_glib()),
        Style::Strikethrough => builder.strikethrough(true),
        Style::Code => builder
            .family("monospace")
            .background_rgba(&code_background),
        Style::CodeBlock => builder
            .family("monospace")
            .paragraph_background_rgba(&code_background)
            .wrap_mode(gtk4::WrapMode::None)
            .left_margin(28),
        Style::Quote => builder
            .style(pango::Style::Italic)
            .foreground_rgba(&muted)
            .left_margin(36),
        Style::Link => builder
            .underline(pango::Underline::Single)
            .foreground_rgba(&link),
        Style::Image => builder.style(pango::Style::Italic).foreground_rgba(&muted),
        Style::Rule => builder.foreground_rgba(&muted),
    }
    .build()
}

/// A texture drawn at its logical size: a [`Image`] rendered at a device
/// scale of 2 has twice the pixels but the same on-screen size, so formulas
/// and diagrams stay sharp on HiDPI displays. Its picture and size can be
/// replaced (zooming), and the widgets showing it follow.
mod scaled_texture {
    use gtk4::gdk::subclass::prelude::*;
    use gtk4::prelude::*;
    use gtk4::{gdk, glib, graphene};
    use std::cell::{Cell, RefCell};

    /// The instance state: the texture and its logical size.
    #[derive(Default)]
    pub struct Imp {
        /// The device-pixel texture (`None` while a spinner stands in).
        pub texture: RefCell<Option<gdk::Texture>>,
        /// The spinner drawn instead of a dropped texture, with the handler
        /// forwarding its animation frames.
        pub spinner: RefCell<Option<(gdk::Paintable, glib::SignalHandlerId)>>,
        /// The message drawn instead of a texture the document's memory
        /// budget had no room for, in the widget's text colour (dimmed).
        pub message: RefCell<Option<(gtk4::pango::Layout, gdk::RGBA)>>,
        /// The logical width, in pixels.
        pub width: Cell<f64>,
        /// The logical height, in pixels.
        pub height: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Imp {
        const NAME: &'static str = "MdViewerScaledTexture";
        type Type = super::ScaledTexture;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for Imp {}

    impl PaintableImpl for Imp {
        /// The logical width, rounded up.
        fn intrinsic_width(&self) -> i32 {
            self.width.get().ceil() as i32
        }

        /// The logical height, rounded up.
        fn intrinsic_height(&self) -> i32 {
            self.height.get().ceil() as i32
        }

        /// Draws the texture scaled into the requested area, or the spinner
        /// centred in it (at most 32 pixels, and not at all in a tiny area).
        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            let Some(gtk_snapshot) = snapshot.downcast_ref::<gtk4::Snapshot>() else {
                return;
            };
            if let Some(texture) = self.texture.borrow().clone() {
                let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
                gtk_snapshot.append_texture(&texture, &bounds);
            } else if let Some((layout, color)) = &*self.message.borrow() {
                let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
                gtk_snapshot.push_clip(&bounds);
                layout.set_width((width * f64::from(gtk4::pango::SCALE)) as i32);
                let (_, text_height) = layout.pixel_size();
                gtk_snapshot.save();
                gtk_snapshot.translate(&graphene::Point::new(
                    0.0,
                    ((height - f64::from(text_height)) / 2.0).max(0.0) as f32,
                ));
                gtk_snapshot.append_layout(layout, color);
                gtk_snapshot.restore();
                gtk_snapshot.pop();
            } else if let Some((spinner, _)) = &*self.spinner.borrow() {
                let size = super::layout::spinner_size(width, height);
                if size > 0.0 {
                    gtk_snapshot.save();
                    gtk_snapshot.translate(&graphene::Point::new(
                        ((width - size) / 2.0) as f32,
                        ((height - size) / 2.0) as f32,
                    ));
                    spinner.snapshot(snapshot, size, size);
                    gtk_snapshot.restore();
                }
            }
        }
    }
}

/// An image's shared pixel buffer, handed to GDK without copying it.
struct SharedPixels(std::sync::Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedPixels {
    /// The pixels.
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

glib::wrapper! {
    /// A paintable showing an [`Image`] at its logical size.
    pub struct ScaledTexture(ObjectSubclass<scaled_texture::Imp>)
        @implements gdk::Paintable;
}

impl ScaledTexture {
    /// Wraps `image` (premultiplied RGBA) in a paintable of its logical size.
    fn new(image: &Image) -> Self {
        let paintable: Self = glib::Object::new();
        paintable.store(image);
        paintable
    }

    /// A paintable of `width` x `height` logical pixels showing a spinner
    /// (animated while `widget` is mapped) until
    /// [`ScaledTexture::set_image`] gives it pixels: the stand-in for a
    /// graphic still being rendered when its block goes on the page.
    fn pending(width: f64, height: f64, widget: &gtk4::Widget) -> Self {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        let paintable: Self = glib::Object::new();
        paintable.imp().width.set(width);
        paintable.imp().height.set(height);
        paintable.show_spinner(widget);
        paintable
    }

    /// The texture holding the pixels, `None` while a spinner or a message
    /// stands in for them.
    fn pixels(&self) -> Option<gdk::Texture> {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        self.imp().texture.borrow().clone()
    }

    /// The logical size, in pixels.
    fn logical_size(&self) -> (f32, f32) {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        let imp = self.imp();
        (imp.width.get() as f32, imp.height.get() as f32)
    }

    /// Shows `text` instead of the picture, resized to fit it (as wide as
    /// the text, at most `max_width`, wrapped below that): for a graphic
    /// that was still being rendered when its block went on the page and
    /// then failed, so its spinner's size is no use for the message.
    fn show_failure(&self, widget: &gtk4::Widget, text: &str, max_width: f64) {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        let layout = widget.create_pango_layout(Some(text));
        let (natural, _) = layout.pixel_size();
        let width = f64::from(natural).min(max_width.max(1.0)).ceil();
        layout.set_width((width * f64::from(pango::SCALE)) as i32);
        layout.set_wrap(pango::WrapMode::WordChar);
        let (_, height) = layout.pixel_size();
        let imp = self.imp();
        imp.width.set(width);
        imp.height.set(f64::from(height));
        self.show_message(widget, text);
        self.invalidate_size();
    }

    /// Stores `image` as the texture and its logical size.
    fn store(&self, image: &Image) {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        let texture = gdk::MemoryTexture::new(
            image.width as i32,
            image.height as i32,
            gdk::MemoryFormat::R8g8b8a8Premultiplied,
            &glib::Bytes::from_owned(SharedPixels(image.pixels.clone())),
            image.width as usize * 4,
        );
        let imp = self.imp();
        if let Some((spinner, handler)) = imp.spinner.take() {
            spinner.disconnect(handler);
        }
        imp.message.replace(None);
        imp.texture.replace(Some(texture.upcast()));
        imp.width.set(image.logical_width() as f64);
        imp.height.set(image.logical_height() as f64);
    }

    /// Shows `image` instead, at its logical size.
    fn set_image(&self, image: &Image) {
        self.store(image);
        self.invalidate_size();
        self.invalidate_contents();
    }

    /// Frees the texture, keeping the logical size, and draws a spinner
    /// (animated while `widget` is mapped) in its place until
    /// [`ScaledTexture::set_image`] gives it pixels again.
    fn show_spinner(&self, widget: &gtk4::Widget) {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        let spinner = adw::SpinnerPaintable::new(Some(widget));
        let weak = self.downgrade();
        let handler = spinner.connect_invalidate_contents(move |_| {
            if let Some(texture) = weak.upgrade() {
                texture.invalidate_contents();
            }
        });
        let imp = self.imp();
        imp.texture.replace(None);
        imp.message.replace(None);
        if let Some((old, handler)) = imp.spinner.replace(Some((spinner.upcast(), handler))) {
            old.disconnect(handler);
        }
        self.invalidate_contents();
    }

    /// Frees the texture, keeping the logical size, and draws `text` (laid
    /// out with `widget`'s font, centred, wrapping, dimmed) in its place
    /// until [`ScaledTexture::set_image`] gives it pixels again.
    fn show_message(&self, widget: &gtk4::Widget, text: &str) {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        let layout = widget.create_pango_layout(Some(text));
        layout.set_alignment(gtk4::pango::Alignment::Center);
        layout.set_wrap(gtk4::pango::WrapMode::WordChar);
        let color = widget.color();
        let dimmed = gdk::RGBA::new(
            color.red(),
            color.green(),
            color.blue(),
            color.alpha() * 0.55,
        );
        let imp = self.imp();
        imp.texture.replace(None);
        if let Some((spinner, handler)) = imp.spinner.take() {
            spinner.disconnect(handler);
        }
        imp.message.replace(Some((layout, dimmed)));
        self.invalidate_contents();
    }

    /// The message shown in place of the texture, if any.
    #[cfg(test)]
    fn message(&self) -> Option<String> {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        self.imp()
            .message
            .borrow()
            .as_ref()
            .map(|(layout, _)| layout.text().to_string())
    }

    /// True while a spinner stands in for a dropped texture.
    #[cfg(test)]
    fn shows_spinner(&self) -> bool {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        self.imp().spinner.borrow().is_some()
    }

    /// Scales the logical size by `ratio`, stretching the current texture,
    /// and returns the new size.
    fn scale_size(&self, ratio: f64) -> (f32, f32) {
        use gtk4::subclass::prelude::ObjectSubclassIsExt;
        let imp = self.imp();
        imp.width.set(imp.width.get() * ratio);
        imp.height.set(imp.height.get() * ratio);
        self.invalidate_size();
        self.invalidate_contents();
        (imp.width.get() as f32, imp.height.get() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    /// Initializes GTK once for the tests that need it, reporting whether a
    /// display was available (tests that need one are skipped otherwise).
    fn gtk_ready() -> bool {
        static READY: OnceLock<bool> = OnceLock::new();
        *READY.get_or_init(|| gtk4::init().is_ok())
    }

    /// Match highlights use Pango's 16-bit colour range: the intended
    /// yellow background is full red + green, not the near-black of an
    /// 8-bit value passed straight through.
    #[test]
    fn label_attributes_highlight_16_bit_colours() {
        let list = label_attributes(&[], &[(0..1, false)]);
        let mut colours: Vec<String> = list
            .iterator()
            .attrs()
            .into_iter()
            .filter_map(|attr| attr.downcast::<pango::AttrColor>().ok())
            .map(|color| color.color().to_str().to_string())
            .collect();
        colours.sort();
        assert_eq!(
            colours,
            vec!["#000000000000".to_string(), "#ffffd5d50000".to_string()]
        );
    }

    /// The base style runs of a label become the matching Pango attributes:
    /// bold, italic, strikethrough, monospace (with background and alpha),
    /// link underline and quote foreground, each over its own byte range.
    #[test]
    fn label_attributes_include_styles() {
        let runs = vec![
            StyledRun {
                range: 0..3,
                styles: vec![Style::Strong, Style::Emphasis],
            },
            StyledRun {
                range: 3..6,
                styles: vec![Style::Code],
            },
            StyledRun {
                range: 6..8,
                styles: vec![Style::Link],
            },
        ];
        let list = label_attributes(&runs, &[]);
        let mut ints: Vec<(pango::AttrType, u32, u32)> = Vec::new();
        let mut strings: Vec<(pango::AttrType, u32, u32)> = Vec::new();
        for attrs in list.iterator() {
            for attr in attrs {
                if let Some(a) = attr.downcast_ref::<pango::AttrInt>() {
                    ints.push((a.type_(), a.start_index(), a.end_index()));
                }
                if let Some(a) = attr.downcast_ref::<pango::AttrString>() {
                    strings.push((a.type_(), a.start_index(), a.end_index()));
                }
            }
        }
        assert!(ints.contains(&(pango::AttrType::Weight, 0, 3)));
        assert!(ints.contains(&(pango::AttrType::Style, 0, 3)));
        assert!(ints.contains(&(pango::AttrType::BackgroundAlpha, 3, 6)));
        assert!(ints.contains(&(pango::AttrType::Underline, 6, 8)));
        assert!(strings.contains(&(pango::AttrType::Family, 3, 6)));
    }

    /// Every visual style produces Pango attributes over its range, so each
    /// arm of `insert_style_attributes` is exercised (headings and strong
    /// share the bold arm, code and code blocks the monospace arm, quote and
    /// image the muted italic arm, and rules the muted foreground arm).
    #[test]
    fn label_attributes_cover_every_style() {
        for style in Style::ALL {
            let runs = vec![StyledRun {
                range: 0..2,
                styles: vec![style],
            }];
            let list = label_attributes(&runs, &[]);
            let mut count = 0;
            for attrs in list.iterator() {
                count += attrs.into_iter().count();
            }
            assert!(count > 0, "{style:?} produced no attributes");
        }
    }

    /// Checks that build GTK widgets or need a display run together in this
    /// one test (GTK is not thread-safe), skipped when GTK cannot
    /// initialize: the text searched for the buffer keeps character indexes
    /// aligned with buffer offsets (an embedded child anchor becomes U+FFFC
    /// via `slice`), replacing a plain-text label's attributes drops its
    /// previous highlights, every style gets a text tag, code cards show
    /// their code and language, a scaled texture stretches its logical size
    /// and swaps its spinner or message without losing it, a widget not yet
    /// in a window has scale 1, and a label's link hit-testing finds the
    /// destination under a point.
    #[test]
    fn gtk_helpers() {
        if !gtk_ready() {
            return;
        }

        let buffer = gtk4::TextBuffer::new(None);
        buffer.insert(&mut buffer.end_iter(), "ab");
        buffer.create_child_anchor(&mut buffer.end_iter());
        buffer.insert(&mut buffer.end_iter(), "cd");
        let text = searchable_text(&buffer);
        assert_eq!(text.chars().count(), buffer.end_iter().offset() as usize);
        assert_eq!(text.chars().filter(|&c| c == '\u{fffc}').count(), 1);
        assert_eq!(
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .chars()
                .count(),
            4
        );

        let label = gtk4::Label::new(Some("Alice coffee"));
        let background_ranges = |label: &gtk4::Label| {
            let layout = label.layout();
            let Some(attrs) = layout.attributes() else {
                return Vec::new();
            };
            let mut ranges = Vec::new();
            for attrs in attrs.iterator() {
                for attr in attrs {
                    if let Ok(color) = attr.downcast::<pango::AttrColor>() {
                        if color.type_() == pango::AttrType::Background {
                            ranges.push((color.start_index(), color.end_index()));
                        }
                    }
                }
            }
            ranges
        };
        label.set_attributes(Some(&label_attributes(&[], &[(0..1, false)])));
        assert!(background_ranges(&label).contains(&(0, 1)));
        label.set_attributes(Some(&label_attributes(&[], &[(6..12, false)])));
        let ranges = background_ranges(&label);
        assert!(!ranges.contains(&(0, 1)), "{ranges:?}");
        assert!(ranges.contains(&(6, 12)), "{ranges:?}");

        // Every style, plus display math and the two search tags, is
        // registered; a heading's tag carries its name.
        let table = gtk4::TextTagTable::new();
        create_tags(&table);
        for style in Style::ALL {
            assert!(table.lookup(style.tag_name()).is_some(), "{style:?}");
        }
        assert!(table.lookup(DISPLAY_MATH_TAG).is_some());
        assert!(table.lookup(SEARCH_MATCH_TAG).is_some());
        assert!(table.lookup(SEARCH_CURRENT_TAG).is_some());
        assert_eq!(tag_for(Style::Heading(1)).name().as_deref(), Some("h1"));
        assert_eq!(tag_for(Style::Code).name().as_deref(), Some("code"));

        // A code card shows the code verbatim in its text label and names the
        // language in its header.
        let code = CodeBlock {
            language: Some("rust".to_string()),
            text: "fn main() {}".to_string(),
            indent: 0,
        };
        let (card, code_label) = code_card(&code);
        assert_eq!(code_label.text().as_str(), "fn main() {}");
        let header = card.first_child().expect("card starts with its header");
        let language = header
            .first_child()
            .expect("header starts with the language");
        assert_eq!(
            language
                .downcast::<gtk4::Label>()
                .expect("language label")
                .text()
                .as_str(),
            "rust"
        );

        // Stretching a scaled texture scales its logical size.
        let image = Image {
            width: 40,
            height: 20,
            scale: 2.0,
            depth: 0.0,
            pixels: vec![0; 40 * 20 * 4].into(),
            labels: Vec::new(),
            max_zoom: 1.0,
        };
        let texture = ScaledTexture::new(&image);
        assert_eq!(texture.scale_size(2.0), (40.0, 20.0));

        // A spinner replaces an earlier spinner, and a message replaces a
        // spinner; neither changes the logical size.
        let owner = gtk4::Label::new(None);
        let width = texture.intrinsic_width();
        texture.show_spinner(owner.upcast_ref());
        texture.show_spinner(owner.upcast_ref());
        assert!(texture.shows_spinner());
        texture.show_message(owner.upcast_ref(), "limit");
        assert!(!texture.shows_spinner());
        assert_eq!(texture.message().as_deref(), Some("limit"));
        assert_eq!(texture.intrinsic_width(), width);
        // A spinner is drawn into an area big enough for it, and left out
        // of one too small (under 8 pixels), drawing nothing at all.
        texture.show_spinner(owner.upcast_ref());
        let drawn = |size: f64| {
            let snapshot = gtk4::Snapshot::new();
            texture.snapshot(snapshot.upcast_ref::<gdk::Snapshot>(), size, size);
            snapshot.to_node().is_some()
        };
        assert!(drawn(40.0));
        assert!(!drawn(4.0));

        // A widget in no window yet has its own scale factor (1 here).
        assert_eq!(screen_scale(&owner), 1.0);

        // A click inside the first characters finds a link covering them; a
        // point in a gap or with no links finds nothing.
        // (In a window, so it is allocated: `layout_offsets` needs that.)
        let link_label = gtk4::Label::new(Some("Alice coffee"));
        let link_window = gtk4::Window::builder().child(&link_label).build();
        link_window.present();
        pump(|| link_label.height() > 0, Duration::from_secs(5));
        let (_, height) = link_label.layout().pixel_size();
        let y = f64::from(height) / 2.0;
        let links = vec![LabelLink {
            range: 0..5,
            dest: "u".to_string(),
        }];
        assert_eq!(
            label_link_at(&link_label, &links, 0.5, y),
            Some(("u".to_string(), "Alice".to_string()))
        );
        let gap = vec![LabelLink {
            range: 10..20,
            dest: "v".to_string(),
        }];
        assert_eq!(label_link_at(&link_label, &gap, 0.5, y), None);
        assert_eq!(label_link_at(&link_label, &[], 0.5, y), None);
        link_window.close();

        stretched_label_link_hit();

        session_checks();
    }

    /// Checks that a label much bigger than its text, as a table cell
    /// stretched by a tall neighbour is (part of [`gtk_helpers`], which owns
    /// the GTK thread), finds its link where the text is drawn: the hit
    /// test must account for `Label::layout_offsets`, not assume the text
    /// starts at the label's top left. The text is centred both ways, as in
    /// the cells (vertically by default, horizontally by the alignment).
    fn stretched_label_link_hit() {
        let label = gtk4::Label::builder()
            .label("Core Network")
            .xalign(0.5)
            .yalign(0.5)
            .hexpand(true)
            .vexpand(true)
            .build();
        let window = gtk4::Window::builder()
            .default_width(400)
            .default_height(300)
            .child(&label)
            .build();
        window.present();
        pump(|| label.height() >= 250, Duration::from_secs(5));
        assert!(label.height() >= 250, "the label was not stretched");
        let (_, text_height) = label.layout().pixel_size();
        let (offset_x, offset_y) = label.layout_offsets();
        assert!(offset_y > 50 && offset_x > 50, "{offset_x}, {offset_y}");
        let links = vec![LabelLink {
            range: 0..12,
            dest: "core-network/INDEX.md".to_string(),
        }];
        let expected = Some((
            "core-network/INDEX.md".to_string(),
            "Core Network".to_string(),
        ));
        // On the drawn text: a hit.
        let on_text = (
            f64::from(offset_x) + 2.0,
            f64::from(offset_y + text_height / 2),
        );
        assert_eq!(
            label_link_at(&label, &links, on_text.0, on_text.1),
            expected
        );
        // Where the text would be if it started at the label's corner (the
        // old, wrong zone), and below the text: no hit.
        assert_eq!(
            label_link_at(&label, &links, 2.0, f64::from(text_height) / 2.0),
            None
        );
        assert_eq!(
            label_link_at(
                &label,
                &links,
                on_text.0,
                f64::from(offset_y + text_height + 20)
            ),
            None
        );
        window.close();
        window.close();
    }

    /// Checks on a real window and document session (part of
    /// [`gtk_helpers`], which owns the GTK thread): every heading of a text
    /// block is registered at the buffer offset of its own first character,
    /// with repeats suffixed, so `#fragment` links find each of them; an
    /// anchor requested before its heading is appended is remembered.
    fn session_checks() {
        adw::init().expect("libadwaita initializes once GTK does");
        let app = adw::Application::builder()
            .application_id("io.github.TheHolm.md_viewer.Tests")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gio::Cancellable>)
            .expect("the test application registers");
        let window = DocWindow::new(&app);
        let markdown = "# Intro\n\nSome text.\n\n## Usage\n\n- item\n\n## Usage\n\n## Über uns\n";
        let session =
            window.show_document(Path::new("/doc/readme.md"), md_viewer::render(markdown));
        session.start(RasterSettings::default());
        let buffer = session.view.buffer();
        let text_at = |fragment: &str| {
            let offset = session.anchors.borrow().lookup(fragment)?;
            let start = buffer.iter_at_offset(offset);
            let mut end = start;
            end.forward_to_line_end();
            Some(buffer.text(&start, &end, false).to_string())
        };
        assert_eq!(text_at("intro").as_deref(), Some("Intro"));
        assert_eq!(text_at("usage").as_deref(), Some("Usage"));
        assert_eq!(text_at("usage-1").as_deref(), Some("Usage"));
        assert_eq!(text_at("über-uns").as_deref(), Some("Über uns"));
        let first = session.anchors.borrow().lookup("usage");
        let second = session.anchors.borrow().lookup("usage-1");
        assert!(first < second, "{first:?} {second:?}");
        // A clicked fragment is resolved, decoded and found.
        session.click_link("#%C3%BCber-uns");
        assert!(session.pending_anchor.borrow().is_none());
        // A fragment naming no heading leaves nothing pending; `#` alone
        // scrolls to the top.
        session.click_link("#later");
        assert!(session.pending_anchor.borrow().is_none());
        session.click_link("#");
        assert_eq!(session.scrolled.vadjustment().value(), 0.0);
        // Once the page has settled, the frame callback stops; a change
        // (here a held spot, as a zoom makes) starts it again.
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while session.ticking.get() {
            assert!(
                std::time::Instant::now() < deadline,
                "the frame callback stops"
            );
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        session.hold_anchor();
        assert!(session.ticking.get());
        session.release_anchor();
        window.window.close();
        dropped_session_checks(&app);
        resize_after_idle_checks(&app);
        far_heading_checks(&app);
        size_limit_checks(&app);
        link_safety_checks(&app);
    }

    /// Checks of link safety with GIO's real type detection (part of
    /// [`gtk_helpers`]): images, PDFs and plain text are safe; scripts,
    /// executables, launchers, a text file that is really a script and a
    /// file whose name lies are potentially dangerous; clicking one shows
    /// the confirmation dialog (and opens nothing), whose text gives the
    /// reason; tooltips say what a click does.
    fn link_safety_checks(app: &adw::Application) {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("temporary directory");
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).expect("write file");
            path
        };
        let mut png = Vec::new();
        image::RgbaImage::new(2, 2)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode PNG");
        let risk = |path: &Path| {
            let facts = file_facts(path).expect("file exists");
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            links::local_file_risk(&name, &facts)
        };
        assert_eq!(risk(&write("pic.png", &png)), None);
        assert_eq!(risk(&write("notes.txt", b"just some notes\n")), None);
        assert_eq!(
            risk(&write("doc.pdf", b"%PDF-1.4\n%\xe2\xe3\n1 0 obj\n")),
            None
        );
        let script = write("run.sh", b"#!/bin/sh\necho hi\n");
        assert!(risk(&script).is_some());
        let tool = write(
            "tool",
            b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        );
        assert!(risk(&tool).is_some());
        let marked = write("marked.png", &png);
        std::fs::set_permissions(&marked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(risk(&marked).unwrap().contains("executable"));
        let launcher = write("app.desktop", b"[Desktop Entry]\nExec=rm -rf ~\n");
        assert!(risk(&launcher).unwrap().contains("launcher"));
        let fake = write("fake.txt", b"#!/bin/sh\nrm -rf ~\n");
        assert!(risk(&fake).is_some());
        let disguised = write(
            "cat.png",
            b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        );
        assert!(risk(&disguised).is_some());
        assert_eq!(file_facts(&dir.path().join("missing")), None);
        let fifo = dir.path().join("pipe.png");
        let made = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(made.success());
        assert!(risk(&fifo).unwrap().contains("not a regular file"));

        let body = confirm_body("/d/run.sh", "it is a program or script");
        assert!(body.starts_with(
            "This link opens potentially dangerous content: it is a program or script."
        ));
        assert!(body.ends_with("/d/run.sh"));

        // Clicking a dangerous file asks (once the file has been looked at
        // in the background); a missing one or a refused link does nothing;
        // tooltips tell them apart.
        let document = write("doc.md", b"[run](run.sh)\n");
        let window = DocWindow::new(app);
        let session = window.show_document(&document, md_viewer::render("[run](run.sh)\n"));
        session.start(RasterSettings::default());
        assert!(window.window.visible_dialog().is_none());
        session.click_link("missing.zip");
        session.click_link("ftp://example.com/x");
        pump(|| false, Duration::from_millis(200));
        assert!(window.window.visible_dialog().is_none());
        session.click_link("run.sh");
        let dialog = confirmation(&window);
        assert!(dialog.body().contains("could run code"));
        assert_eq!(dialog.default_response().as_deref(), Some("cancel"));
        assert_eq!(dialog.close_response(), "cancel");
        dialog.close();
        let view = session.view.clone().upcast::<gtk4::Widget>();
        assert!(session
            .link_tooltip("run.sh", &view)
            .starts_with("⚠ Potentially dangerous: "));
        assert!(session
            .link_tooltip("pic.png", &view)
            .starts_with("Checking the file…"));
        let tooltip = |dest: &str| {
            let mut tooltip = session.link_tooltip(dest, &view);
            pump(
                || {
                    tooltip = session.link_tooltip(dest, &view);
                    !tooltip.starts_with("Checking")
                },
                Duration::from_secs(10),
            );
            tooltip
        };
        assert!(tooltip("pic.png").starts_with("Open with the default application: "));
        assert!(tooltip("missing.zip").starts_with("File not found: "));
        assert!(tooltip("ftp://example.com/x").starts_with("Not opened: "));
        // Web and mail links that ask first: a user name hiding the host,
        // the local network, a mail client asked to attach a file. Their
        // dialogs show what is opened with hidden characters written out.
        for (dest, reason) in [
            (
                "https://bank.example%2F@evil.example/",
                "it opens evil.example",
            ),
            (
                "http://192.168.1.1/reset",
                "on your computer or local network",
            ),
            (
                "mailto:a@b.example?attach=%2Fhome%2Fu%2F.ssh%2Fid_rsa",
                "attach the file /home/u/.ssh/id_rsa",
            ),
        ] {
            assert!(
                tooltip(dest).starts_with("⚠ Potentially dangerous: "),
                "{dest}"
            );
            session.click_link(dest);
            let dialog = confirmation(&window);
            assert!(dialog.body().contains(reason), "{}", dialog.body());
            assert_eq!(dialog.default_response().as_deref(), Some("cancel"));
            dialog.close();
            pump(
                || window.window.visible_dialog().is_none(),
                Duration::from_secs(5),
            );
        }
        session.click_link("mailto:a@b.example?body=%E2%80%AE&attach=x");
        let dialog = confirmation(&window);
        assert!(
            dialog.body().ends_with("body=<U+202E>&attach=x"),
            "{}",
            dialog.body()
        );
        dialog.close();
        window.window.close();
        shown_text_checks(app);
        hidden_code_checks(app);
        stalled_block_checks(app);
    }

    /// A link whose text names another site than it opens, in the text and
    /// in a table cell (part of [`gtk_helpers`]): the link under the
    /// pointer comes with its text, the tooltip warns and a click asks
    /// first.
    fn shown_text_checks(app: &adw::Application) {
        let markdown = "Pay at [https://bank.example](https://evil.example/login).\n\n\
                        | a |\n|---|\n| [bank.example](https://evil.example/) |\n";
        let window = DocWindow::new(app);
        let session = window.show_document(Path::new("/doc/shown.md"), md_viewer::render(markdown));
        session.start(RasterSettings::default());
        settle(&session);
        let (range, _) = session
            .links
            .borrow()
            .range_at(8)
            .map(|(range, dest)| (range, dest.to_string()))
            .expect("the link in the text");
        let rect = session
            .view
            .iter_location(&session.view.buffer().iter_at_offset(range.start as i32 + 2));
        let (x, y) = session.view.buffer_to_window_coords(
            gtk4::TextWindowType::Widget,
            rect.x(),
            rect.y() + rect.height() / 2,
        );
        let (dest, shown) = session
            .link_at(f64::from(x), f64::from(y))
            .expect("a link under the point");
        assert_eq!(
            (dest.as_str(), shown.as_str()),
            ("https://evil.example/login", "https://bank.example")
        );
        let view = session.view.clone().upcast::<gtk4::Widget>();
        let tooltip = session.link_tooltip_shown(&dest, &shown, &view);
        assert!(
            tooltip.contains("its text shows bank.example but it opens evil.example"),
            "{tooltip}"
        );
        session.click_at(f64::from(x), f64::from(y));
        let dialog = confirmation(&window);
        assert!(dialog.body().contains("its text shows bank.example"));
        dialog.close();
        pump(
            || window.window.visible_dialog().is_none(),
            Duration::from_secs(5),
        );
        // The same check for a link in a table cell.
        let cell = descendants(session.view.upcast_ref())
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk4::Label>().ok())
            .find(|label| label.text() == "bank.example")
            .expect("the cell label");
        let links = vec![LabelLink {
            range: 0..12,
            dest: "https://evil.example/".to_string(),
        }];
        let (_, height) = cell.layout().pixel_size();
        let (dest, shown) =
            label_link_at(&cell, &links, 1.0, f64::from(height) / 2.0).expect("the cell link");
        assert_eq!(shown, "bank.example");
        let tooltip = session.link_tooltip_shown(&dest, &shown, cell.upcast_ref());
        assert!(tooltip.contains("but it opens evil.example"), "{tooltip}");
        window.window.close();
    }

    /// Runs the main loop until `done` returns true, for at most `limit`
    /// (then returns anyway; callers assert what they need).
    fn pump(mut done: impl FnMut() -> bool, limit: Duration) {
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + limit;
        while !done() && std::time::Instant::now() < deadline {
            while context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits for the confirmation dialog of `window` to show (a click on a
    /// local file opens it once the file has been looked at in the
    /// background) and returns it.
    fn confirmation(window: &DocWindow) -> adw::AlertDialog {
        pump(
            || window.window.visible_dialog().is_some(),
            Duration::from_secs(10),
        );
        let dialog = window
            .window
            .visible_dialog()
            .expect("the confirmation dialog")
            .downcast::<adw::AlertDialog>()
            .expect("an alert dialog");
        assert_eq!(dialog.heading().as_deref(), Some("Open Dangerous Content?"));
        dialog
    }

    /// Checks of code with hidden characters on a real window (part of
    /// [`gtk_helpers`]): a code card whose code holds a right-to-left
    /// override and an escape shows a warning listing them and the
    /// characters written out (a clean one shows neither), the written-out
    /// form is what is searched, a linked inline picture is a link over its
    /// character, and a missing image in a table cell says why.
    fn hidden_code_checks(app: &adw::Application) {
        let dir = tempfile::tempdir().expect("temporary directory");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 200, 255]))
            .save(dir.path().join("dot.png"))
            .expect("write picture");
        let markdown = "```sh\necho safe\u{202e}\u{1b}[8m; rm -rf ~\n```\n\n```\nclean\n```\n\n\
                        See [![dot](dot.png)](other.md) here.\n\n| a |\n|---|\n| ![gone](gone.png) |\n";
        let document = dir.path().join("code.md");
        let mut blocks = md_viewer::render(markdown);
        md_viewer::resolve_images(&mut blocks, &document);
        let window = DocWindow::new(app);
        let session = window.show_document(&document, blocks);
        session.start(RasterSettings::default());
        settle(&session);
        // The linked inline picture is a link over its buffer character;
        // the missing image in the table cell says why in its place.
        let chars = session.view.buffer().char_count() as usize;
        let linked: Vec<usize> = (0..chars)
            .filter(|offset| session.links.borrow().dest_at(*offset) == Some("other.md"))
            .collect();
        assert_eq!(linked.len(), 1, "one picture character: {linked:?}");
        let cells: Vec<String> = descendants(session.view.upcast_ref())
            .iter()
            .filter_map(|widget| widget.clone().downcast::<gtk4::Label>().ok())
            .map(|label| label.text().to_string())
            .collect();
        assert!(
            cells.iter().any(|text| text.starts_with("[image: gone — ")),
            "{cells:?}"
        );
        let widgets = descendants(session.view.upcast_ref());
        let badges: Vec<&gtk4::Widget> = widgets
            .iter()
            .filter(|widget| widget.has_css_class(HIDDEN_BADGE_CLASS))
            .collect();
        assert_eq!(badges.len(), 1, "only the code with hidden characters");
        let tooltip = badges[0].tooltip_text().unwrap_or_default();
        assert!(
            tooltip.contains("U+202E right-to-left override"),
            "{tooltip}"
        );
        assert!(tooltip.contains("U+001B escape"), "{tooltip}");
        let labels: Vec<String> = widgets
            .iter()
            .filter(|widget| widget.has_css_class(CODE_TEXT_CLASS))
            .filter_map(|widget| widget.clone().downcast::<gtk4::Label>().ok())
            .map(|label| label.text().to_string())
            .collect();
        assert_eq!(
            labels,
            vec![
                "echo safe<U+202E><U+001B>[8m; rm -rf ~".to_string(),
                "clean".to_string()
            ]
        );
        // The written-out form is what the find bar searches in a card.
        assert_eq!(session.search("U+202E", SearchMode::default()).total, 1);
        window.window.close();
    }

    /// Checks of a block whose graphics are slow (part of [`gtk_helpers`]),
    /// driven by hand rather than by workers so nothing has to be slow: a
    /// block that waited long enough goes on the page with spinners for
    /// its missing graphics, and the blocks after it follow; a graphic
    /// arriving late fills its spinner in, and one failing late says why in
    /// its place; a zoom renders a pending graphic again, but not a failed
    /// one.
    fn stalled_block_checks(app: &adw::Application) {
        let markdown = "A $a$ and $$b$$\n\n```\ncode\n```\n\nThen $c$\n";
        let window = DocWindow::new(app);
        let session = window.show_document(Path::new("/doc/slow.md"), md_viewer::render(markdown));
        // Every graphic counts as handed out, and none arrives by itself.
        session.frontier.set(session.jobs.len());
        session.outstanding.set(session.jobs.len());
        let generation = session.generation.get();
        let long_ago = || std::time::Instant::now() - Duration::from_secs(5);
        session.poll();
        assert_eq!(session.progress.borrow().shown(), 0, "waits at first");
        assert!(session.stalled.get().is_some());
        session.stalled.set(Some((0, long_ago())));
        session.poll();
        // The text went on the page without its formulas, then the code.
        assert_eq!(session.progress.borrow().shown(), 2);
        let held = |id: usize| {
            session.slots.borrow()[id]
                .as_ref()
                .map(|slot| slot.held.get())
        };
        assert_eq!(held(0), Some(Held::Pending));
        assert_eq!(held(1), Some(Held::Pending));
        assert!(session.slots.borrow()[0]
            .as_ref()
            .unwrap()
            .texture
            .shows_spinner());
        let image = graphics::render_math("a", false, &RasterSettings::default()).unwrap();
        let send = |id: usize, rendered: Rendered| {
            session
                .sender
                .lock()
                .unwrap()
                .send((generation, id, rendered))
                .unwrap();
        };
        send(0, Ok(image.clone()));
        send(1, Err("boom".to_string()));
        session.poll();
        assert_eq!(held(0), Some(Held::Drawn));
        // A drawn graphic failing to render again (at another zoom) keeps
        // what it shows.
        send(0, Err("later".to_string()));
        session.poll();
        assert_eq!(held(0), Some(Held::Drawn));
        assert!(!session.slots.borrow()[0]
            .as_ref()
            .unwrap()
            .texture
            .shows_spinner());
        assert_eq!(held(1), Some(Held::Failed));
        let message = session.slots.borrow()[1]
            .as_ref()
            .unwrap()
            .texture
            .message();
        assert_eq!(message.as_deref(), Some("⚠ could not be rendered: boom"));
        // The last block waits too, then goes on the page.
        session.stalled.set(Some((2, long_ago())));
        session.poll();
        assert!(session.progress.borrow().all_shown());
        assert_eq!(held(2), Some(Held::Pending));
        // A zoom re-renders the pending formula (and the drawn one), not the
        // failed one; it then arrives through the real workers.
        window.change_zoom(Zoom::zoom_in);
        session
            .rezoom
            .take()
            .expect("a re-render is waiting")
            .remove();
        session.rerender();
        settle(&session);
        assert_eq!(held(0), Some(Held::Drawn));
        assert_eq!(held(1), Some(Held::Failed));
        assert_eq!(held(2), Some(Held::Drawn));
        window.window.close();
    }

    /// A frame callback that outlives its session (the view still on screen,
    /// the session freed) stops at its next frame instead of acting on
    /// the freed session (part of [`gtk_helpers`]).
    fn dropped_session_checks(app: &adw::Application) {
        let window = DocWindow::new(app);
        let session =
            window.show_document(Path::new("/doc/drop.md"), md_viewer::render("Some text.\n"));
        session.start(RasterSettings::default());
        settle(&session);
        let view = session.view.clone();
        let context = glib::MainContext::default();
        assert!(view.is_mapped(), "the view is on screen");
        // A callback runs only on a later frame: wake it, then free the
        // session while the view stays in the window.
        session.ticking.set(false);
        session.wake_ticks();
        let weak = Rc::downgrade(&session);
        window.session.replace(None);
        drop(session);
        assert!(weak.upgrade().is_none(), "the session is freed");
        // The callback stops (removing itself): a fresh one added after it
        // still sees its frames.
        let frames = Rc::new(Cell::new(0));
        {
            let frames = frames.clone();
            view.add_tick_callback(move |_, _| {
                frames.set(frames.get() + 1);
                glib::ControlFlow::Continue
            });
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while frames.get() < 3 {
            assert!(std::time::Instant::now() < deadline, "frames are drawn");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        window.window.close();
    }

    /// A change of the view's width wakes the stopped frame callback
    /// (part of [`gtk_helpers`]): GTK reports a new width through the
    /// horizontal adjustment's `changed` signal, and the callback then
    /// re-sizes tables, pictures and code cards. (Headless X without a
    /// window manager does not resize windows, so the signal is emitted
    /// directly.)
    fn resize_after_idle_checks(app: &adw::Application) {
        let window = DocWindow::new(app);
        let session = window.show_document(
            Path::new("/doc/table.md"),
            md_viewer::render("| a | b |\n|---|---|\n| 1 | 2 |\n"),
        );
        session.start(RasterSettings::default());
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !(session.progress.borrow().all_shown() && !session.ticking.get()) {
            assert!(std::time::Instant::now() < deadline, "the page goes idle");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        session
            .scrolled
            .hadjustment()
            .emit_by_name::<()>("changed", &[]);
        assert!(session.ticking.get());
        window.window.close();
    }

    /// A link to a heading far beyond what lazy rendering has put on the
    /// page renders up to it and scrolls there (part of [`gtk_helpers`]).
    /// While it loads, a search refresh requested within
    /// [`layout::SEARCH_REFRESH_MS`] of the last one is delayed (further
    /// requests merge into it), stepping to the next match refreshes at
    /// once, and the delayed refresh still runs.
    fn far_heading_checks(app: &adw::Application) {
        let mut markdown = String::from("# Top\n\n[far](#far-away)\n\n");
        for i in 0..400 {
            markdown += &format!("Formula $x_{{{i}}}$ here.\n\n");
        }
        markdown += "## Far away\n\nThe end.\n";
        let window = DocWindow::new(app);
        let session = window.show_document(Path::new("/doc/far.md"), md_viewer::render(&markdown));
        session.start(RasterSettings::default());
        let context = glib::MainContext::default();
        for _ in 0..20 {
            context.iteration(false);
        }
        assert!(session.anchors.borrow().lookup("far-away").is_none());
        let summary = session.search("Formula", SearchMode::SmartCase);
        assert_eq!(summary.total, 400);
        // Blocks appended soon after a refresh wait for one later refresh:
        // a second request meanwhile is merged into it, and stepping
        // through the matches refreshes them first.
        assert!(!session.progress.borrow().all_shown());
        let recently = std::time::Instant::now() - Duration::from_millis(20);
        session.last_refresh.set(Some(recently));
        session.request_refresh();
        assert!(session.refresh_waiting.get(), "the refresh is delayed");
        session.request_refresh();
        assert!(session.refresh_waiting.get());
        let before = session.last_refresh.get().expect("refreshed");
        let stepped = session.navigate(true);
        assert!(
            session.last_refresh.get().expect("refreshed") > before,
            "navigating refreshes"
        );
        assert_eq!(stepped.total, 400);
        session.click_link("#far-away");
        assert_eq!(session.pending_anchor.borrow().as_deref(), Some("far-away"));
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while session.pending_anchor.borrow().is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "the heading is reached"
            );
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(session.anchors.borrow().lookup("far-away").is_some());
        // The search, refreshed in throttled steps while the blocks came in,
        // still finds every match, now all on the page.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while session.refresh_waiting.get() {
            assert!(std::time::Instant::now() < deadline, "the refresh runs");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        let summary = session.summary();
        assert_eq!(summary.total, 400);
        assert!(!summary.pending);
        window.window.close();
    }

    /// Checks of the graphics size limit on a real window (part of
    /// [`gtk_helpers`]): an image and an inline formula too large at 100%
    /// show why in their place; a window zoomed in further than a wide
    /// picture allows zooms out to the picture's limit once it arrives, and
    /// the header bar shows the zoom with "(max)".
    fn size_limit_checks(app: &adw::Application) {
        let dir = tempfile::tempdir().expect("temporary directory");
        let svg = |name: &str, width: u32| {
            let path = dir.path().join(name);
            let svg = format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"10\"/>"
            );
            std::fs::write(&path, svg).expect("write SVG");
            path
        };
        // Ten 1920 px screens are 19,200 px: this one allows 150%.
        svg("wide.svg", 12_800);
        svg("huge.svg", 30_000);
        let document = dir.path().join("doc.md");
        let markdown = "![wide](wide.svg)\n\n![huge](huge.svg)\n\nA $\\rule{100000em}{1em}$ b\n";
        let window = DocWindow::new(app);
        window.change_zoom(|zoom| zoom.set(2.0));
        let mut blocks = md_viewer::render(markdown);
        md_viewer::resolve_images(&mut blocks, &document);
        let session = window.show_document(&document, blocks);
        session.start(RasterSettings {
            zoom: 2.0,
            ..RasterSettings::default()
        });
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !(session.progress.borrow().all_shown() && session.outstanding.get() == 0) {
            assert!(std::time::Instant::now() < deadline, "the document loads");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        let buffer = session.view.buffer();
        let text = searchable_text(&buffer);
        assert!(text.contains("[image: huge — too large"), "{text}");
        assert!(
            text.contains("$\\rule{100000em}{1em}$ ⚠ too large"),
            "{text}"
        );
        assert!((window.zoom.get().level() - 1.5).abs() < 1e-3);
        assert!((window.zoom.get().max() - 1.5).abs() < 1e-3);
        assert!(window.zoom_indicator.is_visible());
        assert_eq!(window.zoom_indicator.label().as_deref(), Some("150% (max)"));
        // Zooming in further is refused; back at 100% the indicator hides.
        window.change_zoom(Zoom::zoom_in);
        assert!((window.zoom.get().level() - 1.5).abs() < 1e-3);
        window.change_zoom(Zoom::reset);
        assert!(!window.zoom_indicator.is_visible());
        window.window.close();
        budget_checks(app);
    }

    /// Runs the main loop until `session` has every block on the page and
    /// no render outstanding.
    fn settle(session: &Session) {
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            while context.iteration(false) {}
            if session.progress.borrow().all_shown()
                && session.outstanding.get() == 0
                && !session.budget_pending.get()
                && session.rezoom.borrow().is_none()
            {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "the document settles");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Checks of the memory budget for graphics whose block is not on the
    /// page yet (part of [`gtk_helpers`]): one paragraph with twelve inline
    /// pictures, the budget lowered to fit four. The pictures beyond the
    /// budget are stored without their pixels, so the page never holds more
    /// than the budget, and they go on the page as spinners of their real
    /// size; those near the view are then drawn as room allows.
    fn waiting_budget_checks(app: &adw::Application) {
        let dir = tempfile::tempdir().expect("temporary directory");
        let mut markdown = String::from("Pictures:");
        for i in 0..12 {
            image::RgbaImage::from_pixel(20, 10, image::Rgba([0, 0, 200, 255]))
                .save(dir.path().join(format!("w{i}.png")))
                .expect("write picture");
            markdown += &format!(" ![w{i}](w{i}.png)");
        }
        let document = dir.path().join("doc.md");
        let mut blocks = md_viewer::render(&markdown);
        md_viewer::resolve_images(&mut blocks, &document);
        let window = DocWindow::new(app);
        let session = window.show_document(&document, blocks);
        let picture_bytes = 20 * 10 * 4;
        session.budget.set(4 * picture_bytes);
        session.start(RasterSettings::default());
        settle(&session);
        let slots = session.slots.borrow();
        let held: Vec<Held> = slots.iter().flatten().map(|slot| slot.held.get()).collect();
        assert_eq!(held.len(), 12);
        let drawn = held.iter().filter(|held| **held == Held::Drawn).count();
        assert!((1..=4).contains(&drawn), "{held:?}");
        assert!(session.held_bytes.get() <= session.budget.get());
        let waiting = slots
            .iter()
            .flatten()
            .find(|slot| slot.held.get() != Held::Drawn)
            .expect("a picture without pixels");
        assert!(waiting.texture.shows_spinner() || waiting.texture.message().is_some());
        assert_eq!(waiting.texture.intrinsic_width(), 20);
        assert_eq!(waiting.texture.intrinsic_height(), 10);
        assert!(session.waiting_bytes.borrow().is_empty(), "all on the page");
        drop(slots);
        window.window.close();
    }

    /// Checks of the memory budget on a real window (part of
    /// [`gtk_helpers`]), with the budget lowered to fit four pictures: a
    /// long document with many pictures loads completely while holding no
    /// more than the budget; pictures far from the view are dropped, keeping
    /// their size and showing a spinner; a request left over from an earlier
    /// rendering run for a far picture is dropped by a new run; scrolling to
    /// the end draws the pictures there again, and the ones at the top are
    /// dropped instead.
    fn budget_checks(app: &adw::Application) {
        waiting_budget_checks(app);
        let dir = tempfile::tempdir().expect("temporary directory");
        let mut markdown = String::new();
        for i in 0..12 {
            let path = dir.path().join(format!("p{i}.png"));
            image::RgbaImage::from_pixel(200, 100, image::Rgba([0, 0, 200, 255]))
                .save(&path)
                .expect("write picture");
            markdown += &format!("![p{i}](p{i}.png)\n\n");
            for line in 0..60 {
                markdown += &format!("Filler {i}.{line}\n\n");
            }
        }
        let document = dir.path().join("doc.md");
        let mut blocks = md_viewer::render(&markdown);
        md_viewer::resolve_images(&mut blocks, &document);
        let window = DocWindow::new(app);
        let session = window.show_document(&document, blocks);
        let picture_bytes = 200 * 100 * 4;
        session.budget.set(4 * picture_bytes);
        session.start(RasterSettings::default());
        settle(&session);
        // Render everything (as a search would) and settle again.
        session.render_to(usize::MAX);
        settle(&session);
        let count = |held: fn(Held) -> bool| {
            session
                .slots
                .borrow()
                .iter()
                .flatten()
                .filter(|slot| held(slot.held.get()))
                .count()
        };
        assert_eq!(count(|_| true), 12);
        assert!(session.held_bytes.get() <= session.budget.get());
        assert!(count(|held| held != Held::Drawn) >= 8);
        {
            let slots = session.slots.borrow();
            let first = slots[0].as_ref().expect("first picture");
            assert_eq!(first.held.get(), Held::Drawn);
            let last = slots[11].as_ref().expect("last picture");
            assert_ne!(last.held.get(), Held::Drawn);
            assert!(last.texture.shows_spinner());
            assert_eq!(last.bytes.get(), 0);
            assert_eq!(last.texture.intrinsic_width(), 200);
            assert_eq!(last.texture.intrinsic_height(), 100);
        }
        // A new rendering run forgets a request from the old one for a
        // picture far from the view: it is dropped, to be asked for again
        // once it is near.
        session.slots.borrow()[11]
            .as_ref()
            .expect("last picture")
            .held
            .set(Held::Requested(session.generation.get()));
        session.restart_run();
        assert_eq!(
            session.slots.borrow()[11]
                .as_ref()
                .expect("last")
                .held
                .get(),
            Held::Dropped
        );
        settle(&session);
        // Scroll to the last picture: it is drawn again, the first one
        // dropped, and the budget still holds.
        let offset = session.slots.borrow()[11].as_ref().expect("last").offset;
        let (top, _) = session
            .view
            .line_yrange(&session.view.buffer().iter_at_offset(offset));
        session.scrolled.vadjustment().set_value(f64::from(top));
        settle(&session);
        {
            let slots = session.slots.borrow();
            let last = slots[11].as_ref().expect("last picture");
            assert_eq!(last.held.get(), Held::Drawn);
            assert!(!last.texture.shows_spinner());
            assert_eq!(last.bytes.get(), picture_bytes);
            assert_ne!(slots[0].as_ref().expect("first").held.get(), Held::Drawn);
        }
        assert!(session.held_bytes.get() <= session.budget.get());
        // A zoom re-renders only what is drawn; dropped pictures keep their
        // spinner and are stretched with the page.
        session.zoom_to(1.5);
        settle(&session);
        {
            let slots = session.slots.borrow();
            let last = slots[11].as_ref().expect("last picture");
            assert_eq!(last.held.get(), Held::Drawn);
            assert_eq!(last.texture.intrinsic_width(), 300);
            let first = slots[0].as_ref().expect("first picture");
            assert!(first.texture.shows_spinner());
            assert_eq!(first.texture.intrinsic_width(), 300);
        }
        assert!(session.held_bytes.get() <= session.budget.get());
        window.window.close();
        shared_and_limited_checks(app);
    }

    /// Budget checks on a real window (part of [`gtk_helpers`]): one
    /// formula shown many times shares its pixels and counts (about) once;
    /// pictures near the view that alone exceed the budget show the
    /// document limit message in their place (keeping their size), and are
    /// drawn once there is room.
    fn shared_and_limited_checks(app: &adw::Application) {
        let markdown = "Same $x^2+y^2$ formula. ".repeat(50);
        let window = DocWindow::new(app);
        let session = window.show_document(Path::new("/doc/same.md"), md_viewer::render(&markdown));
        session.start(RasterSettings::default());
        settle(&session);
        let one = {
            let slots = session.slots.borrow();
            assert_eq!(slots.iter().flatten().count(), 50);
            slots
                .iter()
                .flatten()
                .map(|slot| slot.size.get())
                .max()
                .unwrap()
        };
        session.enforce_budget();
        assert!(session.held_bytes.get() > 0);
        assert_eq!(session.held_bytes.get(), one);
        window.window.close();

        let dir = tempfile::tempdir().expect("temporary directory");
        let mut markdown = String::new();
        for i in 0..3 {
            let path = dir.path().join(format!("p{i}.png"));
            image::RgbaImage::from_pixel(100, 50, image::Rgba([0, 120, 0, 255]))
                .save(&path)
                .expect("write picture");
            markdown += &format!("![p{i}](p{i}.png)\n\n");
        }
        let document = dir.path().join("doc.md");
        let mut blocks = md_viewer::render(&markdown);
        md_viewer::resolve_images(&mut blocks, &document);
        let window = DocWindow::new(app);
        let session = window.show_document(&document, blocks);
        let picture_bytes = 100 * 50 * 4;
        session.budget.set(picture_bytes);
        session.start(RasterSettings::default());
        settle(&session);
        let states = || {
            session
                .slots
                .borrow()
                .iter()
                .flatten()
                .map(|slot| slot.held.get())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            states().iter().filter(|held| **held == Held::Drawn).count(),
            1
        );
        assert_eq!(
            states()
                .iter()
                .filter(|held| **held == Held::Limited)
                .count(),
            2
        );
        for slot in session.slots.borrow().iter().flatten() {
            if slot.held.get() == Held::Limited {
                assert_eq!(
                    slot.texture.message().as_deref(),
                    Some(DOCUMENT_LIMIT_MESSAGE)
                );
                assert_eq!(slot.texture.intrinsic_width(), 100);
            }
        }
        assert!(session.held_bytes.get() <= picture_bytes);
        // With room for all three, the limited ones are drawn.
        session.budget.set(3 * picture_bytes);
        session.schedule_budget();
        settle(&session);
        assert!(
            states().iter().all(|held| *held == Held::Drawn),
            "{:?}",
            states()
        );
        assert!(session
            .slots
            .borrow()
            .iter()
            .flatten()
            .all(|slot| slot.texture.message().is_none()));
        window.window.close();
        limited_far_checks(app);
    }

    /// Graphics over the document limit are retried wherever they are
    /// (part of [`gtk_helpers`]): with the view scrolled far below them,
    /// they stay limited (and are not asked for again) while there is no
    /// room, and are drawn without scrolling back once there is.
    fn limited_far_checks(app: &adw::Application) {
        let dir = tempfile::tempdir().expect("temporary directory");
        let mut markdown = String::new();
        for i in 0..3 {
            let path = dir.path().join(format!("p{i}.png"));
            image::RgbaImage::from_pixel(100, 50, image::Rgba([120, 0, 0, 255]))
                .save(&path)
                .expect("write picture");
            markdown += &format!("![p{i}](p{i}.png)\n\n");
        }
        for line in 0..400 {
            markdown += &format!("Filler {line}\n\n");
        }
        let document = dir.path().join("doc.md");
        let mut blocks = md_viewer::render(&markdown);
        md_viewer::resolve_images(&mut blocks, &document);
        let window = DocWindow::new(app);
        let session = window.show_document(&document, blocks);
        let picture_bytes = 100 * 50 * 4;
        session.budget.set(picture_bytes);
        session.start(RasterSettings::default());
        settle(&session);
        session.render_to(usize::MAX);
        settle(&session);
        let states = || {
            session
                .slots
                .borrow()
                .iter()
                .flatten()
                .map(|slot| slot.held.get())
                .collect::<Vec<_>>()
        };
        let limited = |states: &[Held]| states.iter().filter(|h| **h == Held::Limited).count();
        assert_eq!(limited(&states()), 2, "{:?}", states());
        // Scroll to the end, far from the pictures.
        let end = session.view.buffer().end_iter();
        let (top, _) = session.view.line_yrange(&end);
        session.scrolled.vadjustment().set_value(f64::from(top));
        settle(&session);
        let offset = session.slots.borrow()[0].as_ref().expect("first").offset;
        assert!(session.distance_from_view(offset) > 0.0);
        // No room: still limited, not asked for again.
        session.schedule_budget();
        settle(&session);
        assert_eq!(limited(&states()), 2, "{:?}", states());
        // Room for all three: drawn where they are.
        session.budget.set(3 * picture_bytes);
        session.schedule_budget();
        settle(&session);
        assert!(
            states().iter().all(|held| *held == Held::Drawn),
            "{:?}",
            states()
        );
        assert!(session.distance_from_view(offset) > 0.0);
        window.window.close();
        rescale_checks(app);
    }

    /// Moving to a monitor with another scale (part of [`gtk_helpers`];
    /// `Session::rescale` is called directly, as headless X has one
    /// monitor): graphics keep their logical size while their device pixels
    /// follow the new, possibly fractional, scale (a raster image keeps its
    /// file's pixels); the same values again change nothing; a zoom limit
    /// that drops below the current zoom stops zooming in without zooming
    /// the window out, until the user zooms.
    fn rescale_checks(app: &adw::Application) {
        let dir = tempfile::tempdir().expect("temporary directory");
        std::fs::write(
            dir.path().join("v.svg"),
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"50\">\
             <rect width=\"100\" height=\"50\" fill=\"teal\"/></svg>",
        )
        .expect("write SVG");
        image::RgbaImage::from_pixel(100, 50, image::Rgba([9, 9, 9, 255]))
            .save(dir.path().join("r.png"))
            .expect("write picture");
        let document = dir.path().join("doc.md");
        let mut blocks = md_viewer::render("Formula $x^2$ here.\n\n![v](v.svg)\n\n![r](r.png)\n");
        md_viewer::resolve_images(&mut blocks, &document);
        let window = DocWindow::new(app);
        let session = window.show_document(&document, blocks);
        session.start(RasterSettings::default());
        settle(&session);
        let sizes = || {
            session
                .slots
                .borrow()
                .iter()
                .flatten()
                .map(|slot| {
                    (
                        slot.texture.intrinsic_width(),
                        slot.texture.intrinsic_height(),
                        slot.size.get(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let before = sizes();
        assert_eq!(before.len(), 3);
        assert_eq!(before[1], (100, 50, 100 * 50 * 4));
        assert_eq!(before[2], (100, 50, 100 * 50 * 4));
        let same_logical = |now: &[(i32, i32, usize)]| {
            for (old, new) in before.iter().zip(now) {
                assert!(old.0.abs_diff(new.0) <= 1, "{before:?} {now:?}");
                assert!(old.1.abs_diff(new.1) <= 1, "{before:?} {now:?}");
            }
        };
        let max_px = graphics::FALLBACK_MAX_PX;
        assert!(session.rescale(2.0, max_px, true));
        settle(&session);
        let double = sizes();
        same_logical(&double);
        assert_eq!(double[1].2, 200 * 100 * 4);
        assert_eq!(double[2].2, 100 * 50 * 4);
        assert!(double[0].2 > 3 * before[0].2);
        // Fractional: 1.5 times the pixels on each side, not 2.
        assert!(session.rescale(1.5, max_px, true));
        settle(&session);
        let fractional = sizes();
        same_logical(&fractional);
        assert_eq!(fractional[1].2, 150 * 75 * 4);
        assert_eq!(fractional[2].2, 100 * 50 * 4);
        assert!(fractional[0].2 < double[0].2);
        assert!(!session.rescale(1.5, max_px, true));
        assert_eq!(session.settings.get().scale, 1.5);
        // At 200% on a monitor whose limit allows only 150% for the
        // pictures, the window keeps its zoom; zooming in is refused.
        window.change_zoom(|zoom| zoom.set(2.0));
        settle(&session);
        assert!(session.rescale(2.0, [300, 1_000_000], true));
        settle(&session);
        assert!((session.zoom_limit.get() - 1.5).abs() < 1e-3);
        assert!((window.zoom.get().level() - 2.0).abs() < 1e-3);
        assert!((window.zoom.get().max() - 2.0).abs() < 1e-3);
        assert_eq!(window.zoom_indicator.label().as_deref(), Some("200% (max)"));
        window.change_zoom(Zoom::zoom_in);
        assert!((window.zoom.get().level() - 2.0).abs() < 1e-3);
        // The user zooming out ends that: limits apply as usual again.
        window.change_zoom(Zoom::zoom_out);
        assert!(!session.keep_zoom.get());
        assert!((window.zoom.get().level() - 1.75).abs() < 1e-3);
        settle(&session);
        // A monitor that allows more raises the limit again.
        assert!(session.rescale(1.0, max_px, true));
        settle(&session);
        assert!(session.zoom_limit.get() > 2.0);
        // Without `keep` (the window finding its first monitor), a lower
        // limit zooms out as usual.
        assert!(session.rescale(1.0, [150, 1_000_000], false));
        settle(&session);
        assert!((window.zoom.get().level() - 1.5).abs() < 1e-3);
        // Following the real (headless) monitor: its scale and size limit
        // are taken, and the window is then known to be on a monitor.
        window.follows_monitor.set(true);
        window.follow_monitor();
        settle(&session);
        assert!(window.on_monitor.get());
        assert_eq!(session.settings.get().max_px, screen_max_px(&session.view));
        assert_eq!(session.settings.get().scale, screen_scale(&session.view));
        window.window.close();
        leak_checks(app);
    }

    /// Nothing of a closed window outlives it (part of [`gtk_helpers`]): a
    /// clickable label (a table cell with a link) is freed once dropped,
    /// its controllers not keeping it alive; and a closed window's zoom CSS
    /// no longer applies to anything.
    fn leak_checks(app: &adw::Application) {
        let blocks = md_viewer::render("| [link](other.md) |\n|---|\n| x |\n");
        let window = DocWindow::new(app);
        let session = window.show_document(Path::new("/doc/leak.md"), blocks.clone());
        let Block::Table(table) = &blocks[0] else {
            panic!("expected a table");
        };
        let content = label_text(&table.header[0]);
        assert!(!content.links.is_empty());
        let label = gtk4::Label::new(Some(&content.text));
        session.make_label_clickable(&label, &content);
        let weak = label.downgrade();
        drop(label);
        assert!(weak.upgrade().is_none(), "a clickable label is freed");

        // A label carrying the window's zoom class is zoomed while the
        // window is open, and not once it is closed.
        window.change_zoom(|zoom| zoom.set(2.0));
        let probe_window = gtk4::Window::new();
        let probe = gtk4::Label::new(Some("probe"));
        probe.add_css_class(&window.zoom_class);
        probe_window.set_child(Some(&probe));
        probe_window.present();
        let context = glib::MainContext::default();
        while context.iteration(false) {}
        let size = |label: &gtk4::Label| {
            label
                .pango_context()
                .font_description()
                .map_or(0, |font| font.size())
        };
        let zoomed = size(&probe);
        let expected = (f64::from(window.base_px) * 2.0 * f64::from(pango::SCALE)) as i32;
        assert!(
            (zoomed - expected).abs() <= pango::SCALE,
            "{zoomed} {expected}"
        );
        window.window.close();
        while context.iteration(false) {}
        let fresh = gtk4::Label::new(Some("fresh"));
        fresh.add_css_class(&window.zoom_class);
        probe_window.set_child(Some(&fresh));
        while context.iteration(false) {}
        assert!(size(&fresh) < zoomed * 3 / 4, "{} {zoomed}", size(&fresh));
        probe_window.close();
        release_checks(app);
    }

    /// The spot held after a zoom is let go of on any scrolling input
    /// (part of [`gtk_helpers`]; the controllers' signals are emitted, as
    /// the tests cannot press keys): a scrolling key, a press on the
    /// scrollbar and a touch drag release it; another key does not.
    fn release_checks(app: &adw::Application) {
        use glib::translate::IntoGlib;
        let window = DocWindow::new(app);
        let session =
            window.show_document(Path::new("/doc/r.md"), md_viewer::render("Some text.\n"));
        session.start(RasterSettings::default());
        settle(&session);
        let find = |widget: &gtk4::Widget| -> Vec<gtk4::EventController> {
            let controllers = widget.observe_controllers();
            (0..controllers.n_items())
                .filter_map(|at| controllers.item(at).and_downcast::<gtk4::EventController>())
                .filter(|controller| controller.name().as_deref() == Some(RELEASE_CONTROLLER))
                .collect()
        };
        let on_view = find(session.scrolled.upcast_ref());
        let keys = on_view
            .iter()
            .find_map(|c| c.clone().downcast::<gtk4::EventControllerKey>().ok())
            .expect("key controller");
        let touch = on_view
            .iter()
            .find_map(|c| c.clone().downcast::<gtk4::GestureDrag>().ok())
            .expect("touch controller");
        assert!(touch.is_touch_only());
        let bar = find(&session.scrolled.vscrollbar())
            .into_iter()
            .find_map(|c| c.downcast::<gtk4::GestureClick>().ok())
            .expect("scrollbar controller");
        let press = |key: gdk::Key| {
            keys.emit_by_name::<bool>(
                "key-pressed",
                &[&key.into_glib(), &0u32, &gdk::ModifierType::empty()],
            )
        };
        session.hold_anchor();
        assert!(!press(gdk::Key::n));
        assert!(session.anchor.borrow().is_some(), "another key keeps it");
        assert!(!press(gdk::Key::Page_Down));
        assert!(session.anchor.borrow().is_none(), "a scrolling key");
        session.hold_anchor();
        bar.emit_by_name::<()>("pressed", &[&1i32, &0.0f64, &0.0f64]);
        assert!(session.anchor.borrow().is_none(), "the scrollbar");
        session.hold_anchor();
        touch.emit_by_name::<()>("drag-begin", &[&0.0f64, &0.0f64]);
        assert!(session.anchor.borrow().is_none(), "a touch drag");
        window.window.close();
        key_routing_checks(app);
    }

    /// The window's find shortcuts leave keys to dialogs and popovers (part
    /// of [`gtk_helpers`]): with a dialog shown, Escape, `n` and `/` are
    /// passed on and the find bar is left alone; once it is closed `/`
    /// opens the find bar again; with the focus in a popover, Escape is
    /// passed on. Also: a heading is found by its GitHub-style anchor.
    fn key_routing_checks(app: &adw::Application) {
        let window = DocWindow::new(app);
        let session = window.show_document(
            Path::new("/doc/keys.md"),
            md_viewer::render("# Install - Linux\n\nText.\n"),
        );
        session.start(RasterSettings::default());
        settle(&session);
        let context = glib::MainContext::default();
        let none = gdk::ModifierType::empty();
        let passed = |key| window.handle_key(key, none) == glib::Propagation::Proceed;

        show_error(&window.window, "a test error");
        while context.iteration(false) {}
        assert!(window.window.visible_dialog().is_some());
        for key in [gdk::Key::Escape, gdk::Key::n, gdk::Key::N, gdk::Key::slash] {
            assert!(passed(key), "{key:?}");
        }
        assert!(!window.search_bar.is_search_mode());
        window
            .window
            .visible_dialog()
            .expect("the dialog")
            .force_close();
        while context.iteration(false) {}
        assert!(window.window.visible_dialog().is_none());
        assert!(!passed(gdk::Key::slash));
        assert!(window.search_bar.is_search_mode());
        window.focus_view();
        while context.iteration(false) {}
        assert!(!passed(gdk::Key::Escape));
        assert!(!window.search_bar.is_search_mode());

        let popover = window
            .search_mode_button
            .popover()
            .expect("the search mode popover");
        window.search_bar.set_search_mode(true);
        while context.iteration(false) {}
        popover.popup();
        while context.iteration(false) {}
        let focus_in_popover = gtk4::prelude::RootExt::focus(&window.window).is_some_and(|f| {
            f.is::<gtk4::Popover>() || f.ancestor(gtk4::Popover::static_type()).is_some()
        });
        if !focus_in_popover {
            // Headless X may not move the focus; put it there.
            popover.child().expect("popover content").grab_focus();
            while context.iteration(false) {}
        }
        assert!(window.keys_belong_elsewhere());
        assert!(passed(gdk::Key::Escape));
        assert!(window.search_bar.is_search_mode());
        popover.popdown();
        while context.iteration(false) {}

        // Both spellings of the heading's anchor are found on the page.
        let anchors = session.anchors.borrow();
        assert!(anchors.lookup("install--linux").is_some());
        assert_eq!(
            anchors.lookup("install---linux"),
            anchors.lookup("install--linux")
        );
        drop(anchors);
        session.click_link("#install---linux");
        assert!(session.pending_anchor.borrow().is_none());
        window.window.close();
        table_fit_checks(app);
        picture_link_checks(app);
        context_menu_checks(app);
    }

    /// The text on `session`'s clipboard, if any (a local clipboard hands its
    /// content over at once).
    fn clipboard_text(session: &Session) -> Option<String> {
        let content = session.view.clipboard().content()?;
        content
            .value(String::static_type())
            .ok()
            .and_then(|value| value.get::<String>().ok())
    }

    /// The point in `session`'s scroller (what the right-click handler
    /// works in) at `x, y` in `widget`'s own coordinates.
    fn in_scroller(
        session: &Session,
        widget: &impl IsA<gtk4::Widget>,
        x: f64,
        y: f64,
    ) -> (f64, f64) {
        let point = widget
            .compute_point(
                &session.scrolled,
                &gtk4::graphene::Point::new(x as f32, y as f32),
            )
            .expect("widgets in one window");
        (f64::from(point.x()), f64::from(point.y()))
    }

    /// The right-click menu on a real window (part of [`gtk_helpers`]; real
    /// button events cannot be made, so the pieces the handler is made of
    /// are driven: the capture-phase controller, classifying the widget
    /// under the pointer, the menu model and actions, and what each action
    /// does). Select All in a cell or code block selects only that cell's
    /// or block's content, and Copy, Copy Code, Copy Image and Copy Link
    /// put the right thing on the clipboard.
    fn context_menu_checks(app: &adw::Application) {
        let dir = tempfile::tempdir().expect("temporary directory");
        image::RgbaImage::from_pixel(20, 10, image::Rgba([0, 0, 200, 255]))
            .save(dir.path().join("p.png"))
            .expect("write picture");
        let document = dir.path().join("doc.md");
        let markdown = "Text with a [link](other.md) and ![inline](p.png) here.\n\n\
                        | plain | mixed |\n|---|---|\n\
                        | [lnk](other.md) text | $x$ and text |\n\
                        | second | third |\n\n\
                        ```rust\nfn main() {}\n```\n\n\
                        ![pic](p.png)\n\n\
                        [![linked](p.png)](other.md)\n\n\
                        [jump](#head)\n\n# Head\n";
        let mut blocks = md_viewer::render(markdown);
        md_viewer::resolve_images(&mut blocks, &document);
        let window = DocWindow::new(app);
        let session = window.show_document(&document, blocks);
        session.start(RasterSettings::default());
        settle(&session);
        let windows = app.windows().len();
        let widgets = descendants(session.view.upcast_ref());
        let by_class = |class: &str| -> Vec<gtk4::Widget> {
            widgets
                .iter()
                .filter(|widget| widget.has_css_class(class))
                .cloned()
                .collect()
        };
        let menu_for = |widget: &gtk4::Widget, x: f64, y: f64| -> MenuTarget {
            let (x, y) = in_scroller(&session, widget, x, y);
            session
                .menu_target(widget, x, y)
                .expect("a target under the pointer")
        };

        // The handler is one capture-phase controller on the scroller, and
        // a scrollbar (or anything outside the document) has no menu.
        let handler = controller::<gtk4::EventControllerLegacy>(session.scrolled.upcast_ref());
        assert_eq!(handler.propagation_phase(), gtk4::PropagationPhase::Capture);
        let scrollbar = descendants(session.scrolled.upcast_ref())
            .into_iter()
            .find(|widget| widget.is::<gtk4::Scrollbar>())
            .expect("the scroller's scrollbar");
        assert!(session.menu_target(&scrollbar, 1.0, 1.0).is_none());
        assert!(!session.show_context_menu(-50.0, -50.0));

        // Text: a link is found at its position and not elsewhere, and an
        // inline picture likewise.
        let buffer = session.view.buffer();
        let text = searchable_text(&buffer);
        let at = |needle: &str| -> (f64, f64) {
            let byte = text.find(needle).expect("the text is on the page");
            let offset = text[..byte].chars().count() as i32;
            let iter = buffer.iter_at_offset(offset);
            let area = session.view.iter_location(&iter);
            let (x, y) = session.view.buffer_to_window_coords(
                gtk4::TextWindowType::Widget,
                area.x() + area.width() / 2,
                area.y() + area.height() / 2,
            );
            in_scroller(&session, &session.view, f64::from(x), f64::from(y))
        };
        let view_widget: gtk4::Widget = session.view.clone().upcast();
        let (x, y) = at("link");
        let target = session.menu_target(&view_widget, x, y).expect("text");
        assert_eq!(target.context.surface, menu::Surface::Text);
        assert_eq!(
            target.link,
            Some(("other.md".to_string(), "link".to_string()))
        );
        assert!(!target.context.selection && target.context.image.is_none());
        assert_eq!(
            menu::items(&target.context),
            [Item::Copy, Item::SelectAll, Item::OpenLink, Item::CopyLink]
        );
        let (x, y) = at("Text with");
        let plain = session.menu_target(&view_widget, x, y).expect("text");
        assert!(plain.link.is_none() && !plain.context.link);
        let (x, y) = at("\u{fffc}");
        let inline = session.menu_target(&view_widget, x, y).expect("text");
        assert_eq!(inline.context.image, Some(true));
        assert!(menu::items(&inline.context).contains(&Item::CopyImage));
        let MenuKind::Text { texture } = &inline.kind else {
            panic!("text target");
        };
        assert!(texture.is_some());

        // The menu model and its actions: one of each per item, Copy
        // disabled without a selection, and the popover is parented to the
        // scroller and removed when it closes.
        let shared = Rc::new(target);
        let (model, actions) = session.context_menu(&shared);
        assert_eq!(model.n_items() as usize, menu::items(&shared.context).len());
        for item in menu::items(&shared.context) {
            assert_eq!(actions.has_action(item.action()), true, "{item:?}");
        }
        assert!(!actions.is_action_enabled("copy"));
        assert!(actions.is_action_enabled("select-all"));
        let popover = session.popup_menu(
            MenuTarget {
                context: shared.context,
                kind: MenuKind::Text { texture: None },
                link: shared.link.clone(),
            },
            10.0,
            10.0,
        );
        assert_eq!(
            popover.parent().as_ref(),
            Some(session.scrolled.upcast_ref())
        );
        popover.popdown();
        let context = glib::MainContext::default();
        while context.iteration(false) {}
        assert!(popover.parent().is_none(), "removed when closed");

        // Copy Link puts the destination as written on the clipboard;
        // Copy Image the picture; Select All on text selects the buffer and
        // Copy then copies it.
        session.run_menu_item(Item::CopyLink, &shared);
        assert_eq!(clipboard_text(&session).as_deref(), Some("other.md"));
        session.run_menu_item(Item::CopyImage, &inline);
        let content = session.view.clipboard().content().expect("an image");
        assert!(content.value(gdk::Texture::static_type()).is_ok());
        session.run_menu_item(Item::SelectAll, &shared);
        assert!(buffer.has_selection());

        // A plain cell: its single label, with its link. Select All selects
        // that label's text, deselects the text view, and nothing in any
        // other cell; Copy copies the selection.
        let cells = by_class("md-cell");
        assert_eq!(cells.len(), 6);
        let label_of = |cell: &gtk4::Widget| labels_below(cell).into_iter().next().expect("label");
        let plain_cell = &cells[2];
        let plain_label = label_of(plain_cell);
        assert_eq!(plain_label.text(), "lnk text");
        let cell = menu_for(plain_cell, 5.0, 5.0);
        assert_eq!(cell.context.surface, menu::Surface::Cell);
        assert!(!cell.context.selection);
        let (px, py) = (2.0, f64::from(plain_label.layout().pixel_size().1) / 2.0);
        let over_link = {
            let (x, y) = in_scroller(&session, &plain_label, px, py);
            session
                .menu_target(plain_label.upcast_ref(), x, y)
                .expect("a cell")
        };
        assert_eq!(
            over_link.link,
            Some(("other.md".to_string(), "lnk".to_string()))
        );
        assert!(over_link.context.link);
        session.run_menu_item(Item::SelectAll, &over_link);
        assert_eq!(plain_label.selection_bounds(), Some((0, 8)));
        assert!(!buffer.has_selection(), "the text view's selection is gone");
        for other in cells.iter().filter(|other| *other != plain_cell) {
            for label in labels_below(other) {
                assert!(label.selection_bounds().is_none());
            }
        }
        assert!(menu_for(plain_cell, 5.0, 5.0).context.selection);
        session.run_menu_item(Item::Copy, &over_link);
        assert_eq!(clipboard_text(&session).as_deref(), Some("lnk text"));

        // A cell with a formula is several widgets: Select All marks the
        // cell, deselects the plain cell, and Copy takes the cell's text.
        let rich = cells[3].clone();
        assert!(rich.has_css_class(RICH_CELL_CLASS));
        let rich_target = menu_for(&rich, 2.0, 2.0);
        assert!(!rich_target.context.selection);
        session.run_menu_item(Item::SelectAll, &rich_target);
        assert!(session.cell_marked(&rich));
        assert!(rich.has_css_class(CELL_SELECTED_CLASS));
        assert!(plain_label.selection_bounds().is_none());
        assert!(menu_for(&rich, 2.0, 2.0).context.selection);
        session.run_menu_item(Item::Copy, &rich_target);
        assert_eq!(clipboard_text(&session).as_deref(), Some(" and text"));
        // A press anywhere in the document ends it, and so does selecting
        // another cell.
        controller::<gtk4::GestureClick>(session.scrolled.upcast_ref())
            .emit_by_name::<()>("pressed", &[&1i32, &1.0f64, &1.0f64]);
        assert!(!session.cell_marked(&rich));
        assert!(!rich.has_css_class(CELL_SELECTED_CLASS));
        session.run_menu_item(Item::SelectAll, &rich_target);
        session.run_menu_item(Item::SelectAll, &over_link);
        assert!(!rich.has_css_class(CELL_SELECTED_CLASS));
        assert_eq!(plain_label.selection_bounds(), Some((0, 8)));

        // A code card: Select All selects only its code; Copy Code copies
        // all of it exactly, with no selection needed.
        let card = by_class("md-code").remove(0);
        let code = menu_for(&card, 5.0, 5.0);
        assert_eq!(code.context.surface, menu::Surface::Code);
        assert_eq!(
            menu::items(&code.context),
            [Item::Copy, Item::SelectAll, Item::CopyCode]
        );
        session.run_menu_item(Item::SelectAll, &code);
        let MenuKind::Code { label, .. } = &code.kind else {
            panic!("code target");
        };
        assert_eq!(label.selection_bounds(), Some((0, 12)));
        assert!(plain_label.selection_bounds().is_none());
        session.run_menu_item(Item::Copy, &code);
        assert_eq!(clipboard_text(&session).as_deref(), Some("fn main() {}"));
        session.view.clipboard().set_text("other");
        session.run_menu_item(Item::CopyCode, &code);
        assert_eq!(clipboard_text(&session).as_deref(), Some("fn main() {}"));

        // Pictures: Copy Image with the pixels, and Open Link only on the
        // one that is a link's content.
        let pictures = by_class("md-image");
        assert_eq!(pictures.len(), 2);
        let plain_picture = menu_for(&pictures[0], 2.0, 2.0);
        assert_eq!(plain_picture.context.surface, menu::Surface::Picture);
        assert_eq!(menu::items(&plain_picture.context), [Item::CopyImage]);
        let linked_picture = menu_for(&pictures[1], 2.0, 2.0);
        assert_eq!(
            menu::items(&linked_picture.context),
            [Item::CopyImage, Item::OpenLink, Item::CopyLink]
        );
        assert_eq!(
            linked_picture.link,
            Some(("other.md".to_string(), "linked".to_string()))
        );
        session.view.clipboard().set_text("other");
        session.run_menu_item(Item::CopyImage, &plain_picture);
        let content = session.view.clipboard().content().expect("an image");
        assert!(content.value(gdk::Texture::static_type()).is_ok());
        session.run_menu_item(Item::CopyLink, &linked_picture);
        assert_eq!(clipboard_text(&session).as_deref(), Some("other.md"));
        assert_eq!(app.windows().len(), windows, "nothing was opened");

        // Items do nothing where they do not apply (a picture has no text,
        // a cell no picture), and nothing panics.
        session.view.clipboard().set_text("kept");
        for item in [Item::Copy, Item::SelectAll] {
            session.run_menu_item(item, &plain_picture);
        }
        for item in [Item::CopyImage, Item::OpenLink, Item::CopyLink] {
            session.run_menu_item(item, &cell);
            session.run_menu_item(item, &code);
        }
        assert_eq!(clipboard_text(&session).as_deref(), Some("kept"));

        // Items run through the popover's action group, as a click on the
        // menu does: Open Link on a same-document anchor opens nothing.
        let (x, y) = at("jump");
        let anchor = Rc::new(session.menu_target(&view_widget, x, y).expect("text"));
        assert_eq!(
            anchor.link.as_ref().map(|link| link.0.as_str()),
            Some("#head")
        );
        let (_, actions) = session.context_menu(&anchor);
        actions.activate_action("open-link", None);
        actions.activate_action("copy-link", None);
        assert_eq!(clipboard_text(&session).as_deref(), Some("#head"));
        actions.activate_action("select-all", None);
        assert!(buffer.has_selection());
        let selected = session.menu_target(&view_widget, x, y).expect("text");
        assert!(selected.context.selection);
        session.view.clipboard().set_text("kept");
        session.run_menu_item(Item::Copy, &selected);
        let formats = session.view.clipboard().formats();
        assert!(formats.contains_type(String::static_type()), "{formats:?}");
        assert_ne!(clipboard_text(&session).as_deref(), Some("kept"));
        // Selecting a label afterwards drops the text view's selection.
        session.run_menu_item(Item::SelectAll, &code);
        assert!(!buffer.has_selection());
        assert_eq!(app.windows().len(), windows, "nothing was opened");

        // The whole path from a position to a popover: over the document it
        // shows a menu (and says so, for the handler to stop the event);
        // the popover is removed once it closes.
        let (x, y) = in_scroller(&session, &session.view, 30.0, 15.0);
        assert!(session.show_context_menu(x, y));
        while context.iteration(false) {}
        let popover = descendants(session.scrolled.upcast_ref())
            .into_iter()
            .find_map(|widget| widget.downcast::<gtk4::PopoverMenu>().ok());
        if let Some(popover) = popover {
            popover.popdown();
        }
        while context.iteration(false) {}
        window.window.close();
    }

    /// Tables follow the view width (part of [`gtk_helpers`]): a table with
    /// a long cell takes more width, and so loses height, as the view gets
    /// wider, never more than the width where the height stops falling, and
    /// shrinks with the view; a small table stays at its natural width; a
    /// table with an unbreakable word is wider than the view and scrolls.
    /// Each text cell's label fills its whole cell, so a drag starting
    /// anywhere in the cell selects its text.
    fn table_fit_checks(app: &adw::Application) {
        let long = "word ".repeat(120);
        let markdown = format!(
            "| a | b |\n|---|---|\n| x | {long} |\n\n\
             | s |\n|---|\n| small |\n\n\
             | u |\n|---|\n| {} |\n",
            "u".repeat(400)
        );
        let window = DocWindow::new(app);
        let session = window.show_document(Path::new("/doc/t.md"), md_viewer::render(&markdown));
        session.start(RasterSettings::default());
        settle(&session);
        let tables: Vec<gtk4::ScrolledWindow> = session
            .resizable
            .tables
            .borrow()
            .iter()
            .map(|(scroller, _)| scroller.clone())
            .collect();
        assert_eq!(tables.len(), 3);
        let size_at = |view: i32, at: usize| {
            session.resizable.update(view);
            tables[at].size_request()
        };
        let (wide, wide_height) = size_at(1400, 0);
        let (middle, middle_height) = size_at(700, 0);
        let (narrow, narrow_height) = size_at(400, 0);
        assert!(wide > middle && middle > narrow, "{wide} {middle} {narrow}");
        assert!(
            wide_height < middle_height && middle_height < narrow_height,
            "{wide_height} {middle_height} {narrow_height}"
        );
        assert!(narrow <= layout::available_width(400));
        assert!(middle <= layout::available_width(700));
        // The same width again changes nothing, and widening again undoes
        // the narrowing.
        assert_eq!(size_at(400, 0), (narrow, narrow_height));
        assert_eq!(size_at(1400, 0), (wide, wide_height));
        // A wider view gives no more width than saves height: far wider
        // than a table needs is the same as the width where it stops.
        assert_eq!(size_at(6000, 0).1, size_at(5000, 0).1);
        assert_eq!(size_at(6000, 0).0, size_at(5000, 0).0);
        // A small table keeps its natural width however wide the view.
        let small = size_at(1400, 1);
        assert_eq!(size_at(6000, 1), small);
        assert!(small.0 < 200, "{small:?}");
        // An unbreakable word: the scroller is capped at the view, and the
        // table scrolls inside it.
        let (unbreakable, _) = size_at(500, 2);
        assert_eq!(unbreakable, layout::available_width(500));

        // Every text cell's label fills its cell.
        let labels = descendants(tables[0].upcast_ref())
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk4::Label>().ok())
            .collect::<Vec<_>>();
        assert!(!labels.is_empty());
        for label in labels {
            assert_eq!(label.halign(), gtk4::Align::Fill);
            assert_eq!(label.valign(), gtk4::Align::Fill);
            let frame = label.parent().expect("the cell");
            assert!(frame.has_css_class("md-cell-text"));
        }
        window.window.close();
    }

    /// Every widget below `widget`, depth first.
    fn descendants(widget: &gtk4::Widget) -> Vec<gtk4::Widget> {
        let mut found = Vec::new();
        let mut child = widget.first_child();
        while let Some(current) = child {
            found.push(current.clone());
            found.extend(descendants(&current));
            child = current.next_sibling();
        }
        found
    }

    /// The first controller of type `T` on `widget`.
    fn controller<T: IsA<gtk4::EventController> + IsA<glib::Object>>(widget: &gtk4::Widget) -> T {
        let controllers = widget.observe_controllers();
        (0..controllers.n_items())
            .find_map(|at| controllers.item(at).and_downcast::<T>())
            .expect("the controller")
    }

    /// Links, images and searching on a real window (part of
    /// [`gtk_helpers`]; controller signals are emitted, as the tests cannot
    /// click): a linked picture, standalone or in a table cell, gets a
    /// pointer cursor and the link's tooltip, and a release that is not a
    /// primary-button click opens nothing; a remote image is shown as a
    /// placeholder saying why; moving over a link in a table cell shows the
    /// pointer cursor, which goes away off the link; an invalid regular
    /// expression is reported as a search error with no matches.
    fn picture_link_checks(app: &adw::Application) {
        let dir = tempfile::tempdir().expect("temporary directory");
        image::RgbaImage::from_pixel(20, 10, image::Rgba([0, 0, 0, 255]))
            .save(dir.path().join("p.png"))
            .expect("write picture");
        let document = dir.path().join("doc.md");
        let markdown = "[![pic](p.png)](other.md)\n\n\
                        | cell | text |\n|---|---|\n\
                        | [![cell](p.png)](other.md) | [link](other.md) and more |\n\n\
                        ![remote](https://example.com/x.png)\n";
        let mut blocks = md_viewer::render(markdown);
        md_viewer::resolve_images(&mut blocks, &document);
        let window = DocWindow::new(app);
        let session = window.show_document(&document, blocks);
        session.start(RasterSettings::default());
        settle(&session);
        let windows = app.windows().len();
        let widgets = descendants(session.view.upcast_ref());
        let cards: Vec<&gtk4::Widget> = widgets
            .iter()
            .filter(|widget| widget.has_css_class("md-image"))
            .collect();
        assert_eq!(cards.len(), 2, "a standalone and a cell picture");
        for card in cards {
            assert!(card.has_tooltip());
            let tooltip = session.link_tooltip("other.md", card);
            assert!(tooltip.starts_with("Open in MD Viewer: "), "{tooltip}");
            let cursor = card.cursor().and_then(|cursor| cursor.name());
            assert_eq!(cursor.as_deref(), Some("pointer"));
            controller::<gtk4::GestureClick>(card)
                .emit_by_name::<()>("released", &[&1i32, &1.0f64, &1.0f64]);
        }
        let text = searchable_text(&session.view.buffer());
        assert!(
            text.contains(&format!(
                "[image: remote — {}]",
                md_viewer::NETWORK_UNSUPPORTED
            )),
            "{text}"
        );

        let label = widgets
            .iter()
            .filter_map(|widget| widget.clone().downcast::<gtk4::Label>().ok())
            .find(|label| label.text().starts_with("link and more"))
            .expect("the cell label with a link");
        let (_, height) = label.layout().pixel_size();
        let y = f64::from(height) / 2.0;
        let motion = controller::<gtk4::EventControllerMotion>(label.upcast_ref());
        let cursor = || label.cursor().and_then(|cursor| cursor.name());
        motion.emit_by_name::<()>("motion", &[&0.5f64, &y]);
        assert_eq!(cursor().as_deref(), Some("pointer"));
        let (width, _) = label.layout().pixel_size();
        motion.emit_by_name::<()>("motion", &[&(f64::from(width) - 0.5), &y]);
        assert_eq!(cursor(), None);
        // The click is watched by a capture-phase legacy controller (a
        // selectable label's own gesture claims every press and would
        // cancel a gesture of ours).
        let watcher = controller::<gtk4::EventControllerLegacy>(label.upcast_ref());
        assert_eq!(watcher.propagation_phase(), gtk4::PropagationPhase::Capture);
        // What a press and release decide (the events themselves are
        // checked by hand, see BUGS.md): the same link with nothing
        // selected opens; a selection, another place or a press off the
        // link does not.
        let cell_links = vec![LabelLink {
            range: 0..4,
            dest: "x.md".to_string(),
        }];
        let on_link = Some(("x.md".to_string(), "link".to_string()));
        let (width, _) = label.layout().pixel_size();
        let off = f64::from(width) - 0.5;
        label.select_region(0, 0);
        assert_eq!(
            label_click_target(&label, &cell_links, on_link.clone(), 0.5, y),
            on_link
        );
        assert_eq!(
            label_click_target(&label, &cell_links, on_link.clone(), off, y),
            None
        );
        assert_eq!(label_click_target(&label, &cell_links, None, 0.5, y), None);
        label.select_region(0, 2);
        assert_eq!(
            label_click_target(&label, &cell_links, on_link.clone(), 0.5, y),
            None
        );
        // Pressed on one link and released on another is not a click on
        // either (the second link covers "and", bytes 5..8).
        let two_links = vec![
            LabelLink {
                range: 0..4,
                dest: "x.md".to_string(),
            },
            LabelLink {
                range: 5..8,
                dest: "y.md".to_string(),
            },
        ];
        label.select_region(0, 0);
        let (offset_x, _) = label.layout_offsets();
        let second = f64::from(label.layout().index_to_pos(6).x()) / f64::from(pango::SCALE)
            + f64::from(offset_x)
            + 1.0;
        assert_eq!(
            label_click_target(&label, &two_links, on_link.clone(), second, y)
                .map(|(dest, _)| dest),
            None
        );
        assert_eq!(
            label_click_target(
                &label,
                &two_links,
                Some(("y.md".to_string(), "and".to_string())),
                second,
                y
            )
            .map(|(dest, _)| dest)
            .as_deref(),
            Some("y.md")
        );
        label.select_region(0, 0);
        while glib::MainContext::default().iteration(false) {}
        assert_eq!(app.windows().len(), windows, "nothing was opened");

        let summary = session.search("(", SearchMode::Regex);
        assert!(summary.error);
        assert_eq!(summary.total, 0);
        window.window.close();
        open_fragment_checks(app);
    }

    /// Opening a document at a fragment (as following `other.md#heading`
    /// does) shows it and goes to that heading once it is on the page (part
    /// of [`gtk_helpers`]).
    fn open_fragment_checks(app: &adw::Application) {
        let dir = tempfile::tempdir().expect("temporary directory");
        let mut markdown = String::from("# Top\n\n");
        for i in 0..300 {
            markdown += &format!("Paragraph {i}.\n\n");
        }
        markdown += "## Far away\n\nThe end.\n";
        let path = dir.path().join("far.md");
        std::fs::write(&path, markdown).expect("write document");
        let window = DocWindow::new(app);
        open_file_to(
            &window,
            path.clone(),
            Origin::Chooser,
            Some("far-away".into()),
        );
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while window.session.borrow().is_none() {
            assert!(std::time::Instant::now() < deadline, "the document opens");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(window.document.borrow().as_deref(), Some(path.as_path()));
        let session = window.session.borrow().clone().expect("the session");
        settle(&session);
        assert!(session.anchors.borrow().lookup("far-away").is_some());
        assert!(session.pending_anchor.borrow().is_none());
        window.window.close();
        prefs_checks(app);
    }

    /// Runs the main loop until `done` is true, failing after `seconds`.
    fn pump_until(what: &str, seconds: u64, done: impl Fn() -> bool) {
        let context = glib::MainContext::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "{what}");
            context.iteration(false);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The settings (part of [`gtk_helpers`]): the tests keep them in
    /// memory only; a new default zoom moves windows at the old one and is
    /// where new windows open and Ctrl+0 returns; the zoom last chosen by
    /// the user (not a ceiling) is remembered and new windows open at it
    /// when asked to; the "physical size" factor scales the page without
    /// changing the zoom shown and the ceiling follows it; a new budget
    /// reaches the open document; a light/dark switch redraws formulas in
    /// the new text colour; the Preferences dialog shows and changes the
    /// settings; and a change is saved to the settings file.
    fn prefs_checks(app: &adw::Application) {
        let prefs = prefs();
        assert!(prefs.path.borrow().is_none(), "tests never write settings");
        // The earlier checks zoomed (remembered in `last_zoom`) and changed
        // nothing else.
        let unchanged = |settings: Settings| Settings {
            last_zoom: 1.0,
            ..settings
        };
        assert_eq!(unchanged(prefs.get()), Settings::default());
        let math = "Formula $x^2 + y^2$ here.\n\n$$\\int_0^1 x\\,dx$$\n";
        let window = DocWindow::new(app);
        let session = window.show_document(Path::new("/doc/math.md"), md_viewer::render(math));
        session.start(window.raster_settings(&session.view));
        settle(&session);
        assert_eq!(session.budget.get(), graphics::DOCUMENT_BUDGET);
        assert_eq!(session.settings.get().budget, graphics::DOCUMENT_BUDGET);

        // The default zoom: windows at the old one follow, Ctrl+0 returns
        // to it, and the indicator is hidden there.
        assert!(prefs.update(|settings| settings.default_zoom = 1.5));
        assert!(!prefs.update(|settings| settings.default_zoom = 1.5));
        assert!((window.zoom.get().level() - 1.5).abs() < 1e-9);
        assert!(!window.zoom_indicator.is_visible());
        assert!((f64::from(session.shown_zoom.get()) - 1.5).abs() < 1e-6);
        window.change_zoom(Zoom::zoom_in);
        assert_eq!(window.zoom_indicator.label().as_deref(), Some("175%"));
        window.change_zoom(Zoom::reset);
        assert!((window.zoom.get().level() - 1.5).abs() < 1e-9);
        let second = DocWindow::new(app);
        assert!((second.zoom.get().level() - 1.5).abs() < 1e-9);
        assert!(!second.zoom_indicator.is_visible());
        // A window zoomed elsewhere stays there when the default changes.
        second.change_zoom(|zoom| zoom.set(0.8));
        prefs.update(|settings| settings.default_zoom = 1.25);
        assert!((second.zoom.get().level() - 0.8).abs() < 1e-9);
        assert_eq!(second.zoom_indicator.label().as_deref(), Some("80%"));
        assert!((window.zoom.get().level() - 1.25).abs() < 1e-9);
        second.window.close();

        // The zoom last chosen by the user is remembered; the document's
        // ceiling lowering it is not a choice.
        window.change_zoom(|zoom| zoom.set(2.0));
        assert_eq!(prefs.get().last_zoom, 2.0);
        assert!(prefs.save_pending.borrow().is_none(), "nothing to save to");
        window.limit_zoom(1.75, false);
        assert!((window.zoom.get().level() - 1.75).abs() < 1e-9);
        assert_eq!(prefs.get().last_zoom, 2.0);
        assert!((DocWindow::new(app).zoom.get().level() - 1.25).abs() < 1e-9);
        prefs.update(|settings| settings.remember_zoom = true);
        let third = DocWindow::new(app);
        assert!((third.zoom.get().level() - 2.0).abs() < 1e-9);
        assert_eq!(third.zoom.get().home(), 1.25);
        third.window.close();
        prefs.update(|settings| settings.remember_zoom = false);
        window.limit_zoom(f64::INFINITY, false);
        window.change_zoom(Zoom::reset);
        settle(&session);

        // "Physical size": the page is drawn at the zoom times the factor;
        // the zoom shown stays, and the document's limit (as drawn) is
        // divided by the factor for the window's ceiling.
        assert!(window.set_physical(2.0));
        assert!(!window.set_physical(2.0));
        assert!((window.zoom.get().level() - 1.25).abs() < 1e-9);
        assert!((window.effective_zoom() - 2.5).abs() < 1e-9);
        assert!(!window.zoom_indicator.is_visible());
        assert!((f64::from(session.shown_zoom.get()) - 2.5).abs() < 1e-6);
        settle(&session);
        assert!((session.settings.get().zoom - 2.5).abs() < 1e-6);
        assert!((window.raster_settings(&session.view).zoom - 2.5).abs() < 1e-6);
        window.limit_zoom(3.0, false);
        assert!((window.zoom.get().max() - 1.5).abs() < 1e-9);
        window.change_zoom(Zoom::zoom_in);
        window.change_zoom(Zoom::zoom_in);
        assert!((window.zoom.get().level() - 1.5).abs() < 1e-9);
        assert_eq!(window.zoom_indicator.label().as_deref(), Some("150% (max)"));
        window.limit_zoom(f64::INFINITY, false);
        assert!(window.set_physical(f64::NAN), "not a number is 1.0");
        assert_eq!(window.physical.get(), 1.0);
        window.change_zoom(Zoom::reset);
        // The setting decides whether the monitor's factor applies.
        prefs.update(|settings| settings.physical_size = true);
        assert_eq!(window.physical.get(), monitor_factor(&window.window));
        prefs.update(|settings| settings.physical_size = false);
        assert_eq!(window.physical.get(), 1.0);
        window.follows_monitor.set(true);
        window.follow_monitor();
        assert_eq!(window.physical.get(), 1.0);
        window.follows_monitor.set(false);
        settle(&session);

        // The budget reaches the open document and its next graphics.
        prefs.update(|settings| settings.budget_mib = 256);
        assert_eq!(session.budget.get(), 256 * 1024 * 1024);
        assert_eq!(session.settings.get().budget, 256 * 1024 * 1024);
        assert_eq!(
            window.raster_settings(&session.view).budget,
            256 * 1024 * 1024
        );
        assert!(!session.set_budget(256 * 1024 * 1024));
        settle(&session);

        // Recolouring redraws the formulas once, in the new colour.
        let original = session.settings.get().color;
        assert!(session.recolor([1, 2, 3]));
        assert!(!session.recolor([1, 2, 3]));
        assert_eq!(session.settings.get().color, [1, 2, 3]);
        settle(&session);
        assert!(session.recolor(original));
        settle(&session);
        // A switch to dark redraws them in the dark theme's text colour.
        prefs.update(|settings| settings.color_scheme = ColorScheme::Dark);
        assert_eq!(
            adw::StyleManager::default().color_scheme(),
            adw::ColorScheme::ForceDark
        );
        pump_until("formulas follow the dark theme", 10, || {
            session.settings.get().color != original
        });
        assert_eq!(session.settings.get().color, text_color(&session.view));
        settle(&session);
        prefs.update(|settings| settings.color_scheme = ColorScheme::System);
        assert_eq!(
            adw::StyleManager::default().color_scheme(),
            adw::ColorScheme::Default
        );
        pump_until("formulas follow the light theme", 10, || {
            session.settings.get().color == original
        });
        settle(&session);
        // A "memory limit" message is laid out again in the new colour.
        let limited = session.slots.borrow().iter().flatten().next().map(|slot| {
            slot.held.set(Held::Limited);
            slot.texture.clone()
        });
        let limited = limited.expect("a formula on the page");
        session.recolor([9, 9, 9]);
        assert_eq!(limited.message().as_deref(), Some(DOCUMENT_LIMIT_MESSAGE));
        for slot in session.slots.borrow().iter().flatten() {
            slot.held.set(Held::Dropped);
        }
        session.recolor(original);
        settle(&session);

        // The Preferences dialog shows the settings and changes them.
        let rows = preferences_dialog();
        assert_eq!(rows.scheme.selected(), 0);
        let step = |level: f64| zoom::STEPS.iter().position(|s| *s == level).unwrap() as u32;
        assert_eq!(rows.default_zoom.selected(), step(1.25));
        assert!(!rows.remember_zoom.is_active());
        assert!(!rows.physical_size.is_active());
        assert_eq!(rows.budget.value(), 256.0);
        rows.scheme.set_selected(2);
        assert_eq!(prefs.get().color_scheme, ColorScheme::Dark);
        rows.scheme.set_selected(0);
        assert_eq!(prefs.get().color_scheme, ColorScheme::System);
        rows.default_zoom.set_selected(step(1.0));
        assert_eq!(prefs.get().default_zoom, 1.0);
        assert!((window.zoom.get().level() - 1.0).abs() < 1e-9);
        rows.remember_zoom.set_active(true);
        assert!(prefs.get().remember_zoom);
        rows.remember_zoom.set_active(false);
        rows.physical_size.set_active(true);
        assert!(prefs.get().physical_size);
        rows.physical_size.set_active(false);
        rows.budget.set_value(1024.0);
        assert_eq!(prefs.get().budget_mib, 1024);
        assert_eq!(session.budget.get(), graphics::DOCUMENT_BUDGET);
        // The footer names the version, author and GitHub address as plain
        // text, with nothing clickable in it, on the preferences page.
        assert!(!rows.about.uses_markup());
        assert!(!rows.about.text().contains('<'));
        assert!(rows.about.has_css_class("dim-label"));
        let page = rows
            .about
            .ancestor(adw::PreferencesPage::static_type())
            .expect("the footer is on the preferences page");
        assert!(!descendants(&page)
            .iter()
            .any(|widget| widget.is::<gtk4::LinkButton>()));
        assert_eq!(rows.about.label(), md_viewer::about_line());
        assert!(rows
            .about
            .text()
            .contains(&format!("v{}", md_viewer::version())));
        assert!(rows.about.text().ends_with(md_viewer::REPO_URL));
        // The main menu offers it, and the action shows it over the window.
        let menus: Vec<gtk4::MenuButton> = descendants(window.window.upcast_ref())
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk4::MenuButton>().ok())
            .filter(|button| button.icon_name().as_deref() == Some("open-menu-symbolic"))
            .collect();
        let model = menus[0].menu_model().expect("the main menu");
        let action = model
            .item_attribute_value(0, "action", None)
            .and_then(|value| value.get::<String>());
        assert_eq!(action.as_deref(), Some("win.preferences"));
        gtk4::prelude::ActionGroupExt::activate_action(&window.window, "preferences", None);
        let shown = window.window.visible_dialog().expect("the dialog is shown");
        assert!(shown.is::<adw::PreferencesDialog>());
        shown.force_close();
        settle(&session);
        assert_eq!(unchanged(prefs.get()), Settings::default());

        // With a settings file, a change is saved once changes settle, or
        // at once when flushed (as at quit); a failed save is reported once.
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = settings::config_path(dir.path());
        prefs.path.replace(Some(path.clone()));
        prefs.update(|settings| settings.remember_zoom = true);
        assert!(prefs.save_pending.borrow().is_some());
        pump_until("the settings are saved", 5, || path.exists());
        assert!(settings::load_or_create(&path).settings.remember_zoom);
        window.change_zoom(|zoom| zoom.set(1.1));
        prefs.flush();
        assert!(prefs.save_pending.borrow().is_none());
        assert_eq!(settings::load_or_create(&path).settings.last_zoom, 1.1);
        let blocked = dir.path().join("file");
        std::fs::write(&blocked, "x").expect("write");
        prefs.path.replace(Some(blocked.join("settings.ini")));
        prefs.update(|settings| settings.remember_zoom = false);
        prefs.flush();
        assert!(prefs.save_failed.get());
        prefs.path.replace(None);
        prefs.save_failed.set(false);
        prefs.update(|settings| *settings = Settings::default());
        assert!(prefs.save_pending.borrow().is_none());
        assert!(settings_warning(Path::new("/a\u{202e}b"), "x").contains("<U+202E>"));
        window.window.close();
    }
}
