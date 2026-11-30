//! Integration tests for reading documents from disk, the error message,
//! the window title, and the decisions made when opening a document (where
//! it opens, where the file chooser starts, how failures are reported).

use md_viewer::{
    chooser_folder, error_message, open_document, open_target, read_document, read_head,
    read_limited, window_title, Block, Inline, Origin, Span, Style, Target, MAX_FILE_BYTES,
};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

/// Writes `content` to a fresh temporary file and returns it, keeping it
/// alive for as long as the returned handle lives.
fn temp_file(content: &[u8]) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().expect("create temp file");
    file.write_all(content).expect("write temp file");
    file
}

/// `read_document` returns the file's contents unchanged.
#[test]
fn read_document_returns_contents() {
    let file = temp_file(b"# Hello\n\nworld\n");
    assert_eq!(read_document(file.path()).unwrap(), "# Hello\n\nworld\n");
}

/// Reading a document never modifies the file.
#[test]
fn read_document_does_not_modify_file() {
    let file = temp_file(b"text");
    let before = fs::metadata(file.path()).unwrap().modified().unwrap();
    read_document(file.path()).unwrap();
    open_document(file.path()).unwrap();
    assert_eq!(fs::read(file.path()).unwrap(), b"text");
    assert_eq!(
        fs::metadata(file.path()).unwrap().modified().unwrap(),
        before
    );
}

/// An empty file reads as an empty string.
#[test]
fn read_document_empty_file() {
    let file = temp_file(b"");
    assert_eq!(read_document(file.path()).unwrap(), "");
}

/// A missing file is reported as `NotFound`.
#[test]
fn read_document_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let error = read_document(&dir.path().join("missing.md")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

/// A directory cannot be read as a document.
#[test]
fn read_document_directory_fails() {
    let dir = tempfile::tempdir().unwrap();
    assert!(read_document(dir.path()).is_err());
}

/// A file that is not valid UTF-8 is reported as `InvalidData`.
#[test]
fn read_document_invalid_utf8() {
    let file = temp_file(&[0x66, 0xff, 0xfe, 0x6f]);
    let error = read_document(file.path()).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
}

/// Makes a FIFO at `path` with `mkfifo`.
pub fn make_fifo(path: &Path) {
    let made = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
}

/// `read_limited` reads a regular file within the limit, including one
/// exactly at it, and refuses one over it before reading, with the sizes in
/// the message.
#[test]
fn read_limited_size_limit() {
    let file = temp_file(b"0123456789");
    assert_eq!(read_limited(file.path(), 10).unwrap(), b"0123456789");
    let error = read_limited(file.path(), 9).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert_eq!(
        error.to_string(),
        "file too large (10 bytes, limit 9 bytes)"
    );
    let large = tempfile::NamedTempFile::new().unwrap();
    large.as_file().set_len(3 * 1024 * 1024).unwrap();
    let error = read_limited(large.path(), 2 * 1024 * 1024).unwrap_err();
    assert_eq!(error.to_string(), "file too large (3 MiB, limit 2 MiB)");
    assert_eq!(MAX_FILE_BYTES, 64 * 1024 * 1024);
}

/// Files on kernel file systems are refused: they report size 0 but can
/// read without end (`/proc/self/pagemap`) or describe the running system
/// (`/proc/self/environ`). An ordinary file is not.
#[test]
fn read_limited_refuses_kernel_file_systems() {
    #[cfg(target_os = "linux")]
    let paths = [
        ("/proc/self/environ", "proc"),
        ("/proc/self/pagemap", "proc"),
        ("/sys/kernel/mm/transparent_hugepage/enabled", "sysfs"),
    ];
    #[cfg(target_os = "freebsd")]
    let paths: [(&str, &str); 0] = [];
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    for (path, name) in paths {
        let path = Path::new(path);
        if !path.is_file() {
            continue;
        }
        let error = read_limited(path, MAX_FILE_BYTES).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{path:?}");
        assert_eq!(
            error.to_string(),
            format!("file is on a kernel file system ({name})"),
            "{path:?}"
        );
    }
    let ordinary = tempfile::NamedTempFile::new().unwrap();
    let file = fs::File::open(ordinary.path()).unwrap();
    assert_eq!(md_viewer::kernel_file_system(&file), None);
    // FreeBSD's procfs is not mounted by default; check it when it is.
    #[cfg(target_os = "freebsd")]
    if let Ok(file) = fs::File::open("/proc/curproc/status") {
        assert_eq!(md_viewer::kernel_file_system(&file), Some("procfs"));
    }
}

/// Anything but a regular file is refused before it is opened: a directory,
/// an endless device and a FIFO (opening which would block until a writer
/// appears). A missing file is an ordinary not-found error.
#[test]
fn read_limited_refuses_special_files() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("pipe");
    make_fifo(&fifo);
    for path in [dir.path(), Path::new("/dev/zero"), fifo.as_path()] {
        let error = read_limited(path, MAX_FILE_BYTES).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput, "{path:?}");
        assert_eq!(error.to_string(), "not a regular file", "{path:?}");
    }
    let missing = read_limited(&dir.path().join("missing"), 10).unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
}

/// The document goes through the same checks: a FIFO or an endless device
/// is refused at once rather than hanging the viewer, and the reason reaches
/// the error message.
#[test]
fn read_document_refuses_special_files() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("doc.md");
    make_fifo(&fifo);
    let error = read_document(&fifo).unwrap_err();
    assert!(error_message(&fifo, &error).ends_with(": not a regular file"));
    assert!(read_document(Path::new("/dev/zero")).is_err());
}

/// `read_head` reads at most the first bytes of a regular file, and
/// refuses a FIFO at once instead of waiting for a writer.
#[test]
fn read_head_reads_the_start_only() {
    let file = temp_file(b"0123456789");
    assert_eq!(read_head(file.path(), 4).unwrap(), b"0123");
    assert_eq!(read_head(file.path(), 100).unwrap(), b"0123456789");
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("pipe");
    make_fifo(&fifo);
    assert_eq!(
        read_head(&fifo, 4).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert!(read_head(Path::new("/dev/zero"), 4).is_err());
}

/// `open_document` reads and renders in one step.
#[test]
fn open_document_renders() {
    let file = temp_file(b"# Hi");
    assert_eq!(
        open_document(file.path()).unwrap(),
        vec![Block::Text(vec![Inline::Text(Span {
            text: "Hi".to_string(),
            styles: vec![Style::Heading(1)],
            link: None,
        })])]
    );
}

/// `open_document` passes read errors through.
#[test]
fn open_document_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let error = open_document(&dir.path().join("missing.md")).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

/// The error message names the file and includes the underlying error.
#[test]
fn error_message_names_file() {
    let error = std::io::Error::new(ErrorKind::NotFound, "gone");
    assert_eq!(
        error_message(Path::new("docs/a.md"), &error),
        "Cannot open docs/a.md: gone"
    );
}

/// The window title is the file name (not the full path) and the app name.
#[test]
fn window_title_uses_file_name() {
    assert_eq!(
        window_title(Path::new("some/dir/notes.md")),
        "notes.md — MD Viewer"
    );
}

/// A path without a file name component falls back to the app name alone.
#[test]
fn window_title_without_file_name() {
    assert_eq!(window_title(Path::new("/")), "MD Viewer");
    assert_eq!(window_title(Path::new("")), "MD Viewer");
}

/// Hidden characters in a file name (a right-to-left override, a newline)
/// are written out in the window title and in the error message, so a
/// crafted name cannot disguise itself.
#[test]
fn titles_and_errors_write_out_hidden_characters() {
    let path = Path::new("/d/report\u{202e}dm.exe\nmore");
    assert_eq!(
        window_title(path),
        "report<U+202E>dm.exe<U+000A>more — MD Viewer"
    );
    let error = std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
    assert_eq!(
        error_message(path, &error),
        "Cannot open /d/report<U+202E>dm.exe<U+000A>more: gone"
    );
}

/// A failure to open the command line's file ends the program; one picked
/// in the file chooser is shown in a dialog instead.
#[test]
fn only_command_line_errors_exit() {
    assert!(Origin::CommandLine.exits_on_error());
    assert!(!Origin::Chooser.exits_on_error());
}

/// An empty window is reused for the chosen document; a window already
/// showing one keeps it, and the new document gets a new window.
#[test]
fn open_target_reuses_only_empty_windows() {
    assert_eq!(open_target(false), Target::SameWindow);
    assert_eq!(open_target(true), Target::NewWindow);
}

/// The chooser starts in the shown document's folder.
#[test]
fn chooser_folder_is_document_folder() {
    assert_eq!(
        chooser_folder(Some(Path::new("/some/dir/notes.md"))),
        Some(Path::new("/some/dir").to_path_buf())
    );
}

/// A relative document path is resolved against the current directory, so
/// a bare file name starts the chooser there.
#[test]
fn chooser_folder_resolves_relative_paths() {
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(
        chooser_folder(Some(Path::new("notes.md"))),
        Some(cwd.clone())
    );
    assert_eq!(
        chooser_folder(Some(Path::new("docs/notes.md"))),
        Some(cwd.join("docs"))
    );
}

/// An empty window (or a path with no parent) leaves the chooser's folder
/// to GTK.
#[test]
fn chooser_folder_without_document() {
    assert_eq!(chooser_folder(None), None);
    assert_eq!(chooser_folder(Some(Path::new("/"))), None);
    assert_eq!(chooser_folder(Some(Path::new(""))), None);
}
