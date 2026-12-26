//! Pathname expansion against a directory made for the test.

use std::fs;
use std::path::{Path, PathBuf};

use ponsh_pattern::{GlobOptions, glob};

/// A directory under the system's temporary directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("ponsh-glob-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        for file in [
            "a.txt",
            "b.txt",
            "c.md",
            ".hidden",
            "sub/d.txt",
            "sub/deep/e.txt",
            "we[ird",
        ] {
            let file = path.join(file);
            fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
            fs::write(file, "").expect("a file");
        }
        Scratch(path)
    }

    /// Expands `pattern` below the directory and returns the matches relative to it.
    fn glob(&self, pattern: &str, options: GlobOptions) -> Vec<String> {
        let root = self.0.to_str().expect("a UTF-8 path");
        glob(format!("{root}/{pattern}").as_bytes(), options)
            .into_iter()
            .map(|path| {
                let path = String::from_utf8(path).expect("UTF-8 names");
                path.strip_prefix(root).expect("a path below the root")[1..].to_owned()
            })
            .collect()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn patterns_expand_to_sorted_names() {
    let scratch = Scratch::new("sorted");
    let options = GlobOptions::default();
    assert_eq!(scratch.glob("*.txt", options), ["a.txt", "b.txt"]);
    assert_eq!(scratch.glob("?.*", options), ["a.txt", "b.txt", "c.md"]);
    assert_eq!(scratch.glob("*/*.txt", options), ["sub/d.txt"]);
    assert_eq!(scratch.glob("s*/", options), ["sub/"]);
    assert_eq!(scratch.glob("we\\[*", options), ["we[ird"]);
    assert_eq!(scratch.glob("*.none", options), Vec::<String>::new());
}

#[test]
fn dotfiles_need_an_explicit_dot() {
    let scratch = Scratch::new("dot");
    let mut options = GlobOptions::default();
    assert_eq!(
        scratch.glob("*", options),
        ["a.txt", "b.txt", "c.md", "sub", "we[ird"]
    );
    assert_eq!(scratch.glob(".h*", options), [".hidden"]);
    options.dotfiles = true;
    assert!(scratch.glob("*", options).contains(&".hidden".to_owned()));
}

#[test]
fn double_star_descends_when_enabled() {
    let scratch = Scratch::new("recursive");
    let mut options = GlobOptions::default();
    assert_eq!(scratch.glob("**/*.txt", options), ["sub/d.txt"]);
    options.recursive = true;
    assert_eq!(
        scratch.glob("**/*.txt", options),
        ["a.txt", "b.txt", "sub/d.txt", "sub/deep/e.txt"]
    );
    // As in bash, the directory itself is the first match of a final `**`.
    assert_eq!(
        scratch.glob("sub/**", options),
        ["sub/", "sub/d.txt", "sub/deep", "sub/deep/e.txt"]
    );
}

#[test]
fn an_absolute_pattern_keeps_its_slash() {
    let found = glob(b"/et[c]", GlobOptions::default());
    assert_eq!(found, [b"/etc".to_vec()]);
    assert!(Path::new("/etc").is_dir());
}
