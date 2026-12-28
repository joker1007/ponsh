//! What the shell has beyond bash for a configuration that comes from zsh, run as scripts.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

/// Runs `script` with `home` as the home and the working directory.
fn shell(home: &Path, script: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .current_dir(home)
        .output()
        .expect("ponsh starts")
}

/// What `script` writes to its output.
#[track_caller]
fn output(home: &Path, script: &str) -> String {
    let output = shell(home, script);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{script:?} failed: {errors}");
    String::from_utf8(output.stdout).expect("the output is text")
}

fn home() -> TempDir {
    tempfile::tempdir().expect("a scratch directory")
}

#[test]
fn path_takes_the_directories_that_exist_once_each() {
    let home = home();
    std::fs::create_dir_all(home.path().join("bin")).expect("the scratch directory can be written");
    let script = "PATH=/usr/bin:/bin:/usr/bin; path prepend ~/bin /nonexistent /bin; echo \"$PATH\"; \
                  path append /usr/sbin /usr/bin; path remove /bin; path; path dedup; echo \"$PATH\"";
    let home_bin = home.path().join("bin").display().to_string();
    assert_eq!(
        output(home.path(), script),
        format!(
            "{home_bin}:/bin:/usr/bin\n{home_bin}\n/usr/bin\n/usr/sbin\n{home_bin}:/usr/bin:/usr/sbin\n"
        )
    );
    let wrong = shell(home.path(), "path sideways /bin");
    assert_eq!(wrong.status.code(), Some(2));
}

#[test]
fn the_output_of_a_command_is_kept_until_its_file_changes() {
    let home = home();
    let tool = home.path().join("tool");
    // The tool counts how often it runs, and says so in what it prints.
    let text = "#!/bin/sh\necho run >> \"$HOME/runs\"\necho \"FROM_TOOL=\\\"$*:$(wc -l < \"$HOME/runs\" | tr -d ' ')\\\"\"\n";
    std::fs::write(&tool, text).expect("the scratch directory can be written");
    let mut permissions = std::fs::metadata(&tool)
        .expect("the file is there")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&tool, permissions).expect("the file is ours");
    let run = |arguments: &str| {
        let script = format!("PATH=$HOME:$PATH; eval-cached tool {arguments}; echo \"$FROM_TOOL\"");
        output(home.path(), &script)
    };
    assert_eq!(run("a b"), "a b:1\n");
    assert_eq!(run("a b"), "a b:1\n", "the second time nothing runs");
    assert_eq!(run("c"), "c:2\n", "other arguments are another command");
    // A newer file is a newer tool.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let file = std::fs::File::options()
        .write(true)
        .open(&tool)
        .expect("the file is ours");
    file.set_modified(later).expect("the file is ours");
    // A file that is open for writing cannot be run.
    drop(file);
    assert_eq!(run("a b"), "a b:3\n");
    assert_eq!(run("a b"), "a b:3\n");
    output(home.path(), "eval-cached --clear");
    assert_eq!(run("a b"), "a b:4\n");
    let missing = shell(home.path(), "eval-cached no-such-tool");
    assert_eq!(missing.status.code(), Some(127));
    let failing = shell(home.path(), "eval-cached false; echo \"status=$?\"");
    assert_eq!(String::from_utf8_lossy(&failing.stdout), "status=1\n");
}

#[test]
fn what_others_could_have_written_is_not_read_back() {
    let home = home();
    let tool = home.path().join("tool");
    let text = "#!/bin/sh\necho run >> \"$HOME/runs\"\necho \"FROM_TOOL=$(wc -l < \"$HOME/runs\" | tr -d ' ')\"\n";
    std::fs::write(&tool, text).expect("the scratch directory can be written");
    let executable = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&tool, executable).expect("the file is there");
    let script = "PATH=$HOME:$PATH; eval-cached tool; echo \"$FROM_TOOL\"";
    assert_eq!(output(home.path(), script), "1\n");
    assert_eq!(output(home.path(), script), "1\n", "kept");
    let kept = home.path().join(".cache/ponsh/eval-cached");
    let mode = |path: &Path| {
        std::fs::metadata(path)
            .expect("it is there")
            .permissions()
            .mode()
    };
    assert_eq!(mode(&kept) & 0o077, 0, "the directory is the user's alone");
    // With the directory open to the group, what is in it could be anybody's.
    let open = std::fs::Permissions::from_mode(0o775);
    std::fs::set_permissions(&kept, open).expect("the directory is there");
    assert_eq!(output(home.path(), script), "2\n", "run again");
}

#[test]
fn a_shell_nobody_types_to_runs_what_is_put_off_at_once() {
    let home = home();
    let script = "defer -c 'x=1; echo hidden'; echo \"x=$x\"; defer -1 echo 'a  b'; \
                  defer echo quiet; f() { echo \"f:$1\"; }; zsh-defer -12 f 'c d'";
    assert_eq!(output(home.path(), script), "x=1\na  b\nf:c d\n");
    // The words are a command and its arguments, whatever they look like.
    let words = "defer if x; echo \"if:$?\"; alias g='echo alias'; g() { echo \"g:$1\"; }; \
                 defer -1 g y; defer -1 printf '%s\\n' A=b; defer -c ''; defer -1 -c 'echo end # said'";
    assert_eq!(output(home.path(), words), "if:127\ng:y\nA=b\nend\n");
    let wrong = shell(home.path(), "defer -x true");
    assert_eq!(wrong.status.code(), Some(2));
    let nothing = shell(home.path(), "defer");
    assert_eq!(nothing.status.code(), Some(2));
}

#[test]
fn choosing_the_keymap_keeps_what_is_bound() {
    let home = home();
    let script = "bindkey '\\ee' edit-command-line; bindkey -e; bindkey | grep -c -F '\"^[e\" edit-command-line'";
    assert_eq!(output(home.path(), script), "1\n");
}

#[test]
fn the_options_of_zsh_for_directories_are_taken() {
    let home = home();
    for name in ["a/b", "c"] {
        std::fs::create_dir_all(home.path().join(name))
            .expect("the scratch directory can be written");
    }
    let script = "setopt AUTO_PUSHD pushdminus pushd_ignore_dups; cd a; cd b; cd ../../c; cd -1; \
                  dirs; cd -2; dirs; cd +0; dirs; cd -9 2>/dev/null || echo none; \
                  setopt | grep pushd | tr '\\n' ' '; echo; unsetopt autopushd; cd /; dirs; \
                  setopt extended_glob; shopt -q extglob && echo extglob; setopt nosuch 2>/dev/null || echo unknown";
    assert_eq!(
        output(home.path(), script),
        "~/a/b ~/c ~/a ~\n~/a ~/a/b ~/c ~\n~ ~/a ~/a/b ~/c\nnone\n\
         autopushd pushdignoredups pushdminus \n/ ~/a ~/a/b ~/c\nextglob\nunknown\n"
    );
}

#[test]
fn the_options_of_zsh_for_the_history_and_others_change_what_the_shell_does() {
    let home = home();
    let script = "echo \"[${HISTCONTROL-unset}]\"; setopt | grep histignore | tr '\\n' ' '; echo; \
                  unsetopt hist_ignore_all_dups; setopt HIST_IGNORE_DUPS; echo \"[$HISTCONTROL]\"; \
                  setopt nohistignorespace; echo \"[$HISTCONTROL]\"; \
                  HISTCONTROL=ignoreboth; setopt | grep histignore | tr '\\n' ' '; echo; \
                  setopt pipe_fail; false | true; echo $?; unsetopt pipefail; false | true; echo $?; \
                  setopt pushdsilent; pushd /; popd; unsetopt pushdsilent; pushd /; \
                  setopt longlistjobs; sleep 0.1 & jobs | grep -c \"$!\"; wait";
    assert_eq!(
        output(home.path(), script),
        "[unset]\nhistignorealldups histignorespace \n[ignorespace:ignoredups]\n[ignoredups]\n\
         histignoredups histignorespace \n1\n0\n/ ~\n1\n"
    );
}

#[test]
fn an_option_of_zsh_that_the_shell_cannot_follow_is_refused() {
    let home = home();
    // What the shell does anyway can be asked for, and what it cannot do can be asked
    // against: a configuration for zsh says both.
    let script = "setopt auto_menu complete_in_word extended_history no_auto_remove_slash && echo taken; \
                  unsetopt menu_complete flowcontrol && echo taken; \
                  setopt menu_complete 2>/dev/null || echo refused; \
                  unsetopt complete_in_word 2>/dev/null || echo refused";
    assert_eq!(
        output(home.path(), script),
        "taken\ntaken\nrefused\nrefused\n"
    );
}

#[test]
fn lint_finds_what_a_script_for_zsh_has_to_change() {
    let home = home();
    let script = home.path().join("old.zsh");
    std::fs::write(&script, "typeset -U path\nrake $task\nprint done\n").expect("written");
    let fine = home.path().join("fine.sh");
    std::fs::write(&fine, "rake \"$task\"\n").expect("written");
    let lint = |file: &Path| {
        Command::new(env!("CARGO_BIN_EXE_ponsh"))
            .arg("--lint")
            .arg(file)
            .output()
            .expect("ponsh starts")
    };
    let found = lint(&script);
    assert_eq!(found.status.code(), Some(1));
    let text =
        String::from_utf8_lossy(&found.stdout).replace(&format!("{}:", script.display()), "");
    let codes: Vec<&str> = text
        .lines()
        .filter_map(|line| line.split(": ").nth(1))
        .collect();
    assert_eq!(codes, ["zsh-unique", "unquoted", "zsh-command"], "{text}");
    assert!(text.starts_with("1:1: zsh-unique: "), "{text}");
    let clean = lint(&fine);
    assert_eq!(clean.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&clean.stdout), "");
    assert_eq!(lint(&home.path().join("missing")).status.code(), Some(2));
}

#[test]
fn the_example_configuration_is_read_without_complaint() {
    let home = home();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/dotfiles");
    for file in ["env.ponsh", "config.ponsh", "conf.d/peco.ponsh"] {
        let path = examples.join(file);
        let script = format!(". {}; echo read", path.display());
        let output = shell(home.path(), &script);
        assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{file}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "read\n", "{file}");
        let lint = Command::new(env!("CARGO_BIN_EXE_ponsh"))
            .arg("--lint")
            .arg(&path)
            .output();
        let lint = lint.expect("ponsh starts");
        assert_eq!(String::from_utf8_lossy(&lint.stdout), "", "{file}");
    }
}
