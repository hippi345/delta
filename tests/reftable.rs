//! Reftable ref-backend support (issue #2442).
//!
//! `delta tui` opens repositories via `delta-tui` and libgit2 1.9 (`git2` 0.20), which
//! rejects `extensions.refStorage = reftable`. A full fix requires upgrading `delta-tui` to
//! `git2` 0.22 / libgit2 2.0 (upstream `delta-tui`, not vendored in `delta`).
#![cfg(all(
    feature = "tui",
    unix,
    not(all(target_os = "linux", any(target_arch = "arm", target_arch = "aarch64")))
))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

fn unique_temp_name(prefix: &str) -> PathBuf {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()))
}

fn reftable_git_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let git = git_binary();
        let parent = std::env::temp_dir();
        let dir = unique_temp_name("delta-reftable-probe");
        let _ = std::fs::remove_dir_all(&dir);
        let ok = Command::new(&git)
            .args([
                "init",
                "--quiet",
                "--initial-branch",
                "main",
                "--ref-format=reftable",
                dir.to_str().expect("temp path utf-8"),
            ])
            .current_dir(&parent)
            .status()
            .is_ok_and(|s| s.success());
        let _ = std::fs::remove_dir_all(&dir);
        ok
    })
}

fn git_binary() -> PathBuf {
    std::env::var_os("DELTA_REFTABLE_TEST_GIT")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("git"))
}

fn fresh_reftable_repo(git: &Path) -> PathBuf {
    let dir = unique_temp_name("delta-reftable");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let status = Command::new(git)
        .args([
            "init",
            "--quiet",
            "--initial-branch",
            "main",
            "--ref-format=reftable",
        ])
        .current_dir(&dir)
        .status()
        .unwrap();
    assert!(status.success(), "git init --ref-format=reftable failed");
    std::fs::write(dir.join("f.txt"), "x\n").unwrap();
    assert!(Command::new(git)
        .args(["add", "f.txt"])
        .current_dir(&dir)
        .status()
        .unwrap()
        .success());
    assert!(Command::new(git)
        .args([
            "-c",
            "user.email=t@example.com",
            "-c",
            "user.name=t",
            "commit",
            "--quiet",
            "-m",
            "init",
        ])
        .current_dir(&dir)
        .status()
        .unwrap()
        .success());
    dir
}

#[test]
fn reftable_repo_is_a_git_work_tree_but_libgit2_0_20_cannot_open_it() {
    let git = git_binary();
    if !reftable_git_available() {
        eprintln!("skipping: git {} does not support --ref-format=reftable", git.display());
        return;
    }
    let repo = fresh_reftable_repo(&git);
    let inside = Command::new(&git)
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(inside.status.success());
    assert_eq!(String::from_utf8_lossy(&inside.stdout).trim(), "true");

    let Err(err) = git2::Repository::open(&repo) else {
        panic!("libgit2 unexpectedly opened a reftable repository");
    };
    let msg = err.message().to_lowercase();
    assert!(
        msg.contains("refstorage") || msg.contains("unsupported extension"),
        "unexpected libgit2 error: {}",
        err.message()
    );

    std::fs::remove_dir_all(&repo).unwrap();
}

/// Fails on current `delta-tui` 0.1.41 / `git2` 0.20; should pass once `delta-tui` uses libgit2 2.0.
#[test]
#[ignore = "issue 2442: blocked on delta-tui upgrading to git2 0.22 / libgit2 reftable support"]
fn delta_tui_opens_a_reftable_repository() {
    let git = git_binary();
    if !reftable_git_available() {
        eprintln!("skipping: git {} does not support --ref-format=reftable", git.display());
        return;
    }
    let repo = fresh_reftable_repo(&git);
    let output = Command::new(env!("CARGO_BIN_EXE_delta"))
        .args(["tui", "review", "fetch"])
        .current_dir(&repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::remove_dir_all(&repo).unwrap();
    assert!(
        !combined.contains("unsupported extension name extensions.refstorage")
            && !combined.contains("Couldn't open repo"),
        "delta tui still cannot open reftable repos:\n{}",
        combined
    );
}

/// Documents current failure mode for `delta tui` (no PTY required).
#[test]
fn delta_tui_libgit2_rejects_reftable_repository() {
    let git = git_binary();
    if !reftable_git_available() {
        eprintln!("skipping: git {} does not support --ref-format=reftable", git.display());
        return;
    }
    let repo = fresh_reftable_repo(&git);
    let output = Command::new(env!("CARGO_BIN_EXE_delta"))
        .args(["tui", "review", "fetch"])
        .current_dir(&repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    std::fs::remove_dir_all(&repo).unwrap();
    assert!(!output.status.success());
    assert!(
        stderr.contains("Couldn't open repo") && stderr.contains("refstorage"),
        "expected libgit2 reftable rejection, got:\n{}",
        stderr
    );
}