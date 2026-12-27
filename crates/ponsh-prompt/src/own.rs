//! What some modules of starship show, worked out by the shell.
//!
//! The shell works out the text only: the directory, the name of the branch. The colors
//! and symbols that starship puts around it are taken from what starship drew, so a text
//! that starship would have written otherwise is never shown in its place for long.

use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::ops::Range;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ponsh_sys::Access;

use crate::Facts;
use crate::toml::Settings;

/// The shortest time of a command that starship shows, unless its configuration says.
const SHOWN_FROM: i64 = 2000;

/// The largest file of packed references that is searched at a prompt.
const MOST_PACKED: u64 = 1 << 20;

/// A module whose text the shell works out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Module {
    /// The directory.
    Path {
        /// How many of the last parts of the path are shown; zero for all of them.
        length: usize,
        /// Whether the path starts at the directory of the repository.
        to_repository: bool,
        /// What stands for the home directory.
        home: String,
        /// What stands before a path that is not shown whole.
        cut: String,
    },
    /// The branch that is checked out.
    Branch,
    /// The commit that is checked out.
    Commit {
        /// How many digits of its name are shown.
        length: usize,
        /// Whether it is shown only when no branch is checked out.
        only_detached: bool,
    },
    /// How long the last command ran.
    Duration {
        /// The shortest time that is shown.
        from: Duration,
        /// Whether the milliseconds are shown.
        millis: bool,
    },
}

impl Module {
    /// The module called `name`, if the shell can work out its text under `settings`.
    pub(crate) fn of(name: &str, settings: &Settings) -> Option<Module> {
        // A table written in one line is not looked into.
        if settings.is_set(name) {
            return None;
        }
        let key = |option: &str| format!("{name}.{option}");
        let unset = |options: &[&str]| options.iter().all(|option| !settings.has(&key(option)));
        match name {
            "directory" => {
                let plain = unset(&[
                    "substitutions",
                    "fish_style_pwd_dir_length",
                    "repo_root_style",
                    "before_repo_root_style",
                    "use_logical_path",
                    "use_os_path_sep",
                ]);
                let length = settings.integer(&key("truncation_length"), 3)?;
                plain.then_some(Module::Path {
                    length: usize::try_from(length).ok()?,
                    to_repository: settings.flag(&key("truncate_to_repo"), true)?,
                    home: settings.text(&key("home_symbol"), "~")?.to_owned(),
                    cut: settings.text(&key("truncation_symbol"), "")?.to_owned(),
                })
            }
            "git_branch" => unset(&["truncation_length", "ignore_branches", "always_show_remote"])
                .then_some(Module::Branch),
            "git_commit" => {
                let length = settings.integer(&key("commit_hash_length"), 7)?;
                Some(Module::Commit {
                    length: usize::try_from(length).ok()?,
                    only_detached: settings.flag(&key("only_detached"), true)?,
                })
            }
            "cmd_duration" => {
                let from = settings.integer(&key("min_time"), SHOWN_FROM)?;
                Some(Module::Duration {
                    from: Duration::from_millis(u64::try_from(from).ok()?),
                    millis: settings.flag(&key("show_milliseconds"), false)?,
                })
            }
            _ => None,
        }
    }

    /// What the module shows in `scene` after a command that `facts` tells of. `None` if
    /// the shell cannot tell.
    pub(crate) fn shown(&self, scene: &Scene, facts: &Facts<'_>) -> Option<Shown> {
        let text = |text: String| Shown::Text { text, frame: 0 };
        match self {
            Module::Path { .. } => Some(Shown::Text {
                text: self.path(scene)?,
                // A directory that cannot be written to has a mark after it.
                frame: u8::from(!scene.writable),
            }),
            Module::Branch => match &scene.git {
                Git::Absent => Some(Shown::Nothing),
                Git::Present(Repository {
                    head: Head::Branch { name, .. },
                    ..
                }) => Some(text(name.clone())),
                Git::Present(_) | Git::Unclear => None,
            },
            Module::Commit {
                length,
                only_detached,
            } => {
                let hash = match &scene.git {
                    Git::Absent => return Some(Shown::Nothing),
                    Git::Unclear => return None,
                    Git::Present(Repository {
                        head: Head::Branch { .. },
                        ..
                    }) if *only_detached => return Some(Shown::Nothing),
                    Git::Present(Repository {
                        head: Head::Branch { hash, .. },
                        ..
                    }) => hash.as_ref()?,
                    Git::Present(Repository {
                        head: Head::Detached(hash),
                        ..
                    }) => hash,
                };
                Some(text(hash.get(..*length)?.to_owned()))
            }
            Module::Duration { from, millis } => Some(match facts.duration {
                Some(duration) if duration >= *from => text(time_taken(duration, *millis)),
                _ => Shown::Nothing,
            }),
        }
    }

    /// The directory of `scene` as the directory module writes it.
    fn path(&self, scene: &Scene) -> Option<String> {
        let Module::Path {
            length,
            to_repository,
            home,
            cut,
        } = self
        else {
            return None;
        };
        let directory = scene.directory.as_str();
        if !directory.starts_with('/') {
            return None;
        }
        let at_home = scene
            .home
            .as_deref()
            .map(|at_home| at_home.trim_end_matches('/'));
        if at_home == Some("") {
            // A home directory that is the root, or none: starship has rules of its own.
            return None;
        }
        let from_repository = match &scene.git {
            Git::Unclear if *to_repository => return None,
            // A repository in the home directory itself does not count.
            Git::Present(repository)
                if *to_repository && at_home != Some(repository.root.as_str()) =>
            {
                let root = repository.root.as_str();
                let (_, name) = root.rsplit_once('/')?;
                (!name.is_empty()).then(|| format!("{name}{}", &directory[root.len()..]))
            }
            _ => None,
        };
        let path = from_repository.unwrap_or_else(|| {
            let below_home = at_home.and_then(|at_home| {
                let below = directory.strip_prefix(at_home)?;
                (below.is_empty() || below.starts_with('/')).then_some(below)
            });
            match below_home {
                Some(below) => format!("{home}{below}"),
                None => directory.to_owned(),
            }
        });
        let parts: Vec<&str> = path.strip_prefix('/').unwrap_or(&path).split('/').collect();
        let shown = if *length == 0 || parts.len() <= *length {
            path
        } else {
            parts[parts.len() - length..].join("/")
        };
        // A path that starts neither at the root nor at the home directory has parts
        // left out before it.
        let whole = shown.starts_with('/') || shown.starts_with(home.as_str());
        Some(if whole {
            shown
        } else {
            format!("{cut}{shown}")
        })
    }
}

/// How starship writes the time that a command took.
fn time_taken(duration: Duration, millis: bool) -> String {
    use std::fmt::Write as _;

    let raw = duration.as_millis();
    if raw < 1000 && !millis {
        return "0s".to_owned();
    }
    let seconds = raw / 1000;
    let parts = [
        (seconds / 86400, 'd'),
        (seconds / 3600 % 24, 'h'),
        (seconds / 60 % 60, 'm'),
        (seconds % 60, 's'),
    ];
    let mut taken = String::new();
    // From the first unit that is not zero on, every unit is written.
    for (count, unit) in parts {
        if count > 0 || !taken.is_empty() {
            let _ = write!(taken, "{count}{unit}");
        }
    }
    if millis {
        let _ = write!(taken, "{}ms", raw % 1000);
    }
    taken
}

/// What a module shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shown {
    /// The module draws nothing.
    Nothing,
    Text {
        text: String,
        /// Which of the surroundings that the module has for its text these are.
        frame: u8,
    },
}

/// Where the shell is, as far as the modules need it.
#[derive(Debug, Default)]
pub(crate) struct Scene {
    /// The directory, as the shell names it.
    directory: String,
    home: Option<String>,
    writable: bool,
    git: Git,
}

/// What is known of the repository that a directory is in.
#[derive(Debug, Default)]
enum Git {
    /// The directory is in none.
    Absent,
    /// It may be in one that the shell does not understand.
    #[default]
    Unclear,
    Present(Repository),
}

#[derive(Debug)]
struct Repository {
    /// The directory that is checked out into, as the shell names it.
    root: String,
    head: Head,
}

/// What is checked out.
#[derive(Debug)]
enum Head {
    Branch {
        name: String,
        /// The name of its commit; none if the branch has no commit yet, or if the shell
        /// does not find it.
        hash: Option<String>,
    },
    /// A commit, by its name.
    Detached(String),
}

impl Scene {
    /// The scene that the variables in `environment` tell of.
    pub(crate) fn of(environment: &[(OsString, OsString)]) -> Scene {
        let variable = |name: &str| {
            let found = environment.iter().find(|(key, _)| key == name);
            found.map(|(_, value)| value.as_os_str())
        };
        let text = |name: &str| variable(name).and_then(OsStr::to_str).map(str::to_owned);
        let Some(directory) = text("PWD") else {
            return Scene::default();
        };
        let writable = CString::new(directory.as_bytes())
            .is_ok_and(|path| ponsh_sys::can_access(&path, Access::Write));
        // Git can be told to look elsewhere than above the directory.
        let elsewhere = ["GIT_DIR", "GIT_WORK_TREE"]
            .iter()
            .any(|name| variable(name).is_some());
        let git = if elsewhere {
            Git::Unclear
        } else {
            Git::of(&directory)
        };
        Scene {
            home: text("HOME"),
            writable,
            git,
            directory,
        }
    }
}

/// The longest file of git that is read whole: a name of a commit or of a place.
const MOST_READ: u64 = 4096;

/// Reads a small file. Not what is no file: a pipe by the name of one would never end.
fn small(path: &Path) -> Option<String> {
    let about = fs::metadata(path).ok()?;
    (about.is_file() && about.len() <= MOST_READ)
        .then(|| fs::read_to_string(path).ok())
        .flatten()
}

impl Git {
    /// Looks for the repository that `directory` is in.
    fn of(directory: &str) -> Git {
        // Git looks above the place that a link leads to, not above the link.
        let direct = fs::canonicalize(directory).is_ok_and(|real| real == Path::new(directory));
        if !direct {
            return Git::Unclear;
        }
        for root in Path::new(directory).ancestors() {
            // A repository without a working tree.
            if root.join("HEAD").is_file() && root.join("objects").is_dir() {
                return Git::Unclear;
            }
            let dot = root.join(".git");
            let Ok(about) = fs::metadata(&dot) else {
                continue;
            };
            let found = || {
                let data = if about.is_dir() {
                    dot
                } else {
                    // A working tree apart from its repository names where that is.
                    let named = small(&dot)?;
                    root.join(named.strip_prefix("gitdir:")?.trim())
                };
                Some(Repository {
                    root: root.to_str()?.to_owned(),
                    head: Head::of(&data)?,
                })
            };
            return found().map_or(Git::Unclear, Git::Present);
        }
        Git::Absent
    }
}

impl Head {
    /// Reads what is checked out from the files of git in `data`.
    fn of(data: &Path) -> Option<Head> {
        let head = small(&data.join("HEAD"))?;
        let head = head.trim();
        let Some(reference) = head.strip_prefix("ref:") else {
            return is_hash(head).then(|| Head::Detached(head.to_owned()));
        };
        let reference = reference.trim();
        let name = reference.strip_prefix("refs/heads/")?;
        // The branches of a working tree apart from its repository are kept with those
        // of the repository.
        let common = small(&data.join("commondir"))
            .map_or_else(|| data.to_owned(), |common| data.join(common.trim()));
        // References kept in tables are not read, and the name in HEAD is not theirs.
        if common.join("reftable").exists() {
            return None;
        }
        Some(Head::Branch {
            name: name.to_owned(),
            hash: hash_of(&common, reference),
        })
    }
}

fn is_hash(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The name of the commit that `reference` points to in the repository at `common`.
fn hash_of(common: &Path, reference: &str) -> Option<String> {
    let loose = common.join(reference);
    if loose.exists() {
        let loose = small(&loose)?;
        let loose = loose.trim();
        return is_hash(loose).then(|| loose.to_owned());
    }
    let packed: PathBuf = common.join("packed-refs");
    if fs::metadata(&packed).ok()?.len() > MOST_PACKED {
        return None;
    }
    let packed = fs::read(&packed).ok()?;
    let line = packed.split(|&byte| byte == b'\n').find(|line| {
        line.strip_suffix(reference.as_bytes())
            .is_some_and(|rest| rest.ends_with(b" "))
    })?;
    let hash = OsStr::from_bytes(&line[..line.len() - reference.len() - 1]).to_str()?;
    is_hash(hash).then(|| hash.to_owned())
}

/// Finds `text` in `field`, which a module drew, where it is to be seen: not in the codes
/// that set the colors. Returns what stands before and after the last place.
pub(crate) fn around<'f>(field: &'f str, text: &str) -> Option<(&'f str, &'f str)> {
    if text.is_empty() {
        return None;
    }
    let codes = codes(field);
    let seen = |at: usize| {
        let end = at + text.len();
        codes.iter().all(|code| code.end <= at || end <= code.start)
    };
    let (at, _) = field.rmatch_indices(text).find(|(at, _)| seen(*at))?;
    Some((&field[..at], &field[at + text.len()..]))
}

/// Where the codes for the terminal are in `field`.
fn codes(field: &str) -> Vec<Range<usize>> {
    let bytes = field.as_bytes();
    let mut codes = Vec::new();
    let mut at = 0;
    while let Some(start) = bytes[at..].iter().position(|&byte| byte == 0x1b) {
        let start = at + start;
        let rest = &bytes[start + 1..];
        let length = match rest.first() {
            // Parameters, and a letter that ends them.
            Some(b'[') => rest[1..]
                .iter()
                .position(|byte| (0x40..=0x7e).contains(byte))
                .map_or(rest.len(), |end| end + 2),
            // A string for the terminal, up to a bell or to the code that ends a string.
            Some(b']') => (1..rest.len())
                .find(|&end| rest[end] == 0x07 || (rest[end] == b'\\' && rest[end - 1] == 0x1b))
                .map_or(rest.len(), |end| end + 1),
            Some(_) => 1,
            None => 0,
        };
        at = start + 1 + length;
        codes.push(start..at);
    }
    codes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(text: &str) -> Settings {
        Settings::read(text).expect("this is TOML")
    }

    fn scene(directory: &str, home: &str, git: Git) -> Scene {
        Scene {
            directory: directory.to_owned(),
            home: Some(home.to_owned()),
            writable: true,
            git,
        }
    }

    fn repository(root: &str) -> Git {
        Git::Present(Repository {
            root: root.to_owned(),
            head: Head::Detached("0".repeat(40)),
        })
    }

    #[test]
    fn the_directory_is_written_the_way_starship_writes_it() {
        let module = Module::of("directory", &settings("")).expect("the directory is known");
        let path = |directory: &str, git: Git| module.path(&scene(directory, "/home/me", git));
        let none = || Git::Absent;
        assert_eq!(path("/", none()).as_deref(), Some("/"));
        assert_eq!(
            path("/usr/share/doc", none()).as_deref(),
            Some("/usr/share/doc")
        );
        assert_eq!(
            path("/usr/share/doc/bash", none()).as_deref(),
            Some("share/doc/bash")
        );
        assert_eq!(path("/home/me", none()).as_deref(), Some("~"));
        assert_eq!(path("/home/me/a/b", none()).as_deref(), Some("~/a/b"));
        assert_eq!(path("/home/me/a/b/c", none()).as_deref(), Some("a/b/c"));
        assert_eq!(
            path("/home/meow/a", none()).as_deref(),
            Some("/home/meow/a")
        );
        // In a repository the path starts at its directory.
        let inside = || repository("/home/me/src/tool");
        assert_eq!(path("/home/me/src/tool", inside()).as_deref(), Some("tool"));
        assert_eq!(
            path("/home/me/src/tool/a/b", inside()).as_deref(),
            Some("tool/a/b")
        );
        assert_eq!(
            path("/home/me/src/tool/a/b/c", inside()).as_deref(),
            Some("a/b/c")
        );
        assert_eq!(path("/home/me", Git::Unclear), None);
        assert_eq!(path("relative", none()), None);

        let chosen = settings(
            "[directory]\ntruncation_length = 2\ntruncate_to_repo = false\nhome_symbol = 'HOME'\ntruncation_symbol = '…/'\n",
        );
        let module = Module::of("directory", &chosen).expect("the directory is known");
        let path = |directory: &str, git: Git| module.path(&scene(directory, "/home/me/", git));
        assert_eq!(path("/home/me/src", inside()).as_deref(), Some("HOME/src"));
        assert_eq!(
            path("/home/me/src/tool/a", inside()).as_deref(),
            Some("…/tool/a")
        );
        assert_eq!(
            path("/home/me/src", Git::Unclear).as_deref(),
            Some("HOME/src")
        );
        let whole = settings("directory.truncation_length = 0\n");
        let module = Module::of("directory", &whole).expect("the directory is known");
        let shown = module.path(&scene("/home/me/a/b/c/d", "/home/me", Git::Absent));
        assert_eq!(shown.as_deref(), Some("~/a/b/c/d"));
    }

    #[test]
    fn modules_with_settings_the_shell_does_not_follow_are_left_alone() {
        for (name, text) in [
            ("directory", "[directory.substitutions]\n'~/src' = 'S'\n"),
            ("directory", "[directory]\nfish_style_pwd_dir_length = 1\n"),
            ("directory", "[directory]\nrepo_root_style = 'bold'\n"),
            ("directory", "[directory]\ntruncation_length = 'three'\n"),
            ("directory", "directory = { truncation_length = 1 }\n"),
            ("git_branch", "[git_branch]\nignore_branches = ['main']\n"),
            ("git_branch", "[git_branch]\nalways_show_remote = true\n"),
            ("git_commit", "[git_commit]\ncommit_hash_length = -1\n"),
            ("cmd_duration", "cmd_duration = { min_time = 500 }\n"),
            ("rust", ""),
        ] {
            assert_eq!(Module::of(name, &settings(text)), None, "{name}: {text}");
        }
        let styled = settings(
            "[git_branch]\nsymbol = 'B '\nstyle = 'bold'\n[cmd_duration]\nmin_time = 500\n",
        );
        assert_eq!(Module::of("git_branch", &styled), Some(Module::Branch));
        assert_eq!(
            Module::of("cmd_duration", &styled),
            Some(Module::Duration {
                from: Duration::from_millis(500),
                millis: false
            })
        );
    }

    #[test]
    fn the_time_a_command_took_is_written_the_way_starship_writes_it() {
        let taken = |millis: u64| time_taken(Duration::from_millis(millis), false);
        assert_eq!(taken(1), "0s");
        assert_eq!(taken(999), "0s");
        assert_eq!(taken(1000), "1s");
        assert_eq!(taken(60_000), "1m0s");
        assert_eq!(taken(3_600_000), "1h0m0s");
        assert_eq!(taken(3_723_000), "1h2m3s");
        assert_eq!(taken(90_061_001), "1d1h1m1s");
        let exact = |millis: u64| time_taken(Duration::from_millis(millis), true);
        assert_eq!(exact(999), "999ms");
        assert_eq!(exact(61_005), "1m1s5ms");
    }

    fn facts(environment: &[(OsString, OsString)]) -> Facts<'_> {
        Facts {
            status: 0,
            pipestatus: &[],
            duration: None,
            jobs: 0,
            columns: 80,
            environment,
        }
    }

    /// Writes the files of a repository whose `HEAD` holds `head` into `data`.
    fn write_git(data: &Path, head: &str) {
        fs::create_dir_all(data.join("refs/heads/topic"))
            .expect("the scratch directory is writable");
        fs::write(data.join("HEAD"), head).expect("the scratch directory is writable");
    }

    #[test]
    fn what_is_checked_out_is_read_from_the_files_of_git() {
        let scratch = tempfile::tempdir().expect("a scratch directory");
        // Git looks above the directory itself, not above a link to it.
        let base = scratch
            .path()
            .canonicalize()
            .expect("the directory is there");
        let root = base.as_path().join("tool");
        let below = root.join("src/deep");
        fs::create_dir_all(&below).expect("the scratch directory is writable");
        let environment = |directory: &Path| -> Vec<(OsString, OsString)> {
            vec![
                ("PWD".into(), directory.into()),
                ("HOME".into(), base.as_path().into()),
            ]
        };
        let commit = Module::Commit {
            length: 7,
            only_detached: false,
        };
        let shown = |module: &Module, directory: &Path| {
            let environment = environment(directory);
            module.shown(&Scene::of(&environment), &facts(&environment))
        };
        let text = |text: &str| {
            Some(Shown::Text {
                text: text.to_owned(),
                frame: 0,
            })
        };

        // No repository.
        assert_eq!(shown(&Module::Branch, &below), Some(Shown::Nothing));
        assert_eq!(shown(&commit, &below), Some(Shown::Nothing));

        // A branch without a commit, then with one, then with one that is packed.
        let data = root.join(".git");
        write_git(&data, "ref: refs/heads/topic/new\n");
        assert_eq!(shown(&Module::Branch, &below), text("topic/new"));
        assert_eq!(shown(&commit, &below), None);
        let first = "1234567890abcdef1234567890abcdef12345678";
        fs::write(data.join("refs/heads/topic/new"), format!("{first}\n")).expect("writable");
        assert_eq!(shown(&commit, &below), text("1234567"));
        let only_detached = Module::Commit {
            length: 7,
            only_detached: true,
        };
        assert_eq!(shown(&only_detached, &below), Some(Shown::Nothing));
        fs::remove_file(data.join("refs/heads/topic/new")).expect("the file is there");
        let second = "abcdef7890abcdef1234567890abcdef12345678";
        let packed = format!(
            "# pack-refs with: peeled fully-peeled sorted\n{first} refs/heads/other/topic/new\n{second} refs/heads/topic/new\n{first} refs/tags/v1\n"
        );
        fs::write(data.join("packed-refs"), packed).expect("writable");
        assert_eq!(shown(&commit, &below), text("abcdef7"));

        // A commit without a branch.
        write_git(&data, &format!("{second}\n"));
        assert_eq!(shown(&Module::Branch, &below), None);
        assert_eq!(shown(&only_detached, &below), text("abcdef7"));

        // A working tree apart from its repository.
        let tree = base.as_path().join("tree");
        let apart = data.join("worktrees/tree");
        fs::create_dir_all(&tree).expect("writable");
        write_git(&apart, "ref: refs/heads/side\n");
        fs::write(apart.join("commondir"), "../..\n").expect("writable");
        fs::write(data.join("refs/heads/side"), first).expect("writable");
        fs::write(tree.join(".git"), format!("gitdir: {}\n", apart.display())).expect("writable");
        assert_eq!(shown(&Module::Branch, &tree), text("side"));
        assert_eq!(shown(&commit, &tree), text("1234567"));

        // Files that are not understood.
        fs::write(tree.join(".git"), "something else\n").expect("writable");
        assert_eq!(shown(&Module::Branch, &tree), None);
        let mut elsewhere = environment(&below);
        elsewhere.push(("GIT_DIR".into(), "/somewhere".into()));
        let scene = Scene::of(&elsewhere);
        assert_eq!(Module::Branch.shown(&scene, &facts(&elsewhere)), None);

        // The directory, with the mark of one that cannot be written to.
        let directory = Module::of("directory", &settings("")).expect("the directory is known");
        write_git(&data, "ref: refs/heads/main\n");
        assert_eq!(shown(&directory, &below), text("tool/src/deep"));
    }

    #[test]
    fn the_directory_has_the_marks_that_starship_gives_it() {
        let module = Module::of("directory", &settings("")).expect("the directory is known");
        // A repository in the home directory is no place to start from.
        let at_home = || repository("/home/me");
        let path = |directory: &str, git: Git| module.path(&scene(directory, "/home/me", git));
        assert_eq!(path("/home/me", at_home()).as_deref(), Some("~"));
        assert_eq!(path("/home/me/a", at_home()).as_deref(), Some("~/a"));

        // A path that starts in a repository has the mark of one that is cut.
        let marked = settings("directory.truncation_symbol = '…/'\n");
        let module = Module::of("directory", &marked).expect("the directory is known");
        let path = |directory: &str, git: Git| module.path(&scene(directory, "/home/me", git));
        let inside = || repository("/home/me/src/tool");
        assert_eq!(
            path("/home/me/src/tool/a", inside()).as_deref(),
            Some("…/tool/a")
        );
        assert_eq!(
            path("/usr/share/doc/bash", Git::Absent).as_deref(),
            Some("…/share/doc/bash")
        );
        assert_eq!(
            path("/usr/share", Git::Absent).as_deref(),
            Some("/usr/share")
        );
        assert_eq!(path("/home/me/a", Git::Absent).as_deref(), Some("~/a"));

        // The rules for a home directory that is the root are left to starship.
        assert_eq!(module.path(&scene("/usr", "/", Git::Absent)), None);
    }

    #[test]
    fn repositories_that_are_not_understood_are_left_alone() {
        let scratch = tempfile::tempdir().expect("a scratch directory");
        let scratch = scratch
            .path()
            .canonicalize()
            .expect("the directory is there");
        let branch = |directory: &Path| {
            let environment: Vec<(OsString, OsString)> = vec![("PWD".into(), directory.into())];
            Module::Branch.shown(&Scene::of(&environment), &facts(&environment))
        };
        let named = |name: &str| {
            Some(Shown::Text {
                text: name.to_owned(),
                frame: 0,
            })
        };
        let root = scratch.join("tool");
        let below = root.join("src");
        fs::create_dir_all(&below).expect("writable");
        write_git(&root.join(".git"), "ref: refs/heads/main\n");
        assert_eq!(branch(&below), named("main"));

        // References in tables.
        fs::create_dir_all(root.join(".git/reftable")).expect("writable");
        assert_eq!(branch(&below), None);
        fs::remove_dir(root.join(".git/reftable")).expect("the directory is there");
        // A directory that is reached through a link.
        let link = scratch.join("link");
        std::os::unix::fs::symlink(&below, &link).expect("writable");
        assert_eq!(branch(&link), None);
        // A repository without a working tree.
        let bare = scratch.join("bare.git");
        write_git(&bare, "ref: refs/heads/main\n");
        fs::create_dir_all(bare.join("objects")).expect("writable");
        assert_eq!(branch(&bare.join("refs")), None);
        // What is no file: reading it would never end.
        let endless = scratch.join("endless");
        fs::create_dir_all(&endless).expect("writable");
        std::os::unix::fs::symlink("/dev/zero", endless.join(".git")).expect("writable");
        assert_eq!(branch(&endless), None);
    }

    #[test]
    fn a_text_is_found_where_it_is_seen() {
        let link = "\x1b]8;;http://main\x1b\\main\x1b]8;;\x1b\\";
        assert_eq!(
            around(link, "main"),
            Some(("\x1b]8;;http://main\x1b\\", "\x1b]8;;\x1b\\"))
        );
        assert_eq!(
            around("on \x1b[1;35mmain\x1b[0m ", "main"),
            Some(("on \x1b[1;35m", "\x1b[0m "))
        );
        // Not in the codes for the colors, and at its last place.
        assert_eq!(
            around("\x1b[1;35m35\x1b[0m", "35"),
            Some(("\x1b[1;35m", "\x1b[0m"))
        );
        assert_eq!(
            around("\x1b[35mm\x1b[0m", "m"),
            Some(("\x1b[35m", "\x1b[0m"))
        );
        assert_eq!(around("on on ", "on"), Some(("on ", " ")));
        assert_eq!(
            around("\x1b]8;;http://main\x07link\x1b]8;;\x07", "main"),
            None
        );
        assert_eq!(around("\x1b[35m", "35"), None);
        assert_eq!(around("text", ""), None);
        assert_eq!(around("ends in \x1b", "in"), Some(("ends ", " \x1b")));
    }
}
