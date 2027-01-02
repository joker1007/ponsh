//! Tells the shell which commit it is built from, for `ponsh --version`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let version = env::var("CARGO_PKG_VERSION").expect("cargo sets the version");
    let package = env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets the directory");
    let root = Path::new(&package).join("../..");

    for path in sources(&root).into_iter().chain(git_state(&root)) {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    println!(
        "cargo::rustc-env=PONSH_BUILD_VERSION={}",
        version_of(&root, &version)
    );
}

/// The version of a build of the sources in `root`: `version` alone for the commit with
/// the tag of that name, and if git knows nothing of them. Otherwise what sets the build
/// apart follows as semver's build metadata: `0.1.0+12.gd9f6d08.dirty`.
#[must_use]
pub fn version_of(root: &Path, version: &str) -> String {
    if !is_repository(root) {
        return version.to_owned();
    }
    // `0.1.0-12-gd9f6d08`, or `d9f6d08` if the tag is not among the ancestors.
    let tag = format!("--match={version}");
    let Some(described) = git(root, &["describe", "--always", "--long", &tag]) else {
        return version.to_owned();
    };
    let dirty = is_changed(root);
    let since_tag = described
        .strip_prefix(version)
        .and_then(|rest| rest.strip_prefix('-'));
    let build = match since_tag {
        Some(rest) if rest.starts_with("0-") && !dirty => return version.to_owned(),
        Some(rest) => rest.replace('-', "."),
        None => format!("g{described}"),
    };
    let dirty = if dirty { ".dirty" } else { "" };
    format!("{version}+{build}{dirty}")
}

/// Whether `root` is the top of a repository, and not just somewhere inside one.
fn is_repository(root: &Path) -> bool {
    let top = git(root, &["rev-parse", "--show-toplevel"]);
    top.is_some_and(|top| {
        let same = fs::canonicalize(top).ok().zip(fs::canonicalize(root).ok());
        same.is_some_and(|(top, root)| top == root)
    })
}

/// Whether a file that the shell is built from differs from the commit.
fn is_changed(root: &Path) -> bool {
    let mut command = git_command(root);
    command.args(["diff", "--quiet", "HEAD", "--"]);
    let status = command.args(sources(root)).status();
    !status.is_ok_and(|status| status.success())
}

/// What the shell is built from. The tests and the corpus of the fuzzer are not.
fn sources(root: &Path) -> Vec<PathBuf> {
    // `help` shows parts of the manual page, which the shell has in it.
    let mut paths = vec![
        root.join("Cargo.toml"),
        root.join("Cargo.lock"),
        root.join("crates/ponsh/build.rs"),
        root.join("docs/man/ponshbuiltins.md"),
    ];
    for package in fs::read_dir(root.join("crates"))
        .into_iter()
        .flatten()
        .flatten()
    {
        paths.push(package.path().join("Cargo.toml"));
        paths.push(package.path().join("src"));
    }
    // Cargo would run this each time for a file that is not there.
    paths.retain(|path| path.exists());
    paths.sort();
    paths
}

/// The files that change when there is another commit or tag.
#[must_use]
pub fn git_state(root: &Path) -> Vec<PathBuf> {
    if !is_repository(root) {
        return Vec::new();
    }
    let existing = |name: &&str| {
        let path = root.join(git(root, &["rev-parse", "--git-path", name])?);
        path.exists().then_some(path)
    };
    // The log of HEAD grows with each commit, where HEAD itself goes on naming the branch.
    // The branches stand in for a log that is turned off; they change with the commits of
    // other worktrees too.
    let commits = ["logs/HEAD", "refs/heads"].iter().find_map(existing);
    ["HEAD", "refs/tags", "packed-refs", "reftable", "shallow"]
        .iter()
        .filter_map(existing)
        .chain(commits)
        .collect()
}

/// What `git` with `args` writes, or nothing if it fails or is not installed.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = git_command(root).args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| text.trim_end().to_owned())
}

/// A `git` that works on the repository `root` is in. In a hook the environment names the
/// repository of the hook, which is not to be asked, and by the tests not to be changed.
#[must_use]
pub fn git_command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(root);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
    ] {
        command.env_remove(name);
    }
    // So that a look at the files does not lock the index of somebody at work.
    command.env("GIT_OPTIONAL_LOCKS", "0");
    command
}
