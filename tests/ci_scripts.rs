//! Tests of the release pipeline that do not need the network: the FreeBSD
//! package checksum check of `scripts/fetch-freebsd-gtk.py` (skipped when
//! `python3` is not installed) and checks of `.woodpecker/release.yaml`
//! itself (supply-chain checks, cross-link flags kept off host builds).

use std::path::Path;
use std::process::Command;

/// Runs `code` with the fetch script loaded as module `m`, returning its
/// exit status and output, or `None` without `python3`.
fn with_fetch_script(code: &str) -> Option<(bool, String)> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/fetch-freebsd-gtk.py");
    let program = format!(
        "import importlib.util\n\
         spec = importlib.util.spec_from_file_location('m', {script:?})\n\
         m = importlib.util.module_from_spec(spec)\n\
         spec.loader.exec_module(m)\n\
         {code}\n"
    );
    let output = Command::new("python3")
        .arg("-c")
        .arg(program)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    Some((output.status.success(), text))
}

/// pkg's checksum formats are computed as pkg writes them: BLAKE2b in pkg's
/// own base32 (the `2$` sums of today's repositories), SHA-256 in hex
/// (plain or `1$`) and in base32 (`0$`).
#[test]
fn package_checksums_match_pkg() {
    let Some((ok, out)) = with_fetch_script(
        "data = b'md_viewer'\n\
         print(m.package_checksum(data, ''))\n\
         print(m.package_checksum(data, '1'))\n\
         print(len(m.package_checksum(data, '2')), len(m.package_checksum(data, '0')))\n\
         print(m.pkg_base32(bytes([0, 0, 0, 0, 0])), m.pkg_base32(bytes([255])))",
    ) else {
        return;
    };
    assert!(ok, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    // SHA-256 of "md_viewer" (from `sha256sum`).
    assert_eq!(
        lines[0],
        "60dc3de43c67540ae10136785906b37da23969e03ecf05f7e0ef63330f78000c"
    );
    assert_eq!(lines[0], lines[1]);
    assert_eq!(lines[2], "103 52", "512 and 256 bits in 5-bit digits");
    // Low five bits first: 0xff is 31 ("9") and then the 3 bits left, 7
    // ("8").
    assert_eq!(lines[3], "yyyyyyyy 98");
}

/// A downloaded package whose checksum differs from the catalogue's is
/// refused with both checksums named; a matching one and a missing
/// checksum are told apart.
#[test]
fn package_checksum_mismatch_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("p.pkg");
    std::fs::write(&file, b"package bytes").unwrap();
    let path = file.display().to_string();
    let check = |expected: &str| {
        with_fetch_script(&format!(
            "good = '2$' + m.package_checksum(open({path:?}, 'rb').read(), '2')\n\
             m.verify_sum({path:?}, {expected})\n\
             print('accepted')"
        ))
    };
    let Some((ok, out)) = check("good") else {
        return;
    };
    assert!(ok && out.contains("accepted"), "{out}");
    let (ok, out) = check("good[:-1] + ('y' if good[-1] != 'y' else 'b')").unwrap();
    assert!(!ok);
    assert!(out.contains("error: checksum mismatch for p.pkg"), "{out}");
    let (ok, out) = check("''").unwrap();
    assert!(!ok);
    assert!(out.contains("error: no checksum for p.pkg"), "{out}");
}

/// The release pipeline keeps its supply-chain checks: every build and tool
/// install is `--locked`, tools are pinned to versions, the FreeBSD base set
/// is checked against a pinned SHA-256, binaries embed their dependency list
/// and the release publishes SHA256SUMS.
#[test]
fn release_pipeline_keeps_its_checks() {
    let release = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(".woodpecker/release.yaml"),
    )
    .unwrap();
    for line in release.lines().map(str::trim) {
        let command = line.trim_start_matches("- ");
        if command.starts_with("cargo build")
            || command.starts_with("cargo auditable build")
            || command.starts_with("cargo deb")
            || command.starts_with("cargo test")
            || command.starts_with("cargo install")
            || command.contains("cargo test")
        {
            assert!(command.contains("--locked"), "not locked: {command}");
        }
        if command.starts_with("cargo install") {
            assert!(command.contains("--version "), "not pinned: {command}");
        }
        assert!(
            !command.starts_with("cargo build"),
            "use cargo auditable: {command}"
        );
    }
    assert!(release.contains("/tmp/base.txz\" | sha256sum -c -"));
    assert_eq!(release.matches("cargo auditable build").count(), 3);
    assert!(release.contains("sha256sum *.deb *.pkg > SHA256SUMS"));
    assert!(release.contains("cargo deny check"));
}

/// The FreeBSD cross-linker flags are set for that target only
/// (`CARGO_TARGET_X86_64_UNKNOWN_FREEBSD_RUSTFLAGS`), never as a step-wide
/// `RUSTFLAGS`: cargo applies plain `RUSTFLAGS` to host builds too when no
/// `--target` is given, so `cargo install` handed the clang-only
/// `--target=x86_64-unknown-freebsd15` to the host gcc and failed (the first
/// v0.9.0 release run).
#[test]
fn cross_link_flags_stay_off_host_builds() {
    let release = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(".woodpecker/release.yaml"),
    )
    .unwrap();
    for line in release.lines().map(str::trim) {
        assert!(
            !line.starts_with("RUSTFLAGS:"),
            "step-wide RUSTFLAGS: {line}"
        );
    }
    assert!(
        release.lines().map(str::trim).any(|line| {
            line.starts_with("CARGO_TARGET_X86_64_UNKNOWN_FREEBSD_RUSTFLAGS:")
                && line.contains("link-arg=--target=x86_64-unknown-freebsd15")
        }),
        "the FreeBSD link flags must be target-scoped"
    );
}
