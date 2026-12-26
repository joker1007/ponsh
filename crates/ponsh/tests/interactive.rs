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
        let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
        command
            .arg("-i")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .env("TERM", "xterm")
            .env("PS1", PROMPT)
            .current_dir(home);
        let session = PtySession::spawn(command).expect("a pty is available and ponsh starts");
        let mut terminal = Terminal { session, seen: 0 };
        terminal.expect(PROMPT);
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
