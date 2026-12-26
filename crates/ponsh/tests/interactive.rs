//! The interactive shell, driven through a terminal the way a person drives it.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use ponsh_testkit::pty::{PtySession, WaitError};
use tempfile::TempDir;

const TIMEOUT: Duration = Duration::from_secs(10);
const PROMPT: &str = "ready> ";

const UP: &str = "\x1b[A";
const LEFT: &str = "\x1b[D";
const CTRL_A: &str = "\x01";
const CTRL_C: &str = "\x03";
const CTRL_D: &str = "\x04";
const CTRL_E: &str = "\x05";
const CTRL_K: &str = "\x0b";
const CTRL_W: &str = "\x17";
const CTRL_Y: &str = "\x19";
const CTRL_Z: &str = "\x1a";

/// A shell at a terminal, and how much of its output has been looked at.
struct Terminal {
    session: PtySession,
    seen: usize,
}

impl Terminal {
    fn start(home: &Path) -> Self {
        Self::start_with(home, &[], PROMPT)
    }

    /// Starts a shell with more in its environment, and waits for its first prompt, which
    /// ends with `prompt`.
    fn start_with(home: &Path, environment: &[(&str, &str)], prompt: &str) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
        command
            .arg("-i")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .env("TERM", "xterm")
            .env("PS1", PROMPT)
            .envs(environment.iter().copied())
            .current_dir(home);
        let session = PtySession::spawn(command).expect("a pty is available and ponsh starts");
        let mut terminal = Terminal { session, seen: 0 };
        terminal.expect(prompt);
        terminal
    }

    /// Waits until `text` appears in the output that has not been looked at, and looks
    /// past it.
    #[track_caller]
    fn expect(&mut self, text: &str) {
        let found = self.session.wait_for(text.as_bytes(), self.seen, TIMEOUT);
        let output = String::from_utf8_lossy(&self.session.output()[self.seen..]).into_owned();
        assert!(
            found.is_ok(),
            "waiting for {text:?}: {found:?}; the output was {output:?}"
        );
        let at = output
            .find(text)
            .expect("the text that was waited for is there");
        self.seen += at + text.len();
    }

    fn send(&mut self, keys: &str) {
        self.session
            .send(keys.as_bytes())
            .expect("the shell is reading");
    }

    /// Types a command and Return, and waits for `output` on lines of its own and for the
    /// next prompt.
    #[track_caller]
    fn run(&mut self, command: &str, output: &str) {
        self.send(command);
        self.send("\r");
        self.expect(&format!("\r\n{output}\r\n"));
        self.expect(PROMPT);
    }

    /// The output that has not been looked at.
    fn unseen(&self) -> String {
        String::from_utf8_lossy(&self.session.output()[self.seen..]).into_owned()
    }
}

fn home() -> TempDir {
    tempfile::tempdir().expect("a scratch directory")
}

#[test]
fn a_typed_command_runs() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo sum:$((40 + 2))", "sum:42");
    terminal.run("echo $-", "himB");
    terminal.send("false\r");
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:1");
}

#[test]
fn the_keys_of_emacs_edit_the_line() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    // Typed out of order, and put right with the keys.
    terminal.send("cho middle gone");
    terminal.send(CTRL_W);
    terminal.send(CTRL_A);
    terminal.send("e");
    terminal.send(CTRL_E);
    terminal.send("end");
    terminal.run("", "middle end");
    terminal.send("echo keep drop");
    for _ in 0.."drop".len() {
        terminal.send(LEFT);
    }
    terminal.send(CTRL_K);
    terminal.send("it ");
    terminal.send(CTRL_Y);
    terminal.send("\x7f\x7f");
    terminal.run("", "keep it dr");
    // A wide character is one step and one deletion.
    terminal.send("echo \u{3042}\u{3044}");
    terminal.send(LEFT);
    terminal.send("\x7f");
    terminal.run("", "\u{3044}");
}

#[test]
fn earlier_commands_come_back() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo first:$((1))", "first:1");
    terminal.run("echo second:$((2))", "second:2");
    terminal.send(UP);
    terminal.send(UP);
    terminal.run("", "first:1");
    // The line of a reference is shown first and run by a second Return.
    terminal.send("!!\r");
    terminal.run("", "first:1");
    terminal.send("echo last:!$ \r");
    terminal.expect("\r\nlast:first:1\r\n");
    terminal.expect(PROMPT);
    terminal.send("!nothing\r");
    terminal.expect("!nothing: event not found");
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    // A command that was run again is in the history once.
    terminal.run("history | wc -l", "3");
}

#[test]
fn a_command_goes_on_over_several_lines() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("for x in a b; do\r");
    terminal.send("echo \"<$x>\"\r");
    terminal.run("done", "<a>\r\n<b>");
    terminal.send("echo 'one\r");
    terminal.run("two'", "one\r\ntwo");
    terminal.send("echo joined \\\r");
    terminal.run("line", "joined line");
    // Pasted lines are one command line, however many line breaks they hold.
    terminal.send("\x1b[200~echo p:$((1))\recho p:$((2))\x1b[201~");
    terminal.run("", "p:1\r\np:2");
}

#[test]
fn the_interrupt_key_abandons_the_line_and_ends_programs() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("echo never");
    terminal.send(CTRL_C);
    terminal.expect("^C");
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:130");
    assert!(!terminal.unseen().contains("\r\nnever"));

    terminal.send("sleep 30\r");
    std::thread::sleep(Duration::from_millis(300));
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:130");

    // A loop of the shell itself ends too, and what follows it on the line is not run.
    terminal.send("while true; do sleep 0.05; done; echo not reached\r");
    std::thread::sleep(Duration::from_millis(300));
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo alive", "alive");
}

#[test]
fn a_program_is_stopped_and_continued() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("sleep 30\r");
    std::thread::sleep(Duration::from_millis(300));
    terminal.send(CTRL_Z);
    terminal.expect("[1]+  Stopped");
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:148");
    terminal.send("jobs\r");
    terminal.expect("[1]+  Stopped                    sleep 30");
    terminal.expect(PROMPT);
    terminal.send("bg\r");
    terminal.expect("[1]+ sleep 30 &");
    terminal.expect(PROMPT);
    terminal.send("jobs\r");
    terminal.expect("[1]+  Running                    sleep 30 &");
    terminal.expect(PROMPT);
    // The shell tells of the end of the job before a prompt.
    terminal.send("kill %1; sleep 0.3\r");
    terminal.expect("[1]+  Terminated");
    terminal.expect(PROMPT);

    // A program that reads the terminal gets it back with fg.
    terminal.send("cat\r");
    std::thread::sleep(Duration::from_millis(300));
    terminal.send(CTRL_Z);
    terminal.expect("Stopped");
    terminal.expect(PROMPT);
    terminal.send("fg\r");
    terminal.expect("cat\r\n");
    terminal.send("through cat\r");
    terminal.expect("through cat\r\nthrough cat\r\n");
    terminal.send(CTRL_D);
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:0");
}

#[test]
fn a_background_job_is_announced_and_waited_for() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("sleep 0.2 &\r");
    terminal.expect("[1] ");
    terminal.expect(PROMPT);
    terminal.run("wait; echo waited:$?", "waited:0");
    terminal.send("(sleep 0.1; exit 3) &\r");
    terminal.expect(PROMPT);
    std::thread::sleep(Duration::from_millis(400));
    terminal.send("\r");
    terminal.expect("[1]+  Exit 3");
    terminal.expect(PROMPT);
}

#[test]
fn the_history_outlives_the_shell() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo kept:$((7))", "kept:7");
    terminal.run(" echo secret", "secret");
    terminal.send("exit\r");
    let closed = terminal.session.wait_for(b"never printed", 0, TIMEOUT);
    assert!(matches!(closed, Err(WaitError::Closed)), "{closed:?}");

    let mut terminal = Terminal::start(home.path());
    terminal.run("history", "    1  echo kept:$((7))\r\n    2  exit");
    terminal.send(UP);
    terminal.send(UP);
    terminal.send(UP);
    terminal.run("", "kept:7");
}

#[test]
fn the_end_of_file_key_ends_the_shell() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("echo x");
    // On a line with text the key deletes, and there is nothing after the cursor.
    terminal.send(CTRL_D);
    terminal.run("", "x");
    terminal.send(CTRL_D);
    let closed = terminal.session.wait_for(b"never printed", 0, TIMEOUT);
    assert!(matches!(closed, Err(WaitError::Closed)), "{closed:?}");
}

#[test]
fn the_startup_file_and_the_prompt_escapes_are_used() {
    let home = home();
    std::fs::write(
        home.path().join(".ponshrc"),
        "greeting=hello\nPS1='\\[\\e[1m\\]\\w:$greeting\\[\\e[0m\\] ready> '\n",
    )
    .expect("the scratch directory is writable");
    let mut terminal = Terminal::start(home.path());
    terminal.send("\r");
    terminal.expect("\x1b[1m~:hello\x1b[0m ready> ");
    terminal.run("mkdir sub; cd sub; echo $greeting", "hello");
    terminal.send("\r");
    terminal.expect("~/sub:hello");
}

const RIGHT: &str = "\x1b[C";
const CTRL_R: &str = "\x12";
const CTRL_X: &str = "\x18";
const ESCAPE: &str = "\x1b";

/// Writes a program for the shell to run into `home`.
fn script(home: &Path, name: &str, text: &str) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let path = home.join(name);
    std::fs::write(&path, text).expect("the scratch directory can be written");
    let mut permissions = std::fs::metadata(&path)
        .expect("the file is there")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).expect("the file is ours");
    path.display().to_string()
}

#[test]
fn the_line_is_drawn_with_colors() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("echo 'quoted' $HOME");
    terminal.expect("\x1b[32mecho\x1b[0m \x1b[33m'quoted'\x1b[0m \x1b[36m$HOME\x1b[0m");
    terminal.run("", &format!("quoted {}", home.path().display()));
    terminal.send("nosuchcommand");
    terminal.expect("\x1b[31mnosuchcommand\x1b[0m");
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    // What is left on the screen when the line runs has no suggestion after it.
    terminal.run("echo plain", "plain");
}

#[test]
fn an_earlier_command_is_suggested_and_taken() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo suggested-one", "suggested-one");
    terminal.send("echo sug");
    terminal.expect("\x1b[90mgested-one\x1b[0m");
    terminal.send(RIGHT);
    terminal.run("", "suggested-one");
}

#[test]
fn the_history_is_searched_by_what_a_command_starts_with_and_holds() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo alpha", "alpha");
    terminal.run("printf 'other\\n'", "other");
    terminal.run("echo beta", "beta");
    terminal.send("echo ");
    terminal.send(UP);
    terminal.send(UP);
    terminal.run("", "alpha");
    terminal.send(CTRL_R);
    terminal.send("oth");
    terminal.expect("bck-i-search: oth_");
    terminal.run("", "other");
    // The last word of the command before, and of the one before that.
    terminal.send("echo ");
    terminal.send("\x1b.");
    terminal.send("\x1b.");
    terminal.run("", "alpha");
}

#[test]
fn abbreviations_are_put_in_full_as_they_are_typed() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("abbr g='echo abbreviated'; abbr -g UP='| tr a-z A-Z'\r");
    terminal.expect(PROMPT);
    terminal.send("g ");
    terminal.expect("abbreviated");
    terminal.send("word g UP");
    terminal.run("", "ABBREVIATED WORD G");
    terminal.run(
        "abbr list",
        "abbr \"g\"=\"echo abbreviated\"\r\nabbr -g \"UP\"=\"| tr a-z A-Z\"",
    );
}

#[test]
fn functions_become_widgets_and_keys_run_them() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("wrap() { BUFFER=\"echo widget:$BUFFER\"; zle beginning-of-line; zle forward-word; LBUFFER+='['; }\r");
    terminal.expect(PROMPT);
    terminal.send("zle -N wrap; bindkey '\\eg' wrap\r");
    terminal.expect(PROMPT);
    terminal.send("x");
    terminal.send("\x1bg");
    terminal.run("", "[widget:x");
    terminal
        .send("go() { BUFFER='echo accepted'; zle accept-line; }; zle -N go; bindkey '^X^G' go\r");
    terminal.expect(PROMPT);
    terminal.send("\x18\x07");
    terminal.expect("\r\naccepted\r\n");
    terminal.expect(PROMPT);
    // The way bash binds a command to a key.
    terminal.send("bind -x '\"\\C-xq\": READLINE_LINE=\"echo from $READLINE_LINE\"'\r");
    terminal.expect(PROMPT);
    terminal.send("readline");
    terminal.send("\x18q");
    terminal.run("", "from readline");
    terminal.send("bindkey -s '^Xt' 'echo typed'\r");
    terminal.expect(PROMPT);
    terminal.send("\x18t");
    terminal.run("", "typed");
}

#[test]
fn functions_are_called_around_commands() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("before() { echo \"before:$1\"; }; after() { echo \"after:$?\"; }; moved() { echo \"moved:$PWD\"; }\r");
    terminal.expect(PROMPT);
    terminal.send("hook add preexec before; hook add precmd after; add-zsh-hook chpwd moved\r");
    terminal.expect("after:0\r\n");
    terminal.expect(PROMPT);
    terminal.send("cd /; false\r");
    terminal.expect("before:cd /; false\r\nmoved:/\r\nafter:1\r\n");
    terminal.expect(PROMPT);
    terminal
        .send("hook remove preexec before; hook remove precmd after; hook remove chpwd moved\r");
    terminal.expect(PROMPT);
    terminal.send("quiet() { [[ $1 != *hidden* ]]; }; hook add addhistory quiet\r");
    terminal.expect(PROMPT);
    terminal.run("echo hidden", "hidden");
    terminal.run("echo shown", "shown");
    terminal.send(UP);
    terminal.run("", "shown");
    terminal.run("history | grep -c 'echo hidden'", "0");
}

#[test]
fn changes_are_undone_and_unknown_keys_do_nothing() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("echo one two");
    terminal.send(CTRL_W);
    terminal.send("\x1f");
    terminal.run("", "one two");
    // A key that nothing is bound to, and an escape that starts nothing.
    terminal.send("echo ");
    terminal.send("\x1b[99~");
    terminal.send("\x1bOz");
    terminal.send("fine");
    terminal.run("", "fine");
    terminal.send("\x1b[200~echo pasted\recho again\x1b[201~");
    terminal.send("\r");
    terminal.expect("\r\npasted\r\nagain\r\n");
    terminal.expect(PROMPT);
    let _ = (CTRL_X, ESCAPE);
}

#[test]
fn the_line_is_edited_in_the_editor_of_the_user() {
    let home = home();
    let editor = script(
        home.path(),
        "editor",
        "#!/bin/sh\necho 'echo from the editor' > \"$1\"\n",
    );
    let mut terminal = Terminal::start_with(home.path(), &[("EDITOR", &editor)], PROMPT);
    terminal.send("draft");
    terminal.send("\x18\x05");
    terminal.run("", "from the editor");
}

#[test]
fn a_program_draws_the_prompt_while_the_user_types() {
    let home = home();
    let program = script(
        home.path(),
        "slowprompt",
        "#!/bin/sh\nsleep 0.3\nprintf '[%s %s]> ' \"$1\" \"$2\"\n",
    );
    let environment = [
        ("PONSH_PROMPT", program.as_str()),
        ("PONSH_PROMPT_WAIT", "10"),
    ];
    let mut terminal = Terminal::start_with(home.path(), &environment, "[prompt --status=0]> ");
    // The prompt of before is shown at once, and what is typed goes after it.
    terminal.send("false\r");
    terminal.expect("[prompt --status=0]> ");
    terminal.send("echo typed-early");
    terminal.expect("[prompt --status=1]> ");
    terminal.send("\r");
    terminal.expect("\r\ntyped-early\r\n");
    terminal.expect("[prompt --status=0]> ");
}

#[test]
fn the_files_of_the_configuration_directory_are_read() {
    let home = home();
    let directory = home.path().join("config/ponsh/conf.d");
    std::fs::create_dir_all(&directory).expect("the scratch directory can be written");
    std::fs::write(
        home.path().join("config/ponsh/config.ponsh"),
        "FROM=config\n",
    )
    .expect("written");
    std::fs::write(directory.join("b.ponsh"), "FROM+=:b\n").expect("written");
    std::fs::write(directory.join("a.ponsh"), "FROM+=:a\n").expect("written");
    std::fs::write(directory.join("ignored.txt"), "FROM+=:ignored\n").expect("written");
    std::fs::write(home.path().join(".ponshrc"), "FROM+=:rc\n").expect("written");
    let config = home.path().join("config").display().to_string();
    let mut terminal = Terminal::start_with(home.path(), &[("XDG_CONFIG_HOME", &config)], PROMPT);
    terminal.run("echo $FROM", "config:a:b:rc");
}

#[test]
fn settings_that_lead_in_circles_do_not_hang_the_shell() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("bindkey -s '^Xa' '^Xb'; bindkey -s '^Xb' '^Xa'\r");
    terminal.expect(PROMPT);
    terminal.send("\x18a");
    terminal.expect("leads back to itself");
    terminal.run("echo alive", "alive");
    terminal.send("A() { zle .B; }; B() { zle .A; }; zle -N A; zle -N B; bindkey '^Xc' A\r");
    terminal.expect(PROMPT);
    terminal.send("\x18c");
    terminal.expect("too deeply");
    terminal.run("echo still alive", "still alive");
}

#[test]
fn text_in_other_scripts_and_kills_in_a_row_are_handled() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("abbr g=git\r");
    terminal.expect(PROMPT);
    terminal.run("echo \u{3042} \u{3044}g x", "\u{3042} \u{3044}g x");
    // Two words killed one after the other come back together.
    terminal.send("echo one two");
    terminal.send(CTRL_W);
    terminal.send(CTRL_W);
    terminal.send(CTRL_Y);
    terminal.run("", "one two");
}

#[test]
fn a_function_takes_the_place_of_a_widget_of_the_editor() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("mine() { BUFFER=\"echo wrapped:$BUFFER\"; zle .accept-line; }\r");
    terminal.expect(PROMPT);
    terminal.send("zle -N accept-line mine\r");
    terminal.expect(PROMPT);
    terminal.send("x\r");
    terminal.expect("\r\nwrapped:x\r\n");
    terminal.expect(PROMPT);
}

#[test]
fn a_prompt_program_that_fails_leaves_the_prompt_of_the_shell() {
    let home = home();
    let mut terminal = Terminal::start_with(home.path(), &[("PONSH_PROMPT", "/bin/false")], PROMPT);
    terminal.run("echo works", "works");
}
