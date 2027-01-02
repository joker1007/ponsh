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
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/config");
    for file in ["env.ponsh", "config.ponsh", "conf.d/fzf.ponsh"] {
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

/// Writes `env.ponsh` and `config.ponsh` under `home`, each of which says that it was read.
fn write_startup_files(home: &Path, env: &str) {
    let directory = home.join(".config/ponsh");
    std::fs::create_dir_all(&directory).expect("the home can be written");
    std::fs::write(directory.join("env.ponsh"), env).expect("written");
    std::fs::write(directory.join("config.ponsh"), "echo config\n").expect("written");
}

/// Runs ponsh under the name `name` with `args`, with `home` as the home.
fn started_as(home: &Path, name: &str, args: &[&str]) -> Output {
    use std::os::unix::process::CommandExt as _;

    Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .arg0(name)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .current_dir(home)
        .output()
        .expect("ponsh starts")
}

#[test]
fn a_login_shell_nobody_types_to_reads_the_file_of_the_environment_only() {
    let home = home();
    write_startup_files(home.path(), "FROM=env\n");
    let script = "echo \"from:$FROM\"; shopt -q login_shell; echo \"login:$?\"";
    let login = "from:env\nlogin:0\n";
    for (name, args) in [
        ("ponsh", &["-l", "-c", script][..]),
        ("ponsh", &["--login", "-c", script]),
        ("ponsh", &["-lc", script]),
        ("ponsh", &["-cl", script]),
        ("-ponsh", &["-c", script]),
    ] {
        let output = started_as(home.path(), name, args);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            login,
            "{name} {args:?}"
        );
        assert!(output.stderr.is_empty(), "{output:?}");
    }
    // A script and what comes from the standard input are read after the file too.
    std::fs::write(home.path().join("script"), script).expect("written");
    let output = started_as(home.path(), "ponsh", &["-l", "script"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), login);
}

#[test]
fn a_shell_that_is_no_login_shell_or_is_told_not_to_reads_no_file() {
    let home = home();
    write_startup_files(home.path(), "FROM=env\n");
    let script = "echo \"from:$FROM\"";
    for args in [&["-c", script][..], &["-l", "--norc", "-c", script]] {
        let output = started_as(home.path(), "ponsh", args);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "from:\n",
            "{args:?}"
        );
    }
}

#[test]
fn the_options_choose_the_startup_files() {
    let home = home();
    write_startup_files(home.path(), "echo env\n");
    let write = |name: &str, text: &str| {
        std::fs::write(home.path().join(name), text).expect("the home can be written");
    };
    std::fs::create_dir(home.path().join(".config/ponsh/conf.d")).expect("a directory");
    write(".config/ponsh/conf.d/part.ponsh", "echo part\n");
    write(".ponshrc", "echo rc\n");
    write("other", "echo other\n");
    write("last", "echo last\n");
    write("script", "echo ran\n");
    let own = "env config part rc ran";
    // Which files there are of the system is not known here: the tests in interactive.rs tell
    // when those are read.
    for (args, read) in [
        // A shell that is interactive.
        ("-ic", own),
        ("--posix -ic", own),
        ("--noprofile -ic", own),
        ("--noprofile -lic", own),
        ("--norc -ic", "ran"),
        ("-norc -ic", "ran"),
        ("--rcfile other -ic", "other ran"),
        ("--init-file other -ic", "other ran"),
        ("-rcfile other -ic", "other ran"),
        ("-init-file other -ic", "other ran"),
        ("-i --rcfile other -c", "other ran"),
        ("--rcfile last --rcfile other -ic", "other ran"),
        ("--rcfile other --noprofile -ic", "other ran"),
        ("--rcfile other --norc -ic", "ran"),
        ("--norc --rcfile other -ic", "ran"),
        ("--norc --noprofile --rcfile other -ic", "ran"),
        ("--rcfile missing -ic", "ran"),
        // One that is not.
        ("-c", "ran"),
        ("--rcfile other -c", "ran"),
        ("--noprofile -c", "ran"),
        ("--noprofile -lc", "ran"),
        ("-noprofile -login -c", "ran"),
        ("--rcfile other --noprofile -lc", "ran"),
        ("--rcfile other --norc -lc", "ran"),
    ] {
        let mut args: Vec<&str> = args.split(' ').collect();
        args.push("echo ran");
        let output = started_as(home.path(), "ponsh", &args);
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert_eq!(text.replace('\n', " ").trim_end(), read, "{args:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
    }
    // A login shell may be told something by the files of the system.
    for (args, read) in [
        ("-lic", &format!("{own} ")[..]),
        ("--rcfile other -lic", "other ran "),
        ("-lc", "env ran "),
        ("--rcfile other -lc", "env ran "),
    ] {
        let mut args: Vec<&str> = args.split(' ').collect();
        args.push("echo ran");
        let output = started_as(home.path(), "ponsh", &args);
        let text = String::from_utf8_lossy(&output.stdout).replace('\n', " ");
        assert!(text.ends_with(read), "{args:?}: {output:?}");
    }
    let output = started_as(home.path(), "ponsh", &["--rcfile", "other", "script"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "ran\n");
}

#[test]
fn long_options_stand_for_the_short_ones_and_have_one_dash_or_two() {
    let home = home();
    let script = "shopt -qo posix && echo posix; shopt -qo verbose && echo verbose; \
                  shopt -q login_shell && echo login; echo \"$*\"";
    for (args, expected) in [
        ("--posix -c", "posix a b"),
        ("-posix -c", "posix a b"),
        ("--posix +o posix -c", "a b"),
        ("--verbose -c", "verbose a b"),
        ("-verbose -c", "verbose a b"),
        ("--verbose +v -c", "a b"),
        ("--noediting -c", "a b"),
        ("-noediting -c", "a b"),
        ("--noprofile --norc --login -c", "login a b"),
        // Bash refuses these after the letters.
        ("-e --posix --norc -c", "posix a b"),
        // After a letter these are letters again, some of which take the next argument.
        ("--norc -e -posix pipefail -c", "a b"),
        ("--norc -h -lint -c", "login a b"),
    ] {
        let mut args: Vec<&str> = args.split(' ').collect();
        args.extend([script, "name", "a", "b"]);
        let output = started_as(home.path(), "ponsh", &args);
        let text = String::from_utf8_lossy(&output.stdout).replace('\n', " ");
        assert_eq!(text.trim_end(), expected, "{args:?}: {output:?}");
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
}

#[test]
fn an_option_that_is_not_known_or_not_whole_is_refused() {
    let home = home();
    for (args, error) in [
        (&["--rcfile"][..], "--rcfile: option requires an argument"),
        (&["--init-file"], "--init-file: option requires an argument"),
        (&["-rcfile"], "--rcfile: option requires an argument"),
        (&["--rcfile=other"], "--rcfile=other: invalid option"),
        (&["---norc"], "---norc: invalid option"),
        (&["--posix", "--lint"], "--lint: invalid option"),
        (&["--version", "--nothing"], "--nothing: invalid option"),
        (&["--restricted"], "--restricted: invalid option"),
        (&["-r", "-c", ":"], "-r: invalid option"),
        (&["--debugger"], "--debugger: invalid option"),
        (&["--dump-strings"], "--dump-strings: invalid option"),
        (&["--dump-po-strings"], "--dump-po-strings: invalid option"),
        (&["--pretty-print"], "--pretty-print: invalid option"),
    ] {
        let output = started_as(home.path(), "ponsh", args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        let errors = String::from_utf8_lossy(&output.stderr);
        let first = errors.lines().next().unwrap_or_default();
        assert_eq!(first, format!("ponsh: {error}"), "{args:?}");
    }
}

#[test]
fn help_and_version_are_told_wherever_they_are_asked_for() {
    let home = home();
    for (args, start) in [
        (&["--help"][..], "usage: ponsh "),
        (&["-help"], "usage: ponsh "),
        (&["--posix", "--help"], "usage: ponsh "),
        (&["--version", "--help"], "usage: ponsh "),
        (&["-version"], "ponsh "),
        (&["--posix", "--version"], "ponsh "),
        (&["-l", "--version", "script"], "ponsh "),
        (&["--version", "-c"], "ponsh "),
    ] {
        let output = started_as(home.path(), "ponsh", args);
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.starts_with(start), "{args:?}: {output:?}");
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
    }
    // They are no options where a name or an argument is meant.
    let output = started_as(home.path(), "ponsh", &["-c", "echo \"$1\"", "x", "--help"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "--help\n");
}

#[test]
fn a_command_that_ssh_runs_has_the_environment_of_the_user() {
    let home = home();
    write_startup_files(home.path(), "FROM=env\n");
    let script = "echo \"from:$FROM\"";
    let run = |level: Option<&str>, args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
        command
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("SSH_CLIENT", "192.0.2.1 50000 22")
            .envs(level.map(|level| ("SHLVL", level)))
            .stdin(std::process::Stdio::null());
        let output = command.output().expect("ponsh starts");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    assert_eq!(run(None, &["-c", script]), "from:env\n");
    // A shell within the session has the environment already.
    assert_eq!(run(Some("1"), &["-c", script]), "from:\n");
    assert_eq!(run(None, &["--norc", "-c", script]), "from:\n");
    assert_eq!(run(None, &["--noprofile", "-c", script]), "from:\n");
    std::fs::write(home.path().join("script"), script).expect("written");
    let path = home.path().join("script").display().to_string();
    assert_eq!(run(None, &[&path]), "from:\n");
}

#[test]
fn the_file_of_a_login_shell_can_end_the_shell() {
    let home = home();
    write_startup_files(home.path(), "echo env; exit 7\n");
    let output = started_as(home.path(), "ponsh", &["-l", "-c", "echo not reached"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "env\n");
    assert_eq!(output.status.code(), Some(7));
    // Without the file the shell runs as any other.
    let empty = self::home();
    let output = started_as(empty.path(), "ponsh", &["-l", "-c", "echo reached"]);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "reached\n");
    assert!(output.stderr.is_empty(), "{output:?}");
}

#[test]
fn what_goes_wrong_in_the_file_of_a_login_shell_is_told_with_its_name() {
    let home = home();
    // `return` ends the file, as it ends one that is sourced.
    write_startup_files(
        home.path(),
        "FROM=env\nno-such-command\nreturn\nFROM=late\n",
    );
    let output = started_as(
        home.path(),
        "ponsh",
        &["-lc", "echo \"from:$FROM\"", "name"],
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "from:env\n");
    let errors = String::from_utf8_lossy(&output.stderr);
    let file = home.path().join(".config/ponsh/env.ponsh");
    let expected = format!(
        "{}: line 2: no-such-command: command not found\n",
        file.display()
    );
    assert_eq!(errors, expected);
}

#[test]
fn version_names_the_license_of_the_build() {
    let output = Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .arg("--version")
        .output()
        .expect("ponsh starts");
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).expect("the output is text");
    let first = concat!("ponsh ", env!("PONSH_BUILD_VERSION"), "\n");
    assert!(text.starts_with(first), "{text}");
    assert!(text.contains("NO WARRANTY"), "{text}");
    let under_gpl = cfg!(feature = "bash-format");
    assert_eq!(text.contains("License GPLv3+"), under_gpl, "{text}");
    assert_eq!(
        text.contains("Free Software Foundation"),
        under_gpl,
        "{text}"
    );
    assert_eq!(text.contains("License MIT"), !under_gpl, "{text}");
}

/// The signal may come before `wait` has begun: its trap then runs first, and `wait` waits
/// as if nothing had been. So the trap ends the job that is waited for, and whenever the
/// signal comes the job does not live to end by itself, unless the trap ran too late. The
/// one that sends the signal stays, as its end would wake a `wait` that missed it.
#[test]
fn a_trap_runs_at_once_however_close_to_the_start_of_a_wait_the_signal_comes() {
    let home = home();
    let script = "trap 'kill $p' USR1; n=0
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
  sleep 2 & p=$!; (kill -USR1 $$; exec sleep 2) > /dev/null 2>&1 &
  wait $p; [ $? != 0 ] && n=$((n+1))
done
echo $n";
    assert_eq!(output(home.path(), script), "20\n");
}

#[test]
fn a_script_that_is_not_to_run_is_still_searched_for_syntax_errors() {
    let home = home();
    let output = shell(home.path(), "set -n\necho a\nif ; then\n");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.contains("syntax error"), "{errors}");

    std::fs::write(home.path().join("part"), "echo in; set -n; echo no\nif ;\n").expect("a file");
    let output = shell(home.path(), ". ./part; echo after\n");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "in\n");
}

#[test]
fn an_interactive_shell_runs_a_command_with_the_users_configuration() {
    let home = home();
    let directory = home.path().join(".config/ponsh");
    std::fs::create_dir_all(&directory).expect("the scratch directory can be written");
    let config = "alias greet='echo hello'\ndefer eval 'LATE=done'\n";
    std::fs::write(directory.join("config.ponsh"), config)
        .expect("the scratch directory can be written");
    let run = |options: &[&str], script: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_ponsh"))
            .args(options)
            .args([script, "name", "argument"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .stdin(std::process::Stdio::null())
            .output()
            .expect("ponsh starts");
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (text, output.status.code())
    };
    let script = "greet; echo \"$LATE $0 $1\"; [[ $- == *i* && -o history ]] && echo interactive\n\
                  echo ${missing?}\necho next; exit 3";
    let expected = "hello\ndone name argument\ninteractive\nnext\n";
    assert_eq!(run(&["-ic"], script), (expected.to_owned(), Some(3)));
    assert_eq!(run(&["-i", "-c"], script), (expected.to_owned(), Some(3)));
    assert_eq!(
        run(&["--norc", "-ic"], "alias; echo \"${-/m/}\""),
        ("hiBHc\n".to_owned(), Some(0))
    );
    assert!(!home.path().join(".local").exists(), "a history was made");
    // Nobody types to it: what is put off runs at once, and what fc runs is remembered.
    assert_eq!(
        run(&["--norc", "-ic"], "defer eval 'LATE=done'; echo \"$LATE\""),
        ("done\n".to_owned(), Some(0))
    );
    let again = "history -s 'echo one'; fc -s one=two; fc -s two=three";
    assert_eq!(
        run(&["--norc", "-ic"], again),
        ("two\nthree\n".to_owned(), Some(0))
    );
    // What is refused under `set -e` ends this shell as it ends any other.
    for refused in ["x=2", "read x <<< a", "((x = 2))", "echo ${!none}"] {
        let script = format!("readonly x=1; set -e; {refused} || echo no\necho no");
        assert_eq!(
            run(&["--norc", "-ic"], &script),
            (String::new(), Some(1)),
            "{refused}"
        );
    }
}

#[test]
fn calls_nested_too_deep_through_eval_end_the_line() {
    let home = home();
    let script = "c=0; f() { c=$((c+1)); eval f; eval f; }; f; echo unreached\necho \"next $c\"";
    let output = shell(home.path(), script);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "next 5000\n");
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(errors.matches("maximum function nesting level").count(), 1);
}
