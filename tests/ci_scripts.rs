//! Tests of the CI pipelines that do not need the network: the FreeBSD
//! package checksum check of `scripts/fetch-freebsd-gtk.py`, the cargo-deny
//! report handling of `scripts/advisory-issue.py` (both skipped when
//! `python3` is not installed), and checks of `.woodpecker/release.yaml`
//! (supply-chain checks, cross-link flags kept off host builds) and of
//! `.github/workflows/advisories.yml` (the weekly security check).

use std::path::{Path, PathBuf};
use std::process::Command;

/// The path of a file in the repository.
fn repo_file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}

/// Runs `code` with the fetch script loaded as module `m`, returning its
/// exit status and output, or `None` without `python3`.
fn with_fetch_script(code: &str) -> Option<(bool, String)> {
    with_script("scripts/fetch-freebsd-gtk.py", code)
}

/// Runs `code` with the advisory issue script loaded as module `m`, the
/// cargo-deny sample report's text in `report`; `None` without `python3`.
fn with_issue_script(code: &str) -> Option<(bool, String)> {
    let fixture = repo_file("tests/fixtures/cargo-deny-advisories.json");
    with_script(
        "scripts/advisory-issue.py",
        &format!("report = open({fixture:?}).read()\n{code}"),
    )
}

/// Runs `code` with the Python script at `name` loaded as module `m`,
/// returning its exit status and output, or `None` without `python3`.
fn with_script(name: &str, code: &str) -> Option<(bool, String)> {
    let script = repo_file(name);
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

/// The value after `key` on the first line of `text` that starts with it
/// (after indentation), e.g. the image of a step.
fn value_of<'a>(text: &'a str, key: &str) -> &'a str {
    text.lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix(key))
        .unwrap_or_else(|| panic!("no {key}"))
        .trim()
}

/// The pinned cargo-deny version in a `cargo install cargo-deny` line.
fn deny_version(text: &str) -> &str {
    let line = text
        .lines()
        .find(|line| line.contains("cargo install cargo-deny"))
        .expect("installs cargo-deny");
    assert!(line.contains("--locked"), "not locked: {line}");
    line.split("--version ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("pinned cargo-deny")
}

/// The weekly security check keeps its shape: weekly, manual and
/// `Cargo.lock` push triggers; only the built-in token with read access to
/// the code and write access to issues; the release pipeline's image and
/// cargo-deny version, installed afresh with `--locked`; no actions at all
/// (the checkout is a plain `git fetch` of the pushed commit), so the
/// mirror can allow only TheHolm's; only the mirror runs it; and the issue
/// script gets cargo-deny's exit status.
#[test]
fn advisories_workflow_keeps_its_checks() {
    let workflow = std::fs::read_to_string(repo_file(".github/workflows/advisories.yml")).unwrap();
    let release = std::fs::read_to_string(repo_file(".woodpecker/release.yaml")).unwrap();
    for trigger in ["schedule:", "- cron: ", "workflow_dispatch:", "push:"] {
        assert!(
            workflow.lines().any(|l| l.trim().starts_with(trigger)),
            "missing trigger {trigger}"
        );
    }
    assert!(workflow.contains("branches: [master]"));
    assert!(workflow.contains("paths: [Cargo.lock, deny.toml]"));
    assert!(
        workflow.contains("permissions:\n  contents: read\n  issues: write\n\n"),
        "permissions must be exactly contents: read and issues: write"
    );
    assert_eq!(workflow.matches("permissions:").count(), 1);
    assert_eq!(
        value_of(&workflow, "container:"),
        format!("rust:{}", value_of(&release, "image: rust:")),
        "the check must run in the release pipeline's image"
    );
    assert_eq!(deny_version(&workflow), deny_version(&release));
    assert!(workflow.contains("cargo deny --format json check advisories 2> deny-report.json"));
    assert!(workflow.contains("--deny-exit \"$DENY_STATUS\""));
    assert!(workflow.contains("if: github.repository == 'TheHolm/md_viewer'"));
    assert!(workflow.contains("runs-on: ubuntu-latest"));
    for line in workflow.lines().map(str::trim) {
        assert!(
            !line.starts_with("uses:") && !line.starts_with("- uses:"),
            "the workflow uses no actions (the mirror allows only TheHolm's): {line}"
        );
    }
    assert!(workflow.contains(
        "git fetch -q --depth 1 \"https://github.com/$GITHUB_REPOSITORY\" \"$GITHUB_SHA\""
    ));

    for (index, _) in workflow.match_indices("secrets.") {
        assert!(
            workflow[index..].starts_with("secrets.GITHUB_TOKEN"),
            "only GITHUB_TOKEN may be used"
        );
    }
    assert!(!workflow.contains("contents: write"));
    assert!(!workflow.contains("pull-requests"));
}

/// A real cargo-deny 0.22.2 report (trimmed) gives its two vulnerabilities
/// and its yanked crate, with the fix from the `Solution:` note or "none
/// known", sorted by crate; the issue body lists them with a fingerprint
/// that does not depend on the order of the report, and nothing from the
/// log lines.
#[test]
fn advisory_report_is_read() {
    let Some((ok, out)) = with_issue_script(
        "import json\n\
         found = m.parse_report(report, 1)\n\
         for f in found:\n    print(json.dumps(f, sort_keys=True))\n\
         flipped = '\\n'.join(reversed(report.splitlines()))\n\
         print(m.fingerprint(m.parse_report(flipped, 1)) == m.fingerprint(found))\n\
         print(m.issue_body(found))",
    ) else {
        return;
    };
    assert!(ok, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0],
        r#"{"crate": "smallvec", "fix": "Upgrade to >=0.6.14, <1.0.0 OR >=1.6.1", "id": "RUSTSEC-2021-0003", "kind": "vulnerability", "title": "Buffer overflow in SmallVec\\:\\:insert\\_many", "version": "1.6.0"}"#
    );
    assert_eq!(
        lines[1],
        r#"{"crate": "smallvec", "fix": "update to a version that is not yanked", "id": "", "kind": "yanked", "title": "", "version": "1.13.0"}"#
    );
    assert_eq!(
        lines[2],
        r#"{"crate": "time", "fix": "none known", "id": "RUSTSEC-2020-0071", "kind": "vulnerability", "title": "Potential segfault in the time crate", "version": "0.1.43"}"#
    );
    assert_eq!(lines[3], "True", "the fingerprint ignores report order");
    let body = lines[4..].join("\n");
    assert!(body.contains(
        "| yanked | - | - | `smallvec` | `1.13.0` | `update to a version that is not yanked` |"
    ));
    assert!(body.contains("[RUSTSEC-2020-0071](https://rustsec.org/advisories/RUSTSEC-2020-0071)"));
    assert!(body.contains("<!-- cargo-deny-findings: "));
    assert!(
        !body.contains("log line"),
        "log lines must never reach the issue"
    );
    assert!(
        !body.contains("vuln =") && !body.contains("`vuln`") && !body.contains("registry+"),
        "dependency graphs and spans stay out of the issue"
    );
}

/// Text from a report is never passed through raw: a title with link,
/// HTML, mention and table syntax is escaped, and an ID, crate, version or
/// fix that does not match its strict pattern is replaced.
#[test]
fn advisory_issue_text_is_sanitised() {
    let Some((ok, out)) = with_issue_script(
        "fields = {'code': 'vulnerability', 'severity': 'error',\n\
         'advisory': {'id': 'RUSTSEC-1](http://x)', 'title': '[a](http://x) <img> @user |\\n\\tb'},\n\
         'graphs': [{'Krate': {'name': 'a b', 'version': '1.0`'}}],\n\
         'notes': ['Solution: upgrade `now`', 'Advisory: https://example.org']}\n\
         print(m.finding_from(fields))\n\
         print(m.table([m.finding_from(fields)]).splitlines()[2])",
    ) else {
        return;
    };
    assert!(ok, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0],
        r"{'kind': 'vulnerability', 'id': '', 'title': '\\[a\\]\\(http\\:\\/\\/x\\) \\<img\\> \\@user \\| b', 'crate': '?', 'version': '?', 'fix': 'see the advisory'}"
    );
    assert_eq!(
        lines[1],
        r"| vulnerability | - | \[a\]\(http\:\/\/x\) \<img\> \@user \| b | `?` | `?` | `see the advisory` |"
    );
}

/// A report that cannot be trusted is an error that leaves the issue
/// alone: no summary (e.g. the advisory database could not be fetched), a
/// failing run with no findings, a passing run with findings, or a summary
/// count that differs from the findings read.
#[test]
fn untrusted_advisory_report_is_refused() {
    let check =
        |code: &str| with_issue_script(&format!("m.parse_report({code})\nprint('accepted')"));
    let Some((ok, out)) = check("report, 1") else {
        return;
    };
    assert!(ok && out.contains("accepted"), "{out}");
    let summary = r#"'{"fields":{"advisories":{"errors":0}},"type":"summary"}'"#;
    let log = r#"'{"fields":{"level":"ERROR","message":"failed to fetch"},"type":"log"}'"#;
    for (code, error) in [
        (format!("{log}, 1"), "has no summary"),
        (format!("{summary}, 1"), "failed without findings"),
        ("report, 0".to_string(), "passed with findings"),
        (
            "report.replace('\"errors\":3', '\"errors\":2'), 1".to_string(),
            "counts 2 errors but 3 were read",
        ),
    ] {
        let (ok, out) = check(&code).unwrap();
        assert!(!ok, "accepted {code}");
        assert!(out.contains(error), "{code}: {out}");
        assert!(out.contains("issue left untouched"), "{out}");
    }
    let (ok, out) = check(&format!("{summary}, 0")).unwrap();
    assert!(ok, "a clean pass is accepted: {out}");
}

/// The issue action follows the findings: open when there is no issue,
/// nothing when the issue already lists the same findings, a comment and
/// new body when they changed, close when the check passes, and nothing
/// when it passes with no issue.
#[test]
fn advisory_issue_action_follows_findings() {
    let Some((ok, out)) = with_issue_script(
        "found = m.parse_report(report, 1)\n\
         body = m.issue_body(found)\n\
         print(m.decide(found, None)[0])\n\
         print(m.decide(found, {'number': 7, 'body': body}))\n\
         changed = m.decide(found[:1], {'number': 7, 'body': body})\n\
         print(changed[0], changed[1], changed[3].startswith('The findings changed'))\n\
         print(m.decide([], {'number': 7, 'body': body})[:2])\n\
         print(m.decide([], None))\n\
         print(m.decide(found, {'number': 7, 'body': 'edited by hand'})[0])",
    ) else {
        return;
    };
    assert!(ok, "{out}");
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "open",
            "('none',)",
            "update 7 True",
            "('close', 7)",
            "('none',)",
            "update",
        ]
    );
}

/// The script run end to end against a stand-in `gh` on `PATH` that logs
/// its calls: findings with no open issue create the label and the issue
/// with the body on stdin; a passing run with an open issue comments and
/// closes it; a failing run with no findings calls `gh` not at all.
#[test]
fn advisory_issue_script_drives_gh() {
    if Command::new("python3").arg("--version").output().is_err() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("gh.log");
    let gh = dir.path().join("gh");
    std::fs::write(
        &gh,
        "#!/usr/bin/env python3\n\
         import os, sys\n\
         args = sys.argv[1:]\n\
         stdin = sys.stdin.read() if '-' in args else ''\n\
         with open(os.environ['GH_LOG'], 'a') as log:\n    \
             log.write(' '.join(args) + '\\n' + stdin + '\\n---\\n')\n\
         if args[:2] == ['issue', 'list']:\n    \
             print(os.environ['GH_ISSUES'])\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let clean = dir.path().join("clean.json");
    std::fs::write(
        &clean,
        r#"{"fields":{"advisories":{"errors":0,"helps":0,"notes":0,"warnings":0}},"type":"summary"}"#,
    )
    .unwrap();
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let run = |report: &Path, status: &str, issues: &str| {
        let _ = std::fs::remove_file(&log);
        let output = Command::new("python3")
            .arg(repo_file("scripts/advisory-issue.py"))
            .args(["--deny-exit", status])
            .arg(report)
            .env("PATH", &path)
            .env("GH_LOG", &log)
            .env("GH_ISSUES", issues)
            .output()
            .unwrap();
        let calls = std::fs::read_to_string(&log).unwrap_or_default();
        (
            output.status.success(),
            calls,
            String::from_utf8_lossy(&output.stderr).to_string(),
        )
    };
    let fixture = repo_file("tests/fixtures/cargo-deny-advisories.json");

    let (ok, calls, err) = run(&fixture, "1", "[]");
    assert!(ok, "{err}");
    let commands: Vec<&str> = calls
        .split("\n---\n")
        .filter_map(|call| call.lines().next())
        .collect();
    assert_eq!(
        commands[0],
        "issue list --label cargo-deny --state open --json number,body --limit 20"
    );
    assert!(
        commands[1].starts_with("label create cargo-deny "),
        "{calls}"
    );
    assert!(
        commands[2].starts_with("issue create --title ")
            && commands[2].ends_with("--label cargo-deny --body-file -"),
        "{calls}"
    );
    assert!(
        calls.contains("| `time` | `0.1.43` |"),
        "body on stdin: {calls}"
    );

    let (ok, calls, err) = run(&clean, "0", r#"[{"number": 12, "body": "x"}]"#);
    assert!(ok, "{err}");
    let commands: Vec<&str> = calls
        .split("\n---\n")
        .filter_map(|call| call.lines().next())
        .collect();
    assert_eq!(
        &commands[1..],
        ["issue comment 12 --body-file -", "issue close 12"]
    );

    let (ok, calls, err) = run(&clean, "1", "[]");
    assert!(!ok);
    assert!(err.contains("failed without findings"), "{err}");
    assert!(calls.is_empty(), "gh must not be called: {calls}");
}
