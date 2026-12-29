//! Tools that set themselves up in bash, set up in ponsh with the script they have for bash.
//!
//! Each test does the same at a terminal in bash and in ponsh, and expects the same of both:
//! bash shows that the test is right about the tool. The tools are fetched by
//! `spec/tools/fetch.sh` (`make spec-tools` runs it and then these tests); without them the
//! tests pass without having looked at anything, unless `PONSH_TOOLS` says where they are.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use ponsh_testkit::pty::PtySession;
use tempfile::TempDir;

const TIMEOUT: Duration = Duration::from_secs(20);
const PROMPT: &str = "ready> ";
const CTRL_G: &str = "\x07";
const CTRL_T: &str = "\x14";
/// What a program on the whole screen writes when it gives the screen back.
const LEAVES_FULL_SCREEN: &str = "\x1b[?1049l";

/// Whether every tool was fetched to `tools`: a fetch that ends early leaves no such file.
fn is_complete(tools: &Path) -> bool {
    tools.join("complete").is_file()
}

/// Where the tools are, or None when they were not fetched and nobody asked for them.
fn tools() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("PONSH_TOOLS") {
        let tools = PathBuf::from(named);
        assert!(is_complete(&tools), "no tools in {}", tools.display());
        return Some(tools);
    }
    let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tools");
    is_complete(&tools).then_some(tools)
}

/// A shell at a terminal, with a home of its own and the tools in its PATH.
struct Session {
    name: &'static str,
    home: TempDir,
    pty: PtySession,
    seen: usize,
    lines: usize,
}

impl Session {
    fn start(name: &'static str, tools: &Path, prepare: impl Fn(&Path)) -> Self {
        let home = tempfile::tempdir().expect("a scratch directory");
        prepare(home.path());
        let mut command = match name {
            "bash" => {
                let mut bash = Command::new("bash");
                bash.args(["--norc", "--noprofile"]);
                bash
            }
            _ => Command::new(env!("CARGO_BIN_EXE_ponsh")),
        };
        command
            .arg("-i")
            .env_clear()
            .env("PATH", format!("{}/bin:/usr/bin:/bin", tools.display()))
            .env("TOOLS", tools)
            .env("HOME", home.path())
            .env("HISTFILE", "/dev/null")
            .env("PONSH_HISTFILE", home.path().join("history"))
            .env("TERM", "xterm")
            .env("LC_ALL", "C.UTF-8")
            .env("PS1", PROMPT)
            .current_dir(home.path());
        let pty = PtySession::spawn(command).expect("a pty is available and the shell starts");
        let mut session = Session {
            name,
            home,
            pty,
            seen: 0,
            lines: 0,
        };
        session.expect(PROMPT);
        session
    }

    /// Waits until the terminal shows `text` after what was looked at, and looks past it.
    #[track_caller]
    fn expect(&mut self, text: &str) {
        let found = self.pty.wait_for(text.as_bytes(), self.seen, TIMEOUT);
        let output = &self.pty.output()[self.seen..];
        let at = output
            .windows(text.len())
            .position(|window| window == text.as_bytes());
        let Some(at) = at else {
            panic!(
                "{}: waiting for {text:?}: {found:?}; the output was {:?}",
                self.name,
                String::from_utf8_lossy(output)
            );
        };
        self.seen += at + text.len();
    }

    fn send(&mut self, keys: &str) {
        self.pty
            .send(keys.as_bytes())
            .expect("the shell is reading");
    }

    /// Types a line that ends in a prompt again. What it prints is not looked at.
    #[track_caller]
    fn line(&mut self, line: &str) {
        self.lines += 1;
        // The line as it is typed does not have the text that is waited for.
        self.send(&format!("{line}\recho end-of-$(({} + 0))\r", self.lines));
        self.expect(&format!("end-of-{}\r\n", self.lines));
        self.expect(PROMPT);
    }

    /// Types a command and expects what it prints, errors as well.
    #[track_caller]
    fn check(&mut self, command: &str, expected: &str) {
        self.line(&format!("{{ {command}; }} > ~/printed 2>&1"));
        let printed = fs::read(self.home.path().join("printed")).expect("the command was run");
        let printed = String::from_utf8_lossy(&printed);
        let home = self.home.path().to_string_lossy();
        assert_eq!(
            printed.trim_end().replace(&*home, "~"),
            expected,
            "{}: {command}",
            self.name
        );
    }
}

/// Does the same in bash and in ponsh, each in a home that `prepare` has filled.
fn in_both(prepare: impl Fn(&Path), test: impl Fn(&mut Session)) {
    let Some(tools) = tools() else {
        eprintln!("the tools were not fetched: nothing is tested (see make spec-tools)");
        return;
    };
    for shell in ["bash", "ponsh"] {
        test(&mut Session::start(shell, &tools, &prepare));
    }
}

fn directory(path: &Path) {
    fs::create_dir_all(path).expect("the directory is made");
}

fn file(path: &Path, text: &str) {
    directory(path.parent().expect("the file is in a directory"));
    fs::write(path, text).expect("the file is written");
}

/// A program that prints `text`.
fn program(path: &Path, text: &str) {
    file(path, &format!("#!/bin/sh\necho '{text}'\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("the mode is set");
}

#[test]
fn zoxide_jumps_to_a_directory_that_was_visited() {
    let prepare = |home: &Path| {
        directory(&home.join("work/project-one"));
        directory(&home.join("work/other place"));
    };
    in_both(prepare, |shell| {
        shell.line(r#"eval "$(zoxide init bash)""#);
        // The hook of the prompt is what notes where the shell has been.
        shell.line("cd ~/work/project-one");
        shell.line("cd ~/work/other\\ place");
        shell.line("cd /");
        shell.check("z one && pwd", "~/work/project-one");
        shell.check("z other && pwd", "~/work/other place");
        shell.check("z - && pwd", "~/work/project-one");
        shell.check("z no-such-place; echo $?", "zoxide: no match found\n1");
    });
}

#[test]
fn direnv_loads_and_unloads_the_environment_of_a_directory() {
    let prepare = |home: &Path| {
        file(
            &home.join("project/.envrc"),
            "export GREETING='hello  there'\nPATH_add tools\n",
        );
        program(&home.join("project/tools/of-the-project"), "found");
    };
    in_both(prepare, |shell| {
        shell.line(r#"eval "$(direnv hook bash)""#);
        shell.line("direnv allow ~/project");
        shell.line("cd ~/project");
        shell.check(r#"echo "$GREETING"; of-the-project"#, "hello  there\nfound");
        // The hook runs before every prompt and keeps the status of the last command.
        shell.line("false");
        shell.line("cd ~");
        shell.check(r#"echo "${GREETING-unset}""#, "unset");
    });
}

#[test]
fn starship_draws_the_prompt() {
    let prepare = |home: &Path| {
        file(
            &home.join(".config/starship.toml"),
            "add_newline = false\nformat = '$jobs$character'\n\
             [character]\nformat = '$symbol '\n\
             success_symbol = 'fine>'\nerror_symbol = 'failed>'\n",
        );
    };
    in_both(prepare, |shell| {
        shell.send("eval \"$(starship init bash)\"\r");
        shell.expect("fine> ");
        shell.send("false\r");
        shell.expect("failed> ");
        shell.send("true\r");
        shell.expect("fine> ");
    });
}

#[test]
fn fzf_puts_what_is_chosen_into_the_line() {
    in_both(
        |_| {},
        |shell| {
            shell.line(r#"eval "$(fzf --bash)""#);
            shell.line("export FZF_CTRL_T_COMMAND='seq -f fruit-%.0f 3'");
            shell.send("echo got:");
            shell.send(CTRL_T);
            shell.expect("3/3");
            shell.send("t-2");
            shell.expect("1/3");
            shell.send("\r");
            shell.expect("got:fruit-2");
            shell.send("> ~/chosen\r");
            shell.check("cat ~/chosen", "got:fruit-2");
        },
    );
}

#[test]
fn navi_puts_a_command_into_the_line() {
    let prepare = |home: &Path| {
        file(
            &home.join("cheats/test.cheat"),
            "% greeting\n\n# Say hello\necho hello from navi\n\n# Say goodbye\necho goodbye\n",
        );
    };
    in_both(prepare, |shell| {
        shell.line("export NAVI_PATH=~/cheats");
        shell.line(r#"eval "$(navi widget bash)""#);
        shell.send(CTRL_G);
        shell.expect("2/2");
        shell.send("hello");
        shell.expect("1/2");
        shell.send("\r");
        // The words are on the screen of the choice too: the line is what comes after it.
        // ponsh colors the name of the command, so only the rest is in one piece.
        shell.expect(LEAVES_FULL_SCREEN);
        shell.expect(" hello from navi");
        shell.send(" > ~/chosen\r");
        shell.check("cat ~/chosen", "hello from navi");
    });
}

#[test]
fn rbenv_runs_the_version_that_was_asked_for() {
    let prepare = |home: &Path| {
        for version in ["3.3.0", "3.4.1"] {
            program(
                &home.join(format!(".rbenv/versions/{version}/bin/ruby")),
                &format!("ruby {version}"),
            );
        }
        file(&home.join(".rbenv/version"), "3.3.0\n");
        file(&home.join("project/.ruby-version"), "3.4.1\n");
    };
    in_both(prepare, |shell| {
        shell.line(r#"eval "$("$TOOLS/rbenv/bin/rbenv" init - bash)""#);
        shell.check("type -t rbenv", "function");
        shell.check("ruby", "ruby 3.3.0");
        shell.line("cd ~/project");
        shell.check("ruby", "ruby 3.4.1");
        // This one has to change the shell itself, which is what the function is for.
        shell.line("rbenv shell 3.3.0");
        shell.check("ruby; echo $RBENV_VERSION", "ruby 3.3.0\n3.3.0");
        shell.line("rbenv shell --unset");
        shell.check("rbenv version-name", "3.4.1");
        shell.check(
            "rbenv shell 9.9.9; echo $?",
            "rbenv: version `9.9.9' not installed\n1",
        );
    });
}

#[test]
fn nvm_switches_between_versions() {
    let prepare = |home: &Path| {
        for version in ["v20.1.0", "v22.3.0"] {
            program(
                &home.join(format!(".nvm/versions/node/{version}/bin/node")),
                version,
            );
        }
        file(&home.join(".nvm/alias/default"), "20\n");
        file(&home.join("project/.nvmrc"), "22\n");
    };
    in_both(prepare, |shell| {
        shell.line("export NVM_DIR=~/.nvm");
        shell.line(". \"$TOOLS/nvm/nvm.sh\"");
        shell.check("nvm current; node", "v20.1.0\nv20.1.0");
        shell.line("cd ~/project");
        shell.line("nvm use");
        shell.check("nvm current; node", "v22.3.0\nv22.3.0");
        shell.check("nvm version 20", "v20.1.0");
        shell.check("nvm which 20", "~/.nvm/versions/node/v20.1.0/bin/node");
        shell.line("nvm deactivate");
        // The machine may have a node of its own.
        shell.check(
            "case $(command -v node) in ~/.nvm/*) echo there ;; *) echo gone ;; esac",
            "gone",
        );
    });
}

#[test]
fn sdkman_switches_between_versions() {
    let Some(tools) = tools() else {
        eprintln!("the tools were not fetched: nothing is tested (see make spec-tools)");
        return;
    };
    let prepare = |home: &Path| {
        let sdkman = home.join(".sdkman");
        let copied = Command::new("cp")
            .arg("-r")
            .args([&tools.join("sdkman"), &sdkman])
            .status();
        assert!(
            copied.is_ok_and(|status| status.success()),
            "sdkman is copied"
        );
        directory(&sdkman.join("ext"));
        directory(&sdkman.join("tmp"));
        file(&sdkman.join("var/platform"), "linuxx64\n");
        file(&sdkman.join("var/candidates"), "gradle,java,kotlin\n");
        file(&sdkman.join("var/version"), "5.24.1\n");
        file(
            &sdkman.join("etc/config"),
            "sdkman_auto_env=true\nsdkman_auto_complete=true\nsdkman_colour_enable=false\n\
             sdkman_healthcheck_enable=false\nsdkman_selfupdate_feature=false\n",
        );
        for version in ["17.0.1", "21.0.2"] {
            program(
                &sdkman.join(format!("candidates/java/{version}/bin/java")),
                &format!("java {version}"),
            );
        }
        symlink("21.0.2", sdkman.join("candidates/java/current")).expect("the link is made");
        file(&home.join("project/.sdkmanrc"), "java=17.0.1\n");
    };
    in_both(prepare, |shell| {
        // Nothing is asked of the network.
        shell.line("export SDKMAN_CANDIDATES_API=http://127.0.0.1:9");
        shell.line(". ~/.sdkman/bin/sdkman-init.sh");
        shell.check(
            "java; echo $JAVA_HOME",
            "java 21.0.2\n~/.sdkman/candidates/java/current",
        );
        shell.line("sdk use java 17.0.1");
        shell.check("java", "java 17.0.1");
        shell.line("sdk use java 21.0.2");
        shell.check("java", "java 21.0.2");
        // The hook of the prompt reads the file of the directory, and goes back outside it.
        shell.line("cd ~/project");
        shell.check("java", "java 17.0.1");
        shell.line("cd ~");
        shell.check("java", "java 21.0.2");
        shell.check("complete -p sdk", "complete -o default -F _sdk sdk");
    });
}
