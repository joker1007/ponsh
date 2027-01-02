//! Which version the build script gives a build, in repositories made for the purpose.

use std::fs;
use std::path::Path;

#[allow(dead_code, reason = "its `main` is for cargo")]
#[path = "../build.rs"]
mod build;

/// What `git` with `args` writes in `root`, whatever the configuration of the user is.
fn git(root: &Path, args: &[&str]) -> String {
    let output = build::git_command(root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(args)
        .output()
        .expect("git starts");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {errors}");
    String::from_utf8(output.stdout)
        .expect("the output is text")
        .trim_end()
        .to_owned()
}

fn commit(root: &Path) {
    git(
        root,
        &["commit", "--quiet", "--allow-empty", "-m", "change"],
    );
}

fn tag(root: &Path, name: &str) {
    git(root, &["tag", "--annotate", "-m", "release", name]);
}

fn hash(root: &Path) -> String {
    // With the configuration of the user, as the build script: it may set the length.
    let output = build::git_command(root)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .expect("git starts");
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

fn sources(root: &Path) {
    fs::create_dir_all(root.join("crates/shell/src")).expect("a directory is made");
    for file in [
        "Cargo.toml",
        "Cargo.lock",
        "README.md",
        "crates/shell/src/main.rs",
    ] {
        fs::write(root.join(file), "first\n").expect("a file is written");
    }
}

/// A repository with the sources in its one commit.
fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a directory is made");
    let root = dir.path();
    sources(root);
    git(root, &["init", "--quiet"]);
    git(root, &["add", "."]);
    commit(root);
    dir
}

#[test]
fn the_build_of_the_tag_has_the_version_alone() {
    let dir = repository();
    tag(dir.path(), "1.2.3");
    assert_eq!(build::version_of(dir.path(), "1.2.3"), "1.2.3");
}

#[test]
fn a_later_build_counts_the_commits_since_the_tag() {
    let dir = repository();
    let root = dir.path();
    tag(root, "1.2.3");
    commit(root);
    commit(root);
    let expected = format!("1.2.3+2.g{}", hash(root));
    assert_eq!(build::version_of(root, "1.2.3"), expected);
}

/// So it is between the change of the version and its tag, and in a shallow clone.
#[test]
fn a_build_without_the_tag_of_its_version_names_the_commit() {
    let dir = repository();
    let root = dir.path();
    tag(root, "1.2.2");
    let expected = format!("1.2.3+g{}", hash(root));
    assert_eq!(build::version_of(root, "1.2.3"), expected);
}

#[test]
fn changed_sources_are_told() {
    let dir = repository();
    let root = dir.path();
    fs::write(root.join("crates/shell/src/main.rs"), "second\n").expect("a file is written");
    let hash = hash(root);
    assert_eq!(
        build::version_of(root, "1.2.3"),
        format!("1.2.3+g{hash}.dirty")
    );
    tag(root, "1.2.3");
    assert_eq!(
        build::version_of(root, "1.2.3"),
        format!("1.2.3+0.g{hash}.dirty")
    );
}

#[test]
fn a_change_that_is_not_built_is_not_told() {
    let dir = repository();
    let root = dir.path();
    tag(root, "1.2.3");
    fs::write(root.join("README.md"), "second\n").expect("a file is written");
    assert_eq!(build::version_of(root, "1.2.3"), "1.2.3");
}

#[test]
fn sources_without_a_repository_have_the_version_alone() {
    let dir = tempfile::tempdir().expect("a directory is made");
    sources(dir.path());
    assert_eq!(build::version_of(dir.path(), "1.2.3"), "1.2.3");
}

/// As when the archive of a release is unpacked in the repository of a package.
#[test]
fn a_repository_around_the_sources_is_not_theirs() {
    let dir = repository();
    let inner = dir.path().join("unpacked");
    sources(&inner);
    assert_eq!(build::version_of(&inner, "1.2.3"), "1.2.3");
}

/// Cargo goes by these files: if none of them changes, the build keeps the old version.
#[test]
fn a_commit_changes_a_watched_file_with_and_without_a_log() {
    let dir = repository();
    let root = dir.path();
    let watched = |name: &str| {
        let path = root.join(".git").join(name);
        build::git_state(root).contains(&path)
    };
    assert!(watched("HEAD") && watched("refs/tags") && watched("logs/HEAD"));
    assert!(!watched("refs/heads"));
    fs::remove_file(root.join(".git/logs/HEAD")).expect("there is a log");
    assert!(watched("refs/heads") && !watched("logs/HEAD"));
}
