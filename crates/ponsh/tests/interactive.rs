//! The interactive shell, driven through a terminal the way a person drives it.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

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
        command.arg("-i");
        let mut terminal = Self::spawn(home, environment, command);
        terminal.expect(prompt);
        terminal
    }

    /// Runs `script` in `sh`, where `ponsh` is the shell under test.
    fn start_script(home: &Path, script: &str) -> Self {
        let mut command = Command::new("sh");
        let ponsh = env!("CARGO_BIN_EXE_ponsh");
        command.args(["-c", &format!("ponsh() {{ '{ponsh}' \"$@\"; }}; {script}")]);
        Self::spawn(home, &[], command)
    }

    /// Starts `command` at a terminal of its own, with a small environment.
    fn spawn(home: &Path, environment: &[(&str, &str)], mut command: Command) -> Self {
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .env("TERM", "xterm")
            .env("PS1", PROMPT)
            .envs(environment.iter().copied())
            .current_dir(home);
        let session = PtySession::spawn(command).expect("a pty is available and the shell starts");
        Terminal { session, seen: 0 }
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

    /// Types `keys`, which end with the key that completes, and waits until `word` is in
    /// the line. The editor holds the keys that follow for a moment only, so a test that
    /// goes on typing at once loses the completion on a busy machine.
    #[track_caller]
    fn complete(&mut self, keys: &str, word: &str) {
        self.send(keys);
        self.expect(word);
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
    terminal.run("echo $-", "himBH");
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
fn the_interrupt_key_ends_the_line_if_it_ends_any_part_of_a_pipeline() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("while true; do printf '<%s>' up; sleep 30 | :; done; echo not reached\r");
    terminal.expect("<up>");
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:130");

    // What makes nothing of the key, as a pager does, is waited for.
    terminal.send(
        "sleep 30 | sh -c 'trap \"\" INT; printf \"<%s>\" on; read x < /dev/tty; echo got:$x'; \
         echo not:$((1))\r",
    );
    terminal.expect("<on>");
    terminal.send(CTRL_C);
    terminal.expect("^C");
    terminal.send("line\r");
    terminal.expect("got:line");
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:130");
    assert!(!terminal.unseen().contains("not:1"));
}

/// A program that says so once it runs, and then waits.
const WAITING: &str = "sh -c 'printf \"<%s>\" up > /dev/tty; exec sleep 30'";

#[test]
fn a_line_goes_on_after_the_interrupt_key_where_there_is_a_trap_for_it() {
    let home = home();
    let sourced = format!("{WAITING}\necho in:$?\n");
    std::fs::write(home.path().join("sourced"), sourced).expect("the file is written");
    let mut terminal = Terminal::start(home.path());
    terminal.send("trap 'echo trapped' INT\r");
    terminal.expect(PROMPT);
    for (line, shown) in [
        ("{}; echo \"<$?|${PIPESTATUS[*]}>\"", "<130|130>"),
        // The status is that of the last one, whatever the others have died of.
        ("{unread} | :; echo \"<$?|${PIPESTATUS[*]}>\"", "<0|130 0>"),
        (": | {fed}; echo \"<$?|${PIPESTATUS[*]}>\"", "<130|0 130>"),
        ("! {}; echo \"<$?>\"", "<0>"),
        ("{} || echo or:$?", "or:130"),
        ("if {}; then :; else echo else:$?; fi", "else:130"),
        ("({}; echo not reached); echo \"<$?>\"", "<130>"),
        ("{ {}; echo in:$?; }", "in:130"),
        ("f() { {}; echo in:$?; }; f", "in:130"),
        ("eval \"{}; echo in:\\$?\"", "in:130"),
        (". ./sourced", "in:130"),
        ("trap : INT; {}; echo \"<$?>\"", "<130>"),
    ] {
        let program = if line.starts_with("eval") {
            WAITING.replace('"', "\\\"")
        } else {
            WAITING.to_owned()
        };
        // These say so only once the other end of the pipe is closed, or the key could still
        // reach the process there.
        let after = |wait: &str| WAITING.replacen("printf", &format!("{wait}; printf"), 1);
        let line = line
            .replace(
                "{unread}",
                &after("trap \"\" PIPE; while echo; do :; done 2> /dev/null"),
            )
            .replace("{fed}", &after("read x"))
            .replace("{}", &program);
        terminal.send(&format!("{line}\r"));
        terminal.expect("<up>");
        terminal.send(CTRL_C);
        // The line starts below what the terminal shows for the key.
        terminal.expect(&format!("^C\r\n{shown}\r\n"));
        terminal.expect(PROMPT);
    }
    // A job that was stopped is no different.
    terminal.send(&format!(
        "sh -c 'kill -STOP $$; {}'\r",
        &WAITING[7..WAITING.len() - 1]
    ));
    terminal.expect("Stopped");
    terminal.expect(PROMPT);
    terminal.send("fg; echo \"<$?>\"\r");
    terminal.expect("<up>");
    terminal.send(CTRL_C);
    terminal.expect("^C\r\n<130>\r\n");
    terminal.expect(PROMPT);
    let output = String::from_utf8_lossy(terminal.session.output()).into_owned();
    // The key reached the program alone.
    assert!(!output.contains("\ntrapped"), "{output:?}");
    assert!(!output.contains("\nnot reached"), "{output:?}");
}

#[test]
fn the_interrupt_key_ends_a_loop_where_there_is_a_trap_for_it() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("trap 'echo trapped' INT\r");
    terminal.expect(PROMPT);
    for line in [
        "while :; do {}; done",
        "while :; do {} | :; done",
        "until {}; do :; done",
        "for i in 1 2; do {} || :; done",
        "for ((;;)); do ({}); done",
        "select x in a; do {}; done <<< 1",
        "f() { while :; do {}; done; }; f",
        "f() { {}; }; while :; do f; done",
    ] {
        terminal.send(&format!(
            "{}; echo not reached\r",
            line.replace("{}", WAITING)
        ));
        terminal.expect("<up>");
        terminal.send(CTRL_C);
        terminal.expect(PROMPT);
        terminal.run("echo \"<$?|${PIPESTATUS[*]}>\"", "<130|130>");
    }
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("\nnot reached"));
}

#[test]
fn the_interrupt_key_ends_a_repetition_without_a_loop_where_there_is_a_trap_for_it() {
    let home = home();
    std::fs::write(home.path().join("again"), format!("{WAITING}\n. ./again\n"))
        .expect("the file is written");
    let mut terminal = Terminal::start(home.path());
    terminal.send("trap 'echo trapped' INT\r");
    terminal.expect(PROMPT);
    std::fs::write(home.path().join("waits"), WAITING).expect("the file is written");
    terminal.send("waits='sh ./waits'\r");
    terminal.expect(PROMPT);
    // How often the key may be needed: a first call may yet be the only one.
    for (line, keys) in [
        ("f() { {}; f; }; f", 2),
        ("f() { {} && :; f; }; f", 2),
        ("f() { false || { {}; f; }; }; f", 2),
        ("f() { {}; g; }; g() { {}; f; }; f", 3),
        ("f() { {}; eval f; }; f", 2),
        (". ./again", 2),
        ("mapfile -C \"$waits #\" -c 1 a < <(yes)", 1),
        // Nothing tells that this one is the same each time, but it gets deep.
        (
            "again='eval \"$waits\"; eval \"$again\"'; eval \"$again\"",
            4,
        ),
    ] {
        terminal.send(&format!(
            "{}; echo not reached\r",
            line.replace("{}", WAITING)
        ));
        for _ in 0..keys {
            terminal.expect("<up>");
            terminal.send(CTRL_C);
        }
        terminal.expect(PROMPT);
        terminal.run("echo \"<$?>\"", "<130>");
    }
    // A completion function is no command line, but waits for its programs too.
    terminal.send(&format!("c() {{ {WAITING}; c; }}; complete -F c cmd\r"));
    terminal.expect(PROMPT);
    terminal.send("cmd none\t");
    for _ in 0..2 {
        terminal.expect("<up>");
        terminal.send(CTRL_C);
    }
    // The line that is edited is shown again.
    terminal.expect("cmd");
    terminal.send("\x15echo \"<$((40 + 2))>\"\r");
    terminal.expect("\n<42>");
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("\nnot reached"));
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

/// A shell with a stopped job.
fn terminal_with_a_stopped_job(home: &Path) -> Terminal {
    let mut terminal = Terminal::start(home);
    stop_a_job(&mut terminal);
    terminal
}

/// Runs a job that stops itself, so that nothing has to be waited for.
fn stop_a_job(terminal: &mut Terminal) {
    terminal.send("sh -c 'kill -STOP $$; echo went on'\r");
    terminal.expect("[1]+  Stopped");
    terminal.expect(PROMPT);
}

#[test]
fn exit_has_to_be_repeated_while_a_job_is_stopped() {
    const WARNING: &str = "there are stopped jobs\r\n";
    let home = home();
    let mut terminal = terminal_with_a_stopped_job(home.path());
    terminal.send("exit 3; echo status:$?\r");
    terminal.expect(WARNING);
    terminal.expect("status:1\r\n");
    terminal.expect(PROMPT);
    // Another command in between, and the shell tells of the jobs again.
    terminal.run("echo between", "between");
    terminal.send("f() { eval exit; }; f\r");
    terminal.expect(WARNING);
    terminal.expect(PROMPT);
    terminal.run("echo between", "between");
    terminal.send(CTRL_D);
    terminal.expect(WARNING);
    terminal.expect(PROMPT);
    terminal.run("echo between", "between");
    // Not for a subshell, which ends alone.
    terminal.run("(exit 4); echo subshell:$?", "subshell:4");
    terminal.send("trap 'echo the end' EXIT\r");
    terminal.expect(PROMPT);
    terminal.send("exit\r");
    terminal.expect(WARNING);
    terminal.expect(PROMPT);
    terminal.send("exit\r");
    terminal.expect("the end\r\n");
}

#[test]
fn the_shell_ends_at_once_after_it_told_of_the_stopped_jobs() {
    let end = "trap 'echo the end' EXIT\r";
    for steps in [["jobs\r", "exit\r"], ["exit\r", CTRL_D], [CTRL_D, "exit\r"]] {
        let home = home();
        let mut terminal = terminal_with_a_stopped_job(home.path());
        terminal.send(end);
        terminal.expect(PROMPT);
        terminal.send(steps[0]);
        terminal.expect(PROMPT);
        // An empty line changes nothing.
        terminal.send("\r");
        terminal.expect(PROMPT);
        terminal.send(steps[1]);
        terminal.expect("the end\r\n");
    }
}

/// What the shell runs of itself around a line, by which a stopped job is neither told of
/// nor forgotten.
const AROUND_A_LINE: &[&str] = &[
    "PROMPT_COMMAND='echo pc'",
    "PROMPT_COMMAND=(true 'echo pc')",
    "PROMPT_COMMAND='jobs > list'",
    "f() { jobs > list; }; add-zsh-hook precmd f",
    "f() { true; }; add-zsh-hook precmd f",
    "f() { jobs > list; }; add-zsh-hook preexec f",
    "PS1='$(jobs > list)'$PS1",
    "trap 'jobs > list' DEBUG",
];

#[test]
fn what_runs_around_a_line_does_not_count_for_the_stopped_jobs() {
    const WARNING: &str = "there are stopped jobs\r\n";
    for setup in AROUND_A_LINE {
        for end in ["exit\r", CTRL_D] {
            let home = home();
            let mut terminal = terminal_with_a_stopped_job(home.path());
            terminal.send("trap 'echo the end' EXIT\r");
            terminal.expect(PROMPT);
            terminal.send(setup);
            terminal.send("\r");
            terminal.expect(PROMPT);
            terminal.run("echo ready:$((1))", "ready:1");
            terminal.send(end);
            terminal.expect(WARNING);
            terminal.expect(PROMPT);
            terminal.send(end);
            terminal.expect("the end\r\n");
        }
    }
}

#[test]
fn widgets_and_hooks_within_a_line_do_not_tell_of_the_stopped_jobs() {
    const WARNING: &str = "there are stopped jobs\r\n";
    let home = home();
    let mut terminal = terminal_with_a_stopped_job(home.path());
    terminal.send("w() { jobs > list; BUFFER='echo widget'; }; zle -N w; bindkey '^T' w\r");
    terminal.expect(PROMPT);
    terminal.send("bind -x '\"\\C-g\": jobs > list; READLINE_LINE=\"echo bound\"'\r");
    terminal.expect(PROMPT);
    terminal.send("c() { jobs > list; COMPREPLY=(completed); }; complete -F c true\r");
    terminal.expect(PROMPT);
    terminal.send("h() { jobs > list; }; add-zsh-hook chpwd h\r");
    terminal.expect(PROMPT);
    for (keys, shown) in [
        ("\x14", " widget"),
        ("\x07", " bound"),
        ("true c\t", "ompleted"),
    ] {
        terminal.complete(keys, shown);
        // The line is given up, and nothing has run since.
        terminal.send(CTRL_C);
        terminal.expect(PROMPT);
        terminal.send(CTRL_D);
        terminal.expect(WARNING);
        terminal.expect(PROMPT);
        terminal.run("echo between", "between");
    }
    terminal.send("cd /\r");
    terminal.expect(PROMPT);
    terminal.send("exit\r");
    terminal.expect(WARNING);
    terminal.expect(PROMPT);
}

#[test]
fn exit_in_a_trap_does_not_stay_for_a_stopped_job() {
    for (trap, line) in [
        ("trap 'exit 5' DEBUG", "echo reached:$((1))"),
        ("trap 'exit 5' ERR", "false; echo reached:$((1))"),
        ("trap 'exit 5' USR1", "kill -USR1 $$; echo reached:$((1))"),
    ] {
        let home = home();
        let script = format!("PS1='{PROMPT}' ponsh --norc -i; echo ended:$?");
        let mut terminal = Terminal::start_script(home.path(), &script);
        terminal.expect(PROMPT);
        stop_a_job(&mut terminal);
        terminal.send(trap);
        terminal.send("\r");
        terminal.expect(PROMPT);
        terminal.send(line);
        terminal.send("\r");
        terminal.expect("ended:5\r\n");
        assert!(!String::from_utf8_lossy(terminal.session.output()).contains("reached:1"));
    }
}

#[test]
fn arguments_that_exit_cannot_use_do_not_end_an_interactive_shell() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("exit abc; echo status:$?", "status:2");
    terminal.send("exit 1 2; echo not reached\r");
    terminal.expect("too many arguments\r\n");
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:2");
    terminal.send("for i in 1 2; do break abc; done; echo not reached\r");
    terminal.expect("numeric argument required\r\n");
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:2");
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("\nnot reached"));
}

/// A program that says when it runs, and then goes on until it is ended.
fn hold(tools: &Path) {
    script(
        tools,
        "hold",
        "#!/bin/sh\nprintf '[up]' > /dev/tty\nexec sleep 30\n",
    );
}

#[test]
fn a_program_run_through_command_is_a_job_of_its_own() {
    let (home, tools) = (home(), home());
    hold(tools.path());
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("command hold\r");
    terminal.expect("[up]");
    terminal.send(CTRL_Z);
    terminal.expect("[1]+  Stopped                    command hold");
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:148");
    terminal.send("fg\r");
    terminal.expect("command hold\r\n");
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:130");
    // It is shown as it was typed, like one that is called without `command`.
    terminal.send("command hold 'a  b' \"$HOME\" > /dev/null\r");
    terminal.expect("[up]");
    terminal.send(CTRL_Z);
    terminal.expect("Stopped                    command hold 'a  b' \"$HOME\" > /dev/null\r\n");
    terminal.expect(PROMPT);
}

#[test]
fn the_interrupt_key_leaves_a_select() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("select x in a b; do echo \"<$x>\"; done; echo not reached\r");
    terminal.expect("#? ");
    terminal.send("2\r");
    terminal.expect("<b>\r\n#? ");
    // The shell waits for the answer when the key comes.
    std::thread::sleep(Duration::from_millis(100));
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:130");
    assert!(!terminal.unseen().contains("not reached"));
}

#[test]
fn the_interrupt_key_ends_what_the_shell_itself_waits_for() {
    let home = home();
    unopened_pipe(home.path());
    let mut terminal = Terminal::start(home.path());
    for waiting in [
        ": < pipe",
        "cat < pipe",
        "echo a > pipe",
        ". ./pipe",
        "x=$(< pipe)",
        ". /dev/tty",
        "x=$(< /dev/tty)",
        "mapfile x",
        "mapfile -n 1 x",
        "read x",
        "read -s x",
        "asks() { local v; echo part; read -r v; }; x=$(asks)",
        "asks() { local v; echo part; read -r v 2>/dev/null; }; x=$(asks)",
    ] {
        // The key comes at any moment: before the shell waits, and while it does.
        for pause in [0, 100, 20_000] {
            terminal.send(&format!("printf '<%s>' up; {waiting}; echo not reached\r"));
            terminal.expect("<up>");
            std::thread::sleep(Duration::from_micros(pause));
            terminal.send(CTRL_C);
            terminal.expect(PROMPT);
            terminal.run("echo status:$?", "status:130");
        }
    }
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("\r\nnot reached"));
}

#[test]
fn the_interrupt_key_ends_a_substitution_in_a_function() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    let waiting = "asks() { local v; echo \"$(read -r v)\"; }; echo \"$(asks) $(asks)\"";
    for pause in [0, 100, 20_000] {
        terminal.send(&format!("printf '<%s>' up; {waiting}; echo not reached\r"));
        terminal.expect("<up>");
        std::thread::sleep(Duration::from_micros(pause));
        terminal.send(CTRL_C);
        terminal.expect(PROMPT);
        terminal.run("echo status:$?", "status:130");
    }
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("\r\nnot reached"));
}

/// Runs `line` in an interactive shell after `setup`. The shell is hit by the interrupt signal at
/// the moment when it makes its first process: too late for the process to know of it, and too
/// early for the signal to reach that as well. `None` if strace cannot be used here.
fn interrupted_in_fork(home: &Path, setup: &str, line: &str) -> Option<Terminal> {
    // It is delivered when the call begins. The C library holds signals back around it.
    let strace = "strace -f -qq -o /dev/null -e trace=clone -e inject=clone:signal=INT:when=1";
    let works = Command::new("sh")
        .args(["-c", &format!("{strace} true")])
        .output();
    if !works.is_ok_and(|output| output.status.success()) {
        eprintln!("skipped: strace cannot trace the shell here");
        return None;
    }
    let ponsh = env!("CARGO_BIN_EXE_ponsh");
    // The `sh` in between does not hand on the prompt by itself.
    let script = format!("PS1='{PROMPT}' {strace} '{ponsh}' --norc -i");
    let mut terminal = Terminal::start_script(home, &script);
    terminal.expect(PROMPT);
    terminal.send(&format!("{setup}\r"));
    terminal.expect(PROMPT);
    terminal.send(&format!("{line}\r"));
    Some(terminal)
}

#[test]
fn an_interrupt_that_comes_in_the_middle_of_a_fork_ends_the_new_process() {
    let home = home();
    for (setup, line) in [
        (":", "x=$(read -r v)"),
        (":", "x=$(read -r v; echo a)"),
        ("f() { local v; echo \"$(read -r v)\"; }", "x=$(f)"),
        // Processes that share the group of the shell.
        ("set +m", "(read -r v)"),
        ("set +m", "read -r v < /dev/tty | :"),
        // And a job of its own, which gets the terminal.
        (":", "(read -r v)"),
    ] {
        let line = format!("{line}; echo not reached");
        let Some(mut terminal) = interrupted_in_fork(home.path(), setup, &line) else {
            return;
        };
        terminal.expect(PROMPT);
        terminal.run("echo status:$?", "status:130");
        let output = String::from_utf8_lossy(terminal.session.output()).into_owned();
        assert!(!output.contains("\nnot reached"), "{line}: {output:?}");
    }
}

#[test]
fn an_interrupt_in_the_middle_of_a_fork_leaves_alone_what_it_is_not_for() {
    let home = home();
    // Nothing is ever written to it. The copies wait for it and not with `sleep`: the shell
    // starts a program much like it copies itself, and the signal would come then, too.
    let made = Command::new("mkfifo")
        .arg(home.path().join("never"))
        .status();
    assert!(made.is_ok_and(|status| status.success()), "mkfifo works");
    for (setup, line, shown) in [
        // The trap runs for it, once and in the shell alone.
        (
            "trap 'echo trapped' INT",
            "x=$(read -rt 0.1 v <> never; echo a); echo \"got $x\"",
            "\r\ntrapped\r\ngot a\r\n",
        ),
        (
            "set +m; trap 'echo trapped' INT",
            "(read -rt 0.1 v <> never; echo b); echo c",
            "\r\nb\r\ntrapped\r\nc\r\n",
        ),
        (
            "trap '' INT",
            "x=$(read -rt 0.1 v <> never; echo a); echo \"got $x\"",
            "\r\ngot a\r\n",
        ),
        // What runs in the background goes on, whether it has a group of its own or not.
        (
            ":",
            "{ read -rt 0.3 v <> never; echo done > made; } &",
            "ready> ",
        ),
        (
            "set +m",
            "{ read -rt 0.3 v <> never; echo done > made; } &",
            "ready> ",
        ),
    ] {
        let Some(mut terminal) = interrupted_in_fork(home.path(), setup, line) else {
            return;
        };
        terminal.expect(shown);
        if line.ends_with('&') {
            terminal.run("wait; cat made; rm made", "done");
        }
    }
}

#[test]
fn what_a_command_substitution_collects_goes_to_no_terminal() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("at() { [ -t 1 ] && echo terminal || echo none; [ -t 0 ] && echo in; }\r");
    terminal.expect(PROMPT);
    terminal.run("at", "terminal\r\nin");
    // Without a redirection, and with one.
    terminal.run("echo seen: $(at)", "seen: none in");
    terminal.send("also() { at 2>/dev/null; [[ -t 1 ]] && echo terminal; at; }\r");
    terminal.expect(PROMPT);
    terminal.run("echo seen: $(also)", "seen: none in none in");
    terminal.run(
        "op=-t; by() { [ \"$op\" 1 ] || echo none; }; echo \"seen:$(by)\"",
        "seen:none",
    );
    terminal.run("at", "terminal\r\nin");
}

/// Makes a pipe with the name `pipe` in `home`, which nobody opens the other end of.
fn unopened_pipe(home: &Path) {
    let made = Command::new("mkfifo").arg(home.join("pipe")).status();
    assert!(made.expect("mkfifo runs").success());
}

#[test]
fn the_interrupt_key_ends_a_wait_of_the_functions_the_shell_calls() {
    let home = home();
    unopened_pipe(home.path());
    let mut terminal = Terminal::start(home.path());
    terminal.send("stuck() { printf '<%s>' up; : < ~/pipe; echo not reached; }\r");
    terminal.expect(PROMPT);
    let interrupt = |terminal: &mut Terminal| {
        terminal.expect("<up>");
        std::thread::sleep(Duration::from_millis(50));
        terminal.send(CTRL_C);
    };
    // A widget: the line that is edited stays.
    terminal.send("zle -N stuck; bindkey '^Xw' stuck\r");
    terminal.expect(PROMPT);
    terminal.send("echo ab\x18w");
    interrupt(&mut terminal);
    terminal.run("c", "abc");
    // A completion: only that is given up.
    terminal.send("complete -F stuck tool; tool() { echo \"got $1\"; }\r");
    terminal.expect(PROMPT);
    terminal.send("tool x\t");
    interrupt(&mut terminal);
    terminal.run("y", "got xy");
    // What runs before the prompt.
    terminal.send("hook add precmd stuck\r");
    interrupt(&mut terminal);
    terminal.expect(PROMPT);
    terminal.send("hook remove precmd stuck; echo alive\r");
    terminal.expect("\r\nalive\r\n");
    terminal.expect(PROMPT);
    let output = String::from_utf8_lossy(terminal.session.output()).into_owned();
    assert!(!output.contains("not reached\r\n"), "{output:?}");
}

#[test]
fn the_interrupt_key_ends_a_wait_of_a_startup_file_and_of_a_command_string() {
    let home = home();
    unopened_pipe(home.path());
    let stuck = "printf '<%s>' up; : < ~/pipe; echo not reached";
    let mut terminal = Terminal::start_script(
        home.path(),
        &format!("ponsh --norc -i -c \"{stuck}\"; echo status:$?"),
    );
    terminal.expect("<up>");
    std::thread::sleep(Duration::from_millis(50));
    terminal.send(CTRL_C);
    terminal.expect("status:130\r\n");
    std::fs::write(home.path().join(".ponshrc"), stuck).expect("the scratch directory is ours");
    let mut terminal = Terminal::spawn(home.path(), &[], {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
        command.arg("-i");
        command
    });
    terminal.expect("<up>");
    std::thread::sleep(Duration::from_millis(50));
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo alive", "alive");
}

#[test]
fn a_background_job_that_reads_the_terminal_is_stopped() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("cat &\r");
    terminal.expect("[1] ");
    terminal.expect(PROMPT);
    std::thread::sleep(Duration::from_millis(300));
    terminal.send("jobs\r");
    terminal.expect("Stopped");
    terminal.expect(PROMPT);
    terminal.send("fg\r");
    terminal.expect("cat\r\n");
    terminal.send("through cat\r");
    terminal.expect("through cat\r\nthrough cat\r\n");
    terminal.send(CTRL_D);
    terminal.expect(PROMPT);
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
fn what_ends_while_the_prompt_waits_is_collected_at_once() {
    for (term, started) in [
        ("xterm", "(read -r < go; exit 3) &"),
        ("xterm", "{ cat go & } 2> /dev/null; disown"),
        ("xterm", ": <(cat go)"),
        ("dumb", "(read -r < go; exit 3) &"),
    ] {
        let home = home();
        let go = home.path().join("go");
        let made = Command::new("mkfifo").arg(&go).status();
        assert!(made.is_ok_and(|status| status.success()), "mkfifo works");
        let mut terminal = Terminal::start_with(home.path(), &[("TERM", term)], PROMPT);
        terminal.send(&format!("{started}\r"));
        terminal.expect(PROMPT);
        terminal.send("echo ty");
        terminal.expect(" ty");
        let shell = terminal.session.pid();
        let children = || {
            // Each thread has its own.
            let threads = std::fs::read_dir(format!("/proc/{shell}/task"));
            let of = |thread: std::fs::DirEntry| {
                std::fs::read_to_string(thread.path().join("children")).unwrap_or_default()
            };
            let threads = threads.expect("the threads of the shell").flatten();
            threads.map(of).collect::<String>()
        };
        assert_ne!(children(), "", "{started}: nothing was started");
        // This waits until the child has opened it, too.
        std::fs::write(&go, "\n").expect("the child reads");
        let deadline = Instant::now() + Duration::from_secs(20);
        while !children().is_empty() {
            assert!(
                Instant::now() < deadline,
                "{term}: {started}: {}",
                children()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        // What was typed is still there, and the job is still told of.
        terminal.send("ped\r");
        terminal.expect("\r\ntyped\r\n");
        if started.contains("exit 3") {
            terminal.expect("[1]+  Exit 3");
        }
        terminal.expect(PROMPT);
    }
}

#[test]
fn suspend_stops_the_shell_until_it_is_continued() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    let inner = format!("PS1='inner> ' {} -i --norc", env!("CARGO_BIN_EXE_ponsh"));
    terminal.send(&inner);
    terminal.send("\r");
    terminal.expect("inner> ");
    terminal.send("where=inside\r");
    terminal.expect("inner> ");
    terminal.send("suspend\r");
    terminal.expect("[1]+  Stopped");
    terminal.expect(PROMPT);
    terminal.run("echo $where.outside", ".outside");
    terminal.send("fg\r");
    terminal.expect("inner> ");
    terminal.send("echo $where:$?\r");
    terminal.expect("\r\ninside:0\r\n");
    terminal.expect("inner> ");
    // A subshell does not stop the shell it came from.
    terminal.send("(suspend); echo sub:$?\r");
    terminal.expect("cannot suspend: no job control");
    terminal.expect("sub:1\r\n");
    terminal.expect("inner> ");
    // A login shell has nobody to continue it, and stops only when it is told twice.
    terminal.send("exec -a -ponsh \"$0\" -i --norc\r");
    terminal.expect("inner> ");
    terminal.send("suspend\r");
    terminal.expect("suspend: cannot suspend a login shell");
    terminal.expect("inner> ");
    terminal.send("suspend -f\r");
    terminal.expect("Stopped");
    terminal.expect(PROMPT);
}

#[test]
fn suspend_needs_job_control() {
    let output = Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", "suspend; echo status:$?"])
        .output()
        .expect("ponsh runs");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "status:1\n");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("cannot suspend: no job control"),
        "{output:?}"
    );
}

#[test]
fn a_line_that_starts_with_a_blank_is_kept_out_unless_the_variable_says_otherwise() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run(" echo hidden", "hidden");
    terminal.run("echo first", "first");
    terminal.run("history", "    1  echo first");
    terminal.send("HISTCONTROL=ignoredups\r");
    terminal.expect(PROMPT);
    terminal.run(" echo shown", "shown");
    terminal.run(
        "history",
        "    1  echo first\r\n    2  history\r\n    3  HISTCONTROL=ignoredups\r\n    4   echo shown",
    );
}

/// Starts a shell with a history file of its own, at a terminal of the kind `term`.
fn with_history_file(home: &Path, term: &str) -> (Terminal, std::path::PathBuf) {
    let path = home.join("kept");
    let file = path.display().to_string();
    let environment = [("PONSH_HISTFILE", file.as_str()), ("TERM", term)];
    (Terminal::start_with(home, &environment, PROMPT), path)
}

#[test]
fn a_line_that_is_kept_out_of_the_history_comes_back_where_it_ran() {
    const CTRL_N: &str = "\x0e";
    const CTRL_P: &str = "\x10";
    for (term, older, newer) in [
        ("xterm", UP, "\x1b[B"),
        ("xterm", CTRL_P, CTRL_N),
        ("dumb", UP, "\x1b[B"),
        ("dumb", CTRL_P, CTRL_N),
    ] {
        let home = home();
        let (mut terminal, _) = with_history_file(home.path(), term);
        terminal.run("echo o'n'e", "one");
        terminal.run(" echo hid'd'en", "hidden");
        terminal.run("echo t'w'o", "two");
        terminal.send(&older.repeat(2));
        terminal.run("", "hidden");
        // It is the last one that ran now, and there once.
        terminal.send(&older.repeat(3));
        terminal.run("", "one");
        terminal.send(&older.repeat(3));
        terminal.send(newer);
        terminal.run("", "hidden");
        // It came back with its blank, or it would have been kept.
        terminal.run("history", "    1  echo t'w'o\r\n    2  echo o'n'e");
        terminal.send("set +o history\r");
        terminal.expect(PROMPT);
        terminal.run("echo qui'e't", "quiet");
        terminal.send("set -o history\r");
        terminal.expect(PROMPT);
        terminal.send(&older.repeat(2));
        terminal.run("", "quiet");
        // Without the blank it is a line like any other.
        terminal.send(&older.repeat(5));
        terminal.send(CTRL_A);
        terminal.send("\x04");
        terminal.run("", "hidden");
        terminal.run(
            "history",
            "    1  echo t'w'o\r\n    2  echo o'n'e\r\n    3  history\r\n    4  set +o history\r\n    \
             5  echo qui'e't\r\n    6  echo hid'd'en",
        );
    }
}

#[test]
fn a_line_that_is_kept_out_of_the_history_is_found_by_what_it_starts_with() {
    let home = home();
    let (mut terminal, _) = with_history_file(home.path(), "xterm");
    terminal.run(" echo hid'd'en", "hidden");
    terminal.run(" printf 'ot%s\\n' her", "other");
    terminal.run("echo o'n'e", "one");
    terminal.send(" ec");
    terminal.send(UP);
    terminal.run("", "hidden");
    terminal.send("bindkey '^Xp' history-beginning-search-backward\r");
    terminal.expect(PROMPT);
    terminal.send(" pr\x18p");
    terminal.run("", "other");
    // A command of several lines is one.
    terminal.send(" for x in 1 2; do\r");
    terminal.run("echo \"<$x>\"; done", "<1>\r\n<2>");
    terminal.send(UP);
    terminal.run("", "<1>\r\n<2>");
    // What a function of the user keeps out comes back too.
    terminal.send("quiet() { [[ $1 != *tok'en'* ]]; }; hook add addhistory quiet\r");
    terminal.expect(PROMPT);
    terminal.run("echo token | tr t T", "Token");
    terminal.send(UP);
    terminal.run("", "Token");
}

#[test]
fn a_line_that_is_kept_out_of_the_history_is_shown_to_nobody_who_does_not_step_to_it() {
    let home = home();
    let (mut terminal, _) = with_history_file(home.path(), "xterm");
    terminal.run("echo fir's't", "first");
    terminal.run("echo sec'o'nd", "second");
    terminal.run(" echo hid'd'en", "hidden");
    terminal.run("fc -l -1 -1", "2\t echo sec'o'nd");
    terminal.run(" echo hid'd'en", "hidden");
    terminal.send("!echo\r");
    terminal.expect("nd");
    terminal.run("", "second");
    terminal.run(" echo hid'd'en", "hidden");
    // The last word is that of the last command of the history.
    terminal.send("echo ");
    terminal.send("\x1b.");
    terminal.run("", "second");
    terminal.run(" echo hid'd'en", "hidden");
    terminal.send(CTRL_R);
    terminal.send("hid");
    terminal.expect("failing bck-i-search: hid_");
    terminal.send(CTRL_C);
    // The search goes on from a line that was stepped to, past the others.
    terminal.send(UP);
    terminal.send(CTRL_R);
    terminal.send("echo");
    terminal.expect("bck-i-search: echo_");
    terminal.run("", "second");
    // Nothing is suggested: the end of the line takes nothing in.
    terminal.run(" echo hid'd'en", "hidden");
    terminal.send(" echo hi");
    terminal.send(CTRL_E);
    terminal.run("", "hi");
    terminal.run(
        "history",
        "    1  echo fir's't\r\n    2  fc -l -1 -1\r\n    3  echo sec'o'nd",
    );
}

/// Whether any file below `directory` has `text` in it.
fn any_file_has(directory: &Path, text: &str) -> bool {
    let entries = std::fs::read_dir(directory).expect("the directory is there");
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return any_file_has(&path, text);
        }
        let bytes = std::fs::read(&path).unwrap_or_default();
        bytes
            .windows(text.len())
            .any(|window| window == text.as_bytes())
    })
}

#[test]
fn a_line_that_is_kept_out_of_the_history_is_never_in_a_file() {
    let home = home();
    let temporary = home.path().join("tmp");
    std::fs::create_dir(&temporary).expect("the directory is made");
    let (mut terminal, path) = with_history_file(home.path(), "xterm");
    terminal.send(&format!("export TMPDIR='{}'\r", temporary.display()));
    terminal.expect(PROMPT);
    terminal.run("echo fir's't", "first");
    terminal.run(" echo pass'word'", "password");
    terminal.send("set +o history\r");
    terminal.expect(PROMPT);
    terminal.run("echo pass'word'", "password");
    terminal.send("set -o history\r");
    terminal.expect(PROMPT);
    for line in [
        "history -w",
        "history -a",
        "history -d 1",
        "history export --bash exported",
        // The editor is given the last command of the history.
        "fc -e 'cp -t .' -1",
        "history -w",
    ] {
        assert!(!any_file_has(home.path(), "pass'word'"), "before {line}");
        // The line is stepped to and left again first.
        terminal.send(&UP.repeat(4));
        terminal.send("\x15");
        terminal.send(&format!("{line}\r"));
        terminal.expect(PROMPT);
        terminal.run(" echo pass'word'", "password");
        assert!(!any_file_has(home.path(), "pass'word'"), "after {line}");
    }
    terminal.send(UP);
    terminal.run("", "password");
    terminal.send("exit\r");
    let closed = terminal.session.wait_for(b"never printed", 0, TIMEOUT);
    assert!(matches!(closed, Err(WaitError::Closed)), "{closed:?}");
    assert!(history_with(&path, "exit").contains(&"exit".to_owned()));
    assert!(!any_file_has(home.path(), "pass'word'"));
}

#[test]
fn lines_that_are_kept_out_are_forgotten_with_the_history() {
    let home = home();
    let (mut terminal, _) = with_history_file(home.path(), "xterm");
    terminal.run("echo fir's't", "first");
    terminal.run(" echo hid'd'en", "hidden");
    terminal.send("history -c\r");
    terminal.expect(PROMPT);
    terminal.send(" echo hi");
    terminal.send(UP);
    terminal.run("", "hi");
    // A shell that remembers nothing does not remember these either.
    terminal.send("HISTSIZE=0\r");
    terminal.expect(PROMPT);
    terminal.run(" echo hid'd'en", "hidden");
    terminal.send(UP);
    terminal.run("echo empty", "empty");
}

#[test]
fn a_line_that_is_kept_out_stays_in_its_place_when_other_shells_add_to_the_history() {
    let home = home();
    let (mut terminal, path) = with_history_file(home.path(), "xterm");
    terminal.run("echo fir's't", "first");
    terminal.run(" echo hid'd'en", "hidden");
    let mut other = ponsh_history::History::open(&path, 7).expect("the history opens");
    let entry = ponsh_history::Entry {
        started: other.entries()[0].started + 1,
        ..ponsh_history::Entry::new("echo else'w'here")
    };
    other.add(entry).expect("the entry is written");
    terminal.run(" :; echo a'g'ain", "again");
    // From the newest: the line before this one, what the other shell ran, the line.
    terminal.send(&UP.repeat(3));
    terminal.run("", "hidden");
    // The file is written anew, without the command before the line.
    other.delete(0..1).expect("the file is written anew");
    terminal.run(" :; echo a'g'ain", "again");
    terminal.send(&UP.repeat(3));
    terminal.run("", "elsewhere");
}

#[test]
fn a_command_that_went_wrong_comes_back() {
    let home = home();
    let (mut terminal, _) = with_history_file(home.path(), "xterm");
    for (line, shown) in [
        ("echo syn'tax' )", "syntax error"),
        ("no-such-command", "command not found"),
        ("false", ""),
    ] {
        terminal.send(line);
        terminal.send("\r");
        terminal.expect(shown);
        terminal.expect(PROMPT);
        terminal.send(UP);
        terminal.send(CTRL_A);
        terminal.send("echo '<");
        terminal.send(CTRL_E);
        terminal.send(">' # ");
        terminal.expect("#");
        terminal.send(CTRL_C);
        terminal.expect(PROMPT);
        terminal.send("history 1\r");
        terminal.expect(line);
        terminal.expect(PROMPT);
    }
    terminal.send("sh -c 'echo \"<$0>\"; exec sleep 30' up\r");
    terminal.expect("<up>");
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    // A line that was given up does not come back.
    terminal.send("echo given up");
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.send(UP);
    terminal.send("\r");
    terminal.expect("<up>");
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
}

/// The commands that the history file at `path` has, once `wanted` is among them.
fn history_with(path: &Path, wanted: &str) -> Vec<String> {
    let mut commands = Vec::new();
    for _ in 0..100 {
        let history = ponsh_history::History::open(path, 9).expect("the history opens");
        commands = history
            .entries()
            .iter()
            .map(|entry| entry.command.clone())
            .collect();
        if commands.iter().any(|command| command == wanted) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    commands
}

#[test]
fn a_command_is_in_the_history_though_the_shell_does_not_see_it_end() {
    // The shell is gone when the command has run: a program has taken its place, or it
    // was killed.
    for last in ["exec sleep 0.1", "kill -KILL $$"] {
        let home = home();
        let path = home.path().join("kept");
        let file = path.display().to_string();
        let mut terminal = Terminal::start_with(home.path(), &[("PONSH_HISTFILE", &file)], PROMPT);
        terminal.run("echo first", "first");
        terminal.send(last);
        terminal.send("\r");
        assert_eq!(history_with(&path, last), ["echo first", last]);
    }
}

#[test]
fn a_line_that_names_an_earlier_command_runs_at_once_when_the_option_is_off() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo $((40 + 2))", "42");
    // The line is first shown with the command in its place, and runs on the next Return.
    terminal.send("!!\r");
    terminal.expect("+ 2))");
    assert!(!terminal.unseen().contains("42"), "{:?}", terminal.unseen());
    terminal.run("", "42");
    terminal.send("unsetopt hist_verify\r");
    terminal.expect(PROMPT);
    terminal.run("echo $((40 + 2))", "42");
    terminal.run("!!", "42");
}

#[test]
fn what_other_shells_ran_is_taken_in_unless_the_option_is_off() {
    for (option, found) in [
        ("setopt share_history", "1"),
        ("unsetopt share_history", "0"),
    ] {
        let home = home();
        let path = home.path().join("shared");
        let file = path.display().to_string();
        let mut terminal = Terminal::start_with(home.path(), &[("PONSH_HISTFILE", &file)], PROMPT);
        terminal.send(&format!("{option}\r"));
        terminal.expect(PROMPT);
        terminal.run("echo here", "here");
        let mut other = ponsh_history::History::open(&path, 7).expect("the history opens");
        let entry = ponsh_history::Entry::new("echo elsewhere");
        other.add(entry).expect("the entry is written");
        // The file is read again when the next prompt is drawn.
        terminal.run("echo again", "again");
        terminal.run("history | grep -c 'else[w]here'", found);
    }
}

/// A history file with the same two commands run over and over, and its size.
fn crowded_history(home: &Path) -> (String, u64) {
    let path = home.join("history");
    let mut history = ponsh_history::History::open(&path, 1).expect("the history opens");
    for started in 1..=3000 {
        let command = if started % 2 == 0 {
            "make"
        } else {
            "make test"
        };
        let entry = ponsh_history::Entry {
            started,
            ..ponsh_history::Entry::new(command)
        };
        history.add(entry).expect("the entry is written");
    }
    let size = std::fs::metadata(&path).expect("the file is there").len();
    (path.display().to_string(), size)
}

#[test]
fn a_shell_someone_types_to_tidies_a_crowded_history_file() {
    let home = home();
    let (path, before) = crowded_history(home.path());
    let mut terminal = Terminal::start_with(home.path(), &[("PONSH_HISTFILE", &path)], PROMPT);
    terminal.run("history | wc -l", "2");
    let after = std::fs::metadata(&path).expect("the file is there").len();
    assert!(after * 100 < before, "{after} bytes are left of {before}");
}

#[test]
fn a_shell_with_another_configuration_leaves_the_history_file_alone() {
    let home = home();
    let (path, before) = crowded_history(home.path());
    std::fs::write(home.path().join("other"), "FROM=other\n").expect("the home can be written");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
    command.args(["--rcfile", "other"]);
    let mut terminal = Terminal::spawn(home.path(), &[("PONSH_HISTFILE", &path)], command);
    terminal.expect(PROMPT);
    terminal.run("echo \"from:$FROM\"", "from:other");
    terminal.run("history | wc -l", "3");
    let after = std::fs::metadata(&path).expect("the file is there").len();
    assert!(after >= before, "{after} bytes are left of {before}");
}

#[test]
fn a_shell_that_remembers_nothing_leaves_the_history_file_alone() {
    let home = home();
    let (path, before) = crowded_history(home.path());
    let environment = [("PONSH_HISTFILE", path.as_str()), ("HISTSIZE", "0")];
    let mut terminal = Terminal::start_with(home.path(), &environment, PROMPT);
    terminal.run("history | wc -l", "0");
    let after = std::fs::metadata(&path).expect("the file is there").len();
    assert_eq!(after, before);
}

#[test]
fn a_file_that_a_command_made_is_drawn_as_a_file_on_the_next_line() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo zzfile", "zzfile");
    terminal.send("touch zzfile\r");
    terminal.expect(PROMPT);
    terminal.send("echo zzfile");
    // The file is looked up on the side. An answer that is late is shown with the next key.
    let drawn = (0..100).any(|_| {
        terminal.send(CTRL_E);
        let wait = Duration::from_millis(100);
        let found = terminal
            .session
            .wait_for(b"\x1b[4mzzfile", terminal.seen, wait);
        found.is_ok()
    });
    assert!(drawn, "{:?}", terminal.unseen());
}

#[test]
fn what_fc_runs_is_remembered_in_its_place() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo one", "one");
    terminal.run("fc -s one=two", "echo two\r\ntwo");
    terminal.run("fc -l", "1\t echo one\r\n2\t echo two");
    terminal.run("history 2", "    2  echo two\r\n    3  fc -l");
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
fn the_history_is_there_while_a_program_draws_the_prompt() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo kept:$((7))", "kept:7");
    terminal.send("exit\r");
    let closed = terminal.session.wait_for(b"never printed", 0, TIMEOUT);
    assert!(matches!(closed, Err(WaitError::Closed)), "{closed:?}");

    // The shell reads the history while the program works, not before it starts it.
    let program = script(
        home.path(),
        "slowprompt",
        "#!/bin/sh\nsleep 0.3\nprintf 'drawn> '\n",
    );
    let environment = [
        ("PONSH_PROMPT", program.as_str()),
        ("PONSH_PROMPT_WAIT", "10"),
    ];
    let mut terminal = Terminal::start_with(home.path(), &environment, "drawn> ");
    terminal.send(UP);
    terminal.send(UP);
    terminal.send("\r");
    terminal.expect("\r\nkept:7\r\n");
    // The prompt of before is shown at once; the keys do not wait for the new one.
    terminal.expect("drawn> ");
    terminal.send(UP);
    terminal.send("\r");
    terminal.expect("\r\nkept:7\r\n");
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

#[test]
fn quotes_in_the_commands_of_a_prompt_are_quotes() {
    let home = home();
    std::fs::write(
        home.path().join(".ponshrc"),
        "ll() { echo \"$#:$1\"; }; alias al=ll\n\
         PROMPT_COMMAND='last=\"<$?  $?>\"'\n\
         PS1='\\[\\e[1m\\]\"$(ll \"a  b\")\" ${last:+\"$last\"} $(al \"c  d\")\\[\\e[0m\\] ready> '\n\
         PS2='$(ll \"more  $(echo \"to  come\")\")`echo \"  \"`> '\n",
    )
    .expect("the scratch directory is writable");
    let mut terminal = Terminal::start(home.path());
    terminal.send("\r");
    terminal.expect("\x1b[1m\"1:a  b\" <0  0> 1:c  d\x1b[0m ready> ");
    // What a prompt runs leaves the status alone.
    terminal.send("PS1='$(/bin/sh -c \"exit 3\")'$PS1; false\r");
    terminal.expect("\x1b[1m\"1:a  b\" <1  1> 1:c  d\x1b[0m ready> ");
    terminal.send("echo \"one\r");
    terminal.expect("1:more  to  come  > ");
    terminal.send("two\"\r");
    terminal.expect("\r\none\r\ntwo\r\n");
    terminal.expect("ready> ");
    terminal.send("shopt -u promptvars; PS1='$(ll \"a\") \\$ '\r");
    terminal.expect("$(ll \"a\") $ ");
}

#[test]
fn the_name_of_a_directory_in_a_prompt_does_not_run() {
    let home = home();
    std::fs::write(
        home.path().join(".ponshrc"),
        "ran() { echo > ~/it-ran; }; u=\"'; ran; '\"\n\
         PS1='\\W|$(echo \\W)|$(echo '\\''\\W'\\'')|`echo \\W` ready> '\n",
    )
    .expect("the scratch directory is writable");
    let mut terminal = Terminal::start(home.path());
    terminal.send("mkdir $'a\\nran' \"$u\"; cd $'a\\nran'\r");
    terminal.expect("a^Jran|a^Jran|a^Jran|a^Jran ready> ");
    terminal.send("cd \"../$u\"\r");
    terminal.expect("'; ran; '|'; ran; '|_; ran; _|'; ran; ' ready> ");
    terminal.run("ls ~/it-ran 2>/dev/null || echo nothing ran", "nothing ran");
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
fn the_colors_are_those_the_variable_asks_for() {
    let home = home();
    let colors = [("PONSH_COLORS", "command=1;34:suggestion=2")];
    let mut terminal = Terminal::start_with(home.path(), &colors, PROMPT);
    terminal.send("echo colored-one");
    terminal.expect("\x1b[1;34mecho\x1b[0m");
    terminal.send("\r");
    terminal.expect(PROMPT);
    terminal.send("echo col");
    terminal.expect("\x1b[2mored-one\x1b[0m");
    terminal.send("\x15");
    // The variable is followed as it changes.
    terminal.send("PONSH_COLORS=command=35\r");
    terminal.expect(PROMPT);
    terminal.send("echo");
    terminal.expect("\x1b[35mecho\x1b[0m");
}

#[test]
fn the_further_lines_of_a_command_start_with_their_prompt() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("echo \"one\r");
    // The line break, which the terminal adds a return to, and the prompt after it.
    terminal.expect("\x1b[K\r\r\n> ");
    // The color of the text ends before the line does, and goes on after the prompt.
    terminal.send("two");
    terminal.expect("\x1b[33m\"one\x1b[0m\x1b[K\r\r\n> \x1b[33mtwo\x1b[0m");
    terminal.send("\"\r");
    terminal.expect("\r\none\r\ntwo\r\n");
    terminal.expect(PROMPT);
    // The variable says what the prompt is, with what does not show marked as in PS1.
    terminal.send("PS2='\\[\\e[2m\\]more: \\[\\e[0m\\]'\r");
    terminal.expect(PROMPT);
    terminal.send("for x in a b\r");
    terminal.expect("\x1b[K\r\r\n\x1b[2mmore: \x1b[0m");
    // The cursor is where the text goes on, after the six columns of the prompt.
    terminal.send("do echo $x; done");
    terminal.expect("\r\x1b[22C");
    terminal.send("\r");
    terminal.expect("\r\na\r\nb\r\n");
    terminal.expect(PROMPT);
    // With nothing in the variable there is no prompt.
    terminal.send("PS2=\r");
    terminal.expect(PROMPT);
    terminal.send("echo \"three\r");
    terminal.expect("\x1b[K\r\r\n\x1b[J");
    terminal.send("four\"\r");
    terminal.expect("\r\nthree\r\nfour\r\n");
    terminal.expect(PROMPT);
    // A command that the prompt runs can be stopped, and what it writes is drawn over.
    terminal.send("PS2='$(echo noise >&2; sleep 30)> '\r");
    terminal.expect(PROMPT);
    terminal.send("printf '%s|' \"five\r");
    terminal.expect("noise");
    terminal.send("\x03");
    terminal.expect("\x1b[K\r\r\n> ");
    terminal.send("six\"\r");
    terminal.expect("\r\nfive\r\nsix|");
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
fn the_line_is_edited_by_characters_in_the_locale_c() {
    let home = home();
    let mut terminal = Terminal::start_with(home.path(), &[("LC_ALL", "C")], PROMPT);
    // What is typed is shown as it is, and a key goes over one character.
    terminal.send("echo あいう\x7f");
    terminal.send(LEFT);
    terminal.run("-", "あ-い");
    // For a function the cursor is where `${BUFFER:0:CURSOR}` ends, which are bytes here.
    terminal.send("cut() { BUFFER=${BUFFER:0:CURSOR}; }; zle -N cut; bindkey '^Xc' cut\r");
    terminal.expect(PROMPT);
    terminal.send("echo あい");
    terminal.send(LEFT);
    terminal.send("\x18c");
    terminal.run("", "あ");
    // It cannot be put inside a character.
    terminal.send("back() { CURSOR=$((CURSOR - 1)); }; zle -N back; bindkey '^Xb' back\r");
    terminal.expect(PROMPT);
    terminal.send("echo あい");
    terminal.send("\x18b");
    terminal.run("-", "あ-い");
}

#[test]
fn a_cursor_set_inside_a_character_goes_on_the_way_it_went() {
    let home = home();
    let mut terminal = Terminal::start_with(home.path(), &[("LC_ALL", "C")], PROMPT);
    // Each puts the cursor of a line somewhere, and what is typed then shows where it is.
    for (key, commands) in [
        ("f", "CURSOR=$((CURSOR + 1))"),
        ("b", "CURSOR=$((CURSOR - 1))"),
        ("e", "CURSOR=999"),
        ("n", "CURSOR=-1"),
        // The place it had in another text says nothing, so it goes to the start of う.
        ("t", "BUFFER='echo うえ' CURSOR=6"),
    ] {
        terminal.send(&format!(
            "w{key}() {{ {commands}; }}; zle -N w{key}; bindkey '^X{key}' w{key}\r"
        ));
        terminal.expect(PROMPT);
    }
    let cases = [
        ("\x18f", "あ-いう"),
        ("\x18f\x18f", "あい-う"),
        ("\x18f\x18f\x18b", "あ-いう"),
        ("\x18e", "あいう-"),
        ("\x18f\x18n", "あ-いう"),
        ("\x01\x18t", "-うえ"),
    ];
    for (keys, expected) in cases {
        terminal.send("echo あいう");
        terminal.send(&LEFT.repeat(3));
        terminal.send(keys);
        terminal.run("-", expected);
    }
}

#[test]
fn a_function_takes_the_place_of_typing_a_character() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("typed() { if [[ $KEYS == x ]]; then LBUFFER+=X; else zle .self-insert; fi; }\r");
    terminal.expect(PROMPT);
    terminal.send("zle -N self-insert typed\r");
    terminal.expect(PROMPT);
    terminal.run("echo axb-\u{3042}", "aXb-\u{3042}");
    // What is typed in a row is still undone together.
    terminal.send("echo gone");
    terminal.send("\x1f");
    terminal.run("kept", "kept");
    // The character is in the text as soon as the function asks for it.
    terminal.send("typed() { zle .self-insert; [[ $KEYS == [ab] ]] && LBUFFER+=_; }\r");
    terminal.expect(PROMPT);
    terminal.run("echo ab", "a_b_");
    // A function that asks for typing by its name gets the editor's own.
    terminal.send("typed() { zle self-insert; }\r");
    terminal.expect(PROMPT);
    terminal.run("echo same", "same");
    // Without its function a widget is the editor's own again.
    terminal.send("unset -f typed\r");
    terminal.expect(PROMPT);
    terminal.run("echo ${KEYS-unset}", "unset");
    // Of a key sequence the last key is what is typed.
    terminal.send("bindkey '^Xj' self-insert\r");
    terminal.expect(PROMPT);
    terminal.send("echo \x18j");
    terminal.run("", "j");
    // A widget that a key sequence leads to sees the sequence.
    terminal
        .send("keys() { BUFFER=\"echo ${#KEYS}:${KEYS:1}\"; }; zle -N keys; bindkey '^Xk' keys\r");
    terminal.expect(PROMPT);
    terminal.send("\x18k");
    terminal.run("", "2:k");
}

#[test]
fn what_is_put_off_runs_once_the_prompt_is_there() {
    let home = home();
    let marker = home.path().join("marker");
    let startup = "defer -c 'echo ran > \"$HOME/marker\"; echo unseen'\n\
                   [ -e \"$HOME/marker\" ] || echo not-yet\n";
    std::fs::write(home.path().join(".ponshrc"), startup).expect("the home can be written");
    let mut terminal = Terminal::start(home.path());
    assert!(terminal.session.output().starts_with(b"not-yet"));
    // Nothing is typed: the shell does the work on its own.
    let started = std::time::Instant::now();
    while !marker.exists() {
        assert!(started.elapsed() < TIMEOUT, "the command never ran");
        std::thread::sleep(Duration::from_millis(10));
    }
    terminal.run("echo status:$?", "status:0");
    assert!(
        !terminal
            .session
            .output()
            .windows(6)
            .any(|part| part == b"unseen")
    );
}

#[test]
fn a_line_typed_early_finds_the_work_done() {
    let home = home();
    let startup = "defer -c 'sleep 0.3; first=1'\ndefer -c 'second=$first-2'\n\
                   defer -c 'complete -W alphabet mycommand'\nshow() { echo \"shown:$1\"; }\n\
                   defer -1 show 'a  b'\n";
    std::fs::write(home.path().join(".ponshrc"), startup).expect("the home can be written");
    let mut terminal = Terminal::start(home.path());
    terminal.send("echo \"got:$second\"\r");
    terminal.expect("shown:a  b\r\n");
    terminal.expect("got:1-2\r\n");
    terminal.expect(PROMPT);
    terminal.send("mycommand al\t");
    terminal.expect(" alphabet ");
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    // One that is put off from the prompt runs before the next line does.
    terminal.send("defer -c 'late=yes'\r");
    terminal.expect(PROMPT);
    terminal.run("echo \"late:$late\"", "late:yes");
}

#[test]
fn keys_typed_during_work_that_was_put_off_are_kept() {
    let home = home();
    let startup = "defer sleep 0.5\n";
    std::fs::write(home.path().join(".ponshrc"), startup).expect("the home can be written");
    let mut terminal = Terminal::start(home.path());
    std::thread::sleep(Duration::from_millis(100));
    // Half a line arrives while the work runs, the rest after it.
    terminal.send("echo key");
    std::thread::sleep(Duration::from_millis(800));
    terminal.send("s:kept\r");
    terminal.expect("\r\nkeys:kept\r\n");
    terminal.expect(PROMPT);
}

#[test]
fn work_that_is_put_off_leaves_the_terminal_and_the_shell_usable() {
    let home = home();
    // A program, one that does not end, and one that puts itself off again.
    let startup = "defer /bin/true\ndefer sleep 30\n\
                   again() { count=$((count + 1)); defer again; }\ndefer again\n";
    std::fs::write(home.path().join(".ponshrc"), startup).expect("the home can be written");
    let mut terminal = Terminal::start(home.path());
    // The shell is in the middle of the sleep, which the interrupt key ends.
    std::thread::sleep(Duration::from_millis(300));
    let started = std::time::Instant::now();
    terminal.send(CTRL_C);
    terminal.run("echo alive", "alive");
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "the key did not end the wait"
    );
    // The one that puts itself off runs once for a prompt, not without end.
    terminal.send("echo \"count:$((count < 5))\"\r");
    terminal.expect("count:1\r\n");
    terminal.expect(PROMPT);
    // A program that is interrupted gets the terminal back as a person left it.
    terminal.send("sleep 30\r");
    std::thread::sleep(Duration::from_millis(300));
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run(
        "stty -a | tr ' ;' '\\n\\n' | grep -c -x -e icanon -e echo -e isig",
        "3",
    );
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

/// A shell of which every process is held for some time at the point of a system call that
/// `inject` tells strace of; `None` if strace cannot do that here.
fn held_back(home: &Path, inject: &str) -> Option<Terminal> {
    let call = inject.split(':').next().expect("the name of a call");
    let options = format!("-f -qq -e trace={call} -e inject={inject} -o /dev/null");
    let mut strace = Command::new("strace");
    strace.args(options.split(' ')).arg("true");
    if !strace.output().is_ok_and(|output| output.status.success()) {
        eprintln!("skipped: strace cannot trace the shell here");
        return None;
    }
    let mut command = Command::new("strace");
    command.args(options.split(' '));
    command.args([env!("CARGO_BIN_EXE_ponsh"), "-i"]);
    let mut terminal = Terminal::spawn(home, &[], command);
    terminal.expect(PROMPT);
    Some(terminal)
}

/// Types `command`, and the suspend key as soon as the command has the terminal.
fn suspend_early(terminal: &mut Terminal, command: &str) {
    let shell = terminal.session.foreground().expect("the shell runs");
    terminal.send(&format!("{command}\r"));
    let deadline = Instant::now() + TIMEOUT;
    while terminal
        .session
        .foreground()
        .is_ok_and(|group| group == shell)
    {
        assert!(
            Instant::now() < deadline,
            "{command} never got the terminal"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    suspend(terminal);
}

/// Stops what runs with the suspend key, and looks whether it is a job then.
fn suspend(terminal: &mut Terminal) {
    terminal.send(CTRL_Z);
    terminal.expect("Stopped");
    terminal.expect(PROMPT);
    terminal.run("jobs | grep -c Stopped", "1");
}

#[test]
fn the_suspend_key_stops_a_program_that_has_not_started_yet() {
    let home = home();
    let Some(mut terminal) = held_back(home.path(), "ioctl:delay_exit=2000000:when=1") else {
        return;
    };
    suspend_early(&mut terminal, "sleep 0.1 && echo slept");
    terminal.send("fg\r");
    terminal.expect(PROMPT);
    terminal.run("echo $? $(jobs | wc -l)", "0 0");
}

#[test]
fn the_suspend_key_stops_what_starts_programs_in_a_subshell_or_a_script() {
    let home = home();
    let script = home.path().join("script");
    let text = format!(
        "#!{}\necho go; sleep 1; echo in:$?\n",
        env!("CARGO_BIN_EXE_ponsh")
    );
    std::fs::write(&script, text).expect("the script is written");
    // Without a line that says what runs it, the shell first tries it as a program.
    let plain = home.path().join("plain");
    std::fs::write(&plain, "sleep 0.1; echo in:$?\n").expect("the script is written");
    for file in [&script, &plain] {
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(file, mode).expect("the script can be run");
    }
    for command in [
        "(echo go; sleep 1; echo in:$?)",
        "./script",
        "./plain",
        "(echo go; ./plain; :)",
    ] {
        let Some(mut terminal) = held_back(home.path(), "execve:delay_enter=1000000") else {
            return;
        };
        if command == "./plain" {
            suspend_early(&mut terminal, command);
        } else {
            terminal.send(&format!("{command}\r"));
            terminal.expect("\r\ngo\r\n");
            // The program is about to start, and held back for longer than this.
            std::thread::sleep(Duration::from_millis(200));
            suspend(&mut terminal);
        }
        terminal.send("fg\r");
        terminal.expect("\r\nin:0\r\n");
        terminal.expect(PROMPT);
        terminal.run("echo $? $(jobs | wc -l)", "0 0");
    }
}

#[test]
fn the_last_argument_is_that_of_the_line_before() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("PROMPT_COMMAND='true asked'; f() { true hooked; }; hook add precmd f; hook add preexec f; PS1='$(true shown)'$PS1\r");
    terminal.expect(PROMPT);
    terminal.send("mkdir -p some/where\r");
    terminal.expect(PROMPT);
    terminal.run("cd $_; echo \"${PWD##*/} $_\"", "where some/where");
    terminal.send("_tool() { true completed; COMPREPLY=(word); }; complete -F _tool tool; tool() { :; }; true one\r");
    terminal.expect(PROMPT);
    terminal.send("tool \t");
    terminal.expect("word");
    terminal.send("; true two\r");
    terminal.expect(PROMPT);
    terminal.run("echo \"[$_]\"", "[two]");
}

#[test]
fn a_copy_of_the_shell_names_no_file_in_its_errors_either() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("echo 'f() { nosuch_command; }' > lib; . ./lib\r");
    terminal.expect(PROMPT);
    terminal.run("(f) 2>&1 | grep -c '^[.]/lib'", "0");
    terminal.run(
        "x=$(f 2>&1); echo \"<${x##*: }> ${x%%/lib*}\" | grep -c '[.]$'",
        "0",
    );
}

#[test]
fn a_paste_that_never_ends_is_left_with_the_interrupt_key() {
    // Three times what the editor takes for a pause, for a machine that is busy.
    let pause = Duration::from_millis(1500);
    let home = home();
    let mut terminal = Terminal::start(home.path());
    // A paste that is held up on its way is still one paste: its line break runs nothing.
    terminal.send("\x1b[200~echo held");
    std::thread::sleep(pause);
    terminal.send("\recho up\x1b[201~");
    terminal.run("", "held\r\nup");
    // One whose end never comes takes the keys, until the interrupt key after a pause.
    terminal.send("\x1b[200~echo stuck");
    std::thread::sleep(pause);
    terminal.send("\x03");
    terminal.run("", "stuck");
    // In the middle of a paste the byte of that key is text like any other.
    terminal.send("\x1b[200~echo a\x03b | od -An -c\x1b[201~");
    terminal.run("", "   a 003   b  \\n");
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

/// A stand-in for starship. It draws a prompt of three parts and a prompt at the right, with
/// the marks between the parts that the configuration it is given asks for, and takes its
/// time. The second part counts the prompts drawn, as a part does that changes without
/// the shell knowing why.
const STARSHIP: &str = r#"#!/bin/sh
sleep 0.2
status=0
right=no
for argument in "$@"; do
    case $argument in
    --right) right=yes ;;
    --status=*) status=${argument#--status=} ;;
    esac
done
separator=
if grep -q '$directory.u001f$package.u001f$character' "$STARSHIP_CONFIG"; then
    separator=$(printf '\037')
fi
if [ "$right" = yes ]; then
    printf 'R%s' "$status"
    exit
fi
count=$(cat "$HOME/count" 2>/dev/null || echo 0)
count=$((count + 1))
echo "$count" > "$HOME/count"
mark=ok
[ "$status" = 0 ] || mark=bad
directory=${PWD##*/}
[ -e "$HOME/whole" ] && directory="~${PWD#"$HOME"}"
printf '%s%s%s%s%s' "$directory:" "$separator" "n$count " "$separator" "$mark> "
"#;

/// A shell whose prompts the stand-in for starship draws.
fn with_starship(home: &Path) -> Terminal {
    let tools = home.join("tools");
    std::fs::create_dir_all(home.join(".config")).expect("the scratch directory is writable");
    std::fs::create_dir_all(&tools).expect("the scratch directory is writable");
    std::fs::write(
        home.join(".config/starship.toml"),
        "format = '$directory$package$character'\nright_format = '$status'\n",
    )
    .expect("the scratch directory is writable");
    let program = script(&tools, "starship", STARSHIP);
    let environment = [
        ("PONSH_PROMPT", program.as_str()),
        ("PONSH_PROMPT_WAIT", "10"),
    ];
    let work = home.join("work");
    std::fs::create_dir_all(&work).expect("the scratch directory is writable");
    let mut terminal = Terminal::start_with(home, &environment, "n1 ok> ");
    terminal.send(" cd work\r");
    terminal
}

#[test]
fn the_parts_of_a_prompt_of_starship_are_shown_before_starship_draws_them() {
    let home = home();
    let mut terminal = with_starship(home.path());
    // A directory that has not been seen: the prompt of before stays until starship has
    // drawn the new one.
    terminal.expect("work:n2 ok> ");
    // Now every part is known, so the prompt is there at once, with the count that was
    // drawn last. Starship draws the next count, and that takes its place.
    terminal.send(" true\r");
    terminal.expect("work:n2 ok> ");
    terminal.expect("work:n3 ok> ");
    // The mark of a command that failed has not been drawn before.
    terminal.send(" false\r");
    terminal.expect("work:n4 bad> ");
    terminal.send(" false\r");
    terminal.expect("work:n4 bad> ");
    terminal.expect("work:n5 bad> ");
    terminal.send(" true\r");
    terminal.expect("work:n5 ok> ");
    terminal.expect("work:n6 ok> ");
    // What is typed while starship works is kept.
    terminal.send(" echo typed:$((2 + 3))\r");
    terminal.expect("\r\ntyped:5\r\n");
}

#[test]
fn a_prompt_of_starship_that_comes_after_the_line_is_still_learned_from() {
    let home = home();
    let mut terminal = with_starship(home.path());
    terminal.expect("work:n2 ok> ");
    // The second line is typed before starship has drawn the prompt it is typed at. That
    // prompt, the third, is never shown, but the one after the line starts from it.
    terminal.send(" true\r sleep 0.5\r");
    terminal.expect("work:n2 ok> ");
    terminal.expect("work:n3 ok> ");
    terminal.expect("work:n4 ok> ");
}

#[test]
fn the_shell_writes_the_directory_into_a_prompt_of_starship_itself() {
    let home = home();
    // The stand-in writes the directory the way starship does.
    std::fs::write(home.path().join("whole"), "").expect("the scratch directory is writable");
    let mut terminal = with_starship(home.path());
    terminal.expect("~/work:n2 ok> ");
    // A directory that has not been seen. The count has to be guessed, but the name of
    // the directory is right before starship has drawn it.
    terminal.send(" mkdir sub; cd sub\r");
    terminal.expect("~/work/sub:n2 ok> ");
    terminal.expect("~/work/sub:n3 ok> ");
}

#[test]
fn the_prompt_at_the_right_is_shown_while_the_line_leaves_room() {
    let home = home();
    let mut terminal = with_starship(home.path());
    terminal.expect("work:n2 ok> ");
    // The prompt at the right ends one column before the edge of the terminal, which the
    // test kit makes 120 columns wide.
    let columns: usize = 120;
    let at_the_right = format!("\x1b[K\x1b[{}GR0", columns - 2);
    terminal.send(" true\r");
    terminal.expect(&at_the_right);
    terminal.send(" false\r");
    terminal.expect(&format!("\x1b[K\x1b[{}GR1", columns - 2));
    // A line that reaches the prompt at the right takes its place.
    let long = "x".repeat(columns - 12);
    terminal.send(&format!(" echo {long}"));
    terminal.expect(&long);
    let after = terminal.unseen();
    assert!(!after.contains("GR1"), "{after:?}");
    terminal.send("\r");
    terminal.expect(&format!("\r\n{long}\r\n"));
}

#[test]
fn a_prompt_program_that_fails_leaves_the_prompt_of_the_shell() {
    let home = home();
    let mut terminal = Terminal::start_with(home.path(), &[("PONSH_PROMPT", "/bin/false")], PROMPT);
    terminal.run("echo works", "works");
}

/// A stand-in for carapace that knows the command `mytool` and nothing else. It takes
/// longer than the editor holds keys back for an answer, as it may on a busy machine, so
/// that a test which does not wait for the answer fails every time and not now and then.
const CARAPACE: &str = r#"#!/bin/sh
sleep 0.15
echo "$*" >> "$HOME/.started"
if [ "$1" = --list ]; then
    echo "mytool a tool for the tests"
    exit 0
fi
[ "$1" = mytool ] || exit 0
echo "$*" >> "$HOME/asked"
[ -f "$HOME/slow" ] && sleep 2
while read -r line; do case $line in SigBlk*|SigIgn*) echo "$line";; esac; done < "/proc/$$/status" > "$HOME/signals" 2>/dev/null
cat <<'ANSWER'
{"version":"v1","nospace":"=","values":[
 {"value":"build","display":"build","description":"Build the thing","tag":"commands"},
 {"value":"bundle","display":"bundle","description":"Bundle the thing","tag":"commands"},
 {"value":"if=~/my disk","display":"my disk","description":"A disk","tag":"files"},
 {"value":"--level=","display":"--level","description":"How much","tag":"flags"}]}
ANSWER
"#;

/// Starts a shell in `home` whose carapace is the stand-in in `tools`.
fn completing(home: &Path, tools: &Path) -> Terminal {
    script(tools, "carapace", CARAPACE);
    let path = format!("{}:/usr/bin:/bin", tools.display());
    Terminal::start_with(home, &[("PATH", &path)], PROMPT)
}

#[test]
fn a_function_completes_the_name_of_a_command_and_a_line_with_nothing_on_it() {
    let (home, tools) = (home(), home());
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("deploy() { echo deployed; }\r");
    terminal.expect(PROMPT);
    terminal.send(
        "_first() { echo \"$1:$COMP_CWORD\" > seen; \
         COMPREPLY=($(compgen -W 'deploy destroy' -- \"$2\")); }; complete -F _first -I\r",
    );
    terminal.expect(PROMPT);
    terminal.run("dep\t", "deployed");
    terminal.run("cat seen", "_InitialWorD_:0");
    // Without it, nothing is completed where nothing is typed.
    terminal.send("_none() { echo \"$1\" > seen; COMPREPLY=(deploy); }; complete -F _none -E\r");
    terminal.expect(PROMPT);
    terminal.run("\t", "deployed");
    terminal.run("cat seen", "_EmptycmD_");
}

#[test]
fn the_descriptions_that_a_function_writes_after_its_words_are_shown_apart() {
    let (home, tools) = (home(), home());
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("cob() { echo \"[$*]\"; }\r");
    terminal.expect(PROMPT);
    // The way the scripts that cobra makes for bash lay out several candidates.
    terminal.send(
        "_cob() { COMPREPLY=('apply   (Apply a change)' 'attach  (Attach to it)'); }; \
         complete -F _cob cob\r",
    );
    terminal.expect(PROMPT);
    terminal.send("cob a\t");
    terminal.expect("Attach to it");
    // The first is chosen when the menu opens; the key moves on to the second.
    terminal.send("\t\r");
    terminal.run("", "[attach]");
}

#[test]
fn tab_completes_files_and_opens_a_menu_for_several() {
    let (home, tools) = (home(), home());
    for name in ["alpha.txt", "beta", "my file.txt"] {
        std::fs::write(home.path().join(name), "").expect("the scratch directory can be written");
    }
    std::fs::create_dir_all(home.path().join("alpine/inner")).expect("a directory");
    std::fs::write(home.path().join("alpine/inner/leaf"), "").expect("a file");
    std::fs::create_dir(home.path().join("alpine/other")).expect("a directory");
    let mut terminal = completing(home.path(), tools.path());
    // One candidate is taken at once, and quoted.
    terminal.complete("echo be\t", "beta");
    terminal.run("", "beta");
    terminal.run("echo my\t", "my file.txt");
    // Several: the word grows as far as they agree, and a menu shows them.
    terminal.send("echo al\t");
    terminal.expect("alpha.txt");
    terminal.expect("alpine/");
    terminal.send("\t\r");
    terminal.run("", "alpine/");
    // What is typed narrows the menu.
    terminal.send("echo al\t");
    terminal.expect("alpine/");
    terminal.send("x");
    terminal.expect("filter: x");
    terminal.send("\r");
    terminal.run("", "alpha.txt");
    // A slash takes the directory and goes on inside it.
    terminal.send("echo alpine/\t");
    terminal.expect("other/");
    terminal.send("/");
    terminal.run("", "alpine/inner/leaf");
    // Only directories follow cd.
    terminal.send("cd al\t\r");
    terminal.expect(PROMPT);
    terminal.run("pwd", &home.path().join("alpine").display().to_string());
}

#[test]
fn a_tilde_in_the_name_of_a_file_is_completed_as_that() {
    let (home, tools) = (home(), home());
    for name in ["x=~", "k=a:~", "~z"] {
        std::fs::write(home.path().join(name), "").expect("the scratch directory can be written");
    }
    std::fs::create_dir(home.path().join("d=~")).expect("a directory");
    std::fs::write(home.path().join("d=~/leaf"), "").expect("a file");
    let mut terminal = completing(home.path(), tools.path());
    terminal.complete("printf '<%s>\\n' x\t", "~");
    terminal.run("", "<x=~>");
    terminal.complete("printf '<%s>\\n' k=\t", "~");
    terminal.run("", "<k=a:~>");
    // What is looked into is the directory of that name, also where the tilde was typed.
    terminal.complete("printf '<%s>\\n' d=~/l\t", "leaf");
    terminal.run("", "<d=~/leaf>");
    // A tilde that was typed in quotes is no home directory either.
    terminal.complete("printf '<%s>\\n' \\~\t", "z");
    terminal.run("", "<~z>");
}

#[test]
fn a_tilde_that_was_typed_for_the_home_directory_stays_that() {
    let (home, tools) = (home(), home());
    std::fs::write(home.path().join("my disk"), "").expect("a file");
    let disk = home.path().join("my disk").display().to_string();
    let mut terminal = completing(home.path(), tools.path());
    terminal.complete("printf '<%s>\\n' ~/my\t", "disk");
    terminal.run("", &format!("<{disk}>"));
    // The words of carapace have all of the word in them.
    terminal.send("mytool() { printf '<%s>\\n' \"$@\"; }\r");
    terminal.expect(PROMPT);
    terminal.complete("mytool if=~/my\t", "disk");
    terminal.run("", &format!("<if={disk}>"));
    // So have those of a function, if it is told not to cut words at the equals sign.
    terminal.send(
        "_disk() { COMPREPLY=('if=~/my disk'); compopt -o filenames; }; \
         complete -F _disk disk; disk() { mytool \"$@\"; }\r",
    );
    terminal.expect(PROMPT);
    terminal.send("COMP_WORDBREAKS=' '\r");
    terminal.expect(PROMPT);
    terminal.complete("disk if=~/my\t", "disk");
    terminal.run("", &format!("<if={disk}>"));
}

#[test]
fn the_cursor_goes_to_the_end_of_a_word_completed_within_it_when_the_option_is_on() {
    let (home, tools) = (home(), home());
    std::fs::write(home.path().join("alpha.txt"), "")
        .expect("the scratch directory can be written");
    let mut terminal = completing(home.path(), tools.path());
    // The cursor is before the two last letters of the word when it is completed.
    terminal.complete("echo alZZ\x02\x02\t", "alpha.txt");
    terminal.run("Q", "alpha.txt QZZ");
    terminal.send("setopt always_to_end\r");
    terminal.expect(PROMPT);
    terminal.send("echo alZZ\x02\x02\t");
    terminal.run("Q", "alpha.txtZZ Q");
}

#[test]
fn escape_leaves_a_menu_and_so_does_the_key_bound_to_that() {
    let (home, tools) = (home(), home());
    for name in ["alpha.txt", "alto.txt"] {
        std::fs::write(home.path().join(name), "").expect("the scratch directory can be written");
    }
    let mut terminal = completing(home.path(), tools.path());
    // With the menu open, a letter would narrow it and Return would take a candidate.
    // After the escape, which is told from the start of another key by nothing following
    // it at once, the letter is typed into the line.
    let pause = Duration::from_millis(300);
    terminal.send("echo al\t");
    terminal.expect("alto.txt");
    terminal.send(ESCAPE);
    std::thread::sleep(pause);
    terminal.run("x", "alx");
    // The keys of the cursor still move in the menu.
    terminal.send("echo al\t");
    terminal.expect("alto.txt");
    terminal.send("\x1b[C\r");
    terminal.run("", "alto.txt");
    // Another key does the same once it is bound to the widget.
    terminal.send("bindkey '^O' cancel-completion\r");
    terminal.expect(PROMPT);
    terminal.send("echo al\t");
    terminal.expect("alto.txt");
    terminal.send("\x0f");
    terminal.run("x", "alx");
    // Outside a menu the escape does nothing, and a key that is not bound, sent as an
    // escape and a letter at once, is not taken for the letter.
    terminal.send("echo a");
    terminal.send(ESCAPE);
    // Three times what the editor waits, for a machine that is busy.
    std::thread::sleep(Duration::from_millis(1200));
    terminal.send("b");
    terminal.send(ESCAPE);
    terminal.send("q");
    terminal.run("", "ab");
}

#[test]
fn tab_completes_a_path_after_a_variable() {
    let (home, tools) = (home(), home());
    std::fs::create_dir_all(home.path().join("store/my dir")).expect("a directory");
    std::fs::write(home.path().join("store/my dir/leaf"), "").expect("a file");
    std::fs::write(home.path().join("store/plain"), "").expect("a file");
    let store = home.path().join("store").display().to_string();
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("base=$PWD/store; cd /\r");
    terminal.expect(PROMPT);
    // The variable is looked into, and stays a variable in the line.
    terminal.send("echo $base/pl\t");
    terminal.expect("/plain");
    terminal.run("", &format!("{store}/plain"));
    // What follows the reference is quoted, the reference is not.
    terminal.send("echo ${base}/my\t");
    terminal.expect("my\\ dir/");
    terminal.send("le\t");
    terminal.run("", &format!("{store}/my dir/leaf"));
    // A command that carapace knows is not asked about such a word.
    terminal.send("mytool $base/pl\t");
    terminal.expect("/plain");
    terminal.send("\u{3}");
    terminal.expect(PROMPT);
    // Only directories follow cd.
    terminal.send("cd $base/\t\r");
    terminal.expect(PROMPT);
    terminal.run("pwd", &format!("{store}/my dir"));
    // The value of an assignment is completed in the same way.
    terminal.send("copy=$base/pl\t");
    terminal.expect("/plain");
    terminal.run("; echo $copy", &format!("{store}/plain"));
    // A value that the shell would split is referred to between quotes.
    terminal.send("spaced=\"$base/my dir\"\r");
    terminal.expect(PROMPT);
    terminal.send("printf '%s\\n' \"$spaced/le\t");
    terminal.expect("leaf");
    terminal.run("", &format!("{store}/my dir/leaf"));
    terminal.send("printf '%s\\n' $spaced/le\t");
    terminal.expect("leaf");
    terminal.run("", &format!("{store}/my dir/leaf"));
    // A dollar sign that was quoted is a character of the name.
    terminal.send("cd \"$base\"; mkdir '$base'; touch '$base/odd'\r");
    terminal.expect(PROMPT);
    terminal.complete("echo \\$base/o\t", "$base/odd");
    terminal.run("", "$base/odd");
}

#[test]
fn tab_completes_commands_variables_and_redirections() {
    let (home, tools) = (home(), home());
    std::fs::write(home.path().join("target-file"), "").expect("a file");
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("zz_tool_one() { echo ran; }\r");
    terminal.expect(PROMPT);
    terminal.run("zz_to\t", "ran");
    terminal.send("PONSH_TEST_VALUE=seen\r");
    terminal.expect(PROMPT);
    terminal.run("echo $PONSH_TEST_V\t", "seen");
    terminal.run("echo text > targ\t; ls targ*", "target-file");
    // A command of a pipeline, and one that is spelled without regard to case.
    terminal.run("echo x | ZZ_TOOL\t", "ran");
}

#[test]
fn tab_asks_what_complete_has_set_up() {
    let (home, tools) = (home(), home());
    std::fs::write(home.path().join("beta"), "").expect("a file");
    let mut terminal = completing(home.path(), tools.path());
    let setup = [
        "svc() { echo \"got $*\"; }",
        "_svc() { COMPREPLY=($(compgen -W 'start stop status --mode=' -- \"$2\")); [[ $3 == = || $3 == --mode ]] && COMPREPLY=($(compgen -W 'fast slow' -- \"$2\")); echo \"$COMP_CWORD:${COMP_WORDS[*]}\" > words; }",
        "complete -F _svc svc",
        "complete -W 'red green' paint; paint() { echo \"p=$*\"; }",
        "alias p='paint -x'",
        "_none() { :; }; complete -o default -F _none tool; tool() { echo \"t=$*\"; }",
        "_load() { complete -W 'lazy loaded' \"$1\"; return 124; }; complete -D -F _load",
        "late() { echo \"l=$*\"; }",
    ];
    for line in setup {
        terminal.send(line);
        terminal.send("\r");
        terminal.expect(PROMPT);
    }
    terminal.run("svc sto\t", "got stop");
    terminal.run("cat words", "1:svc sto");
    // The word after an equals sign is completed by itself.
    terminal.run("svc --mode=sl\t", "got --mode=slow");
    terminal.run("cat words", "3:svc --mode = sl");
    terminal.run("paint gr\t", "p=green");
    // An alias is completed as what it stands for, and so is what follows command.
    terminal.run("p gr\t", "p=-x green");
    terminal.send("command paint re\t");
    terminal.send(CTRL_A);
    terminal.run("echo ", "command paint red");
    // Without words, the names of files, when the completion asks for that.
    terminal.run("tool be\t", "t=beta");
    // A function that sets up another completion and asks to be called again.
    terminal.complete("late la\t", " lazy");
    terminal.run("", "l=lazy");
    // Several words open the menu, and the chosen one is taken.
    terminal.send("svc st\t");
    terminal.expect("status");
    terminal.send("\t\t\r");
    terminal.run("", "got stop");
}

#[test]
fn a_line_that_an_alias_leaves_open_goes_on() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run(
        "PS2='more: '; alias begin='{' say='echo \"a'; echo set",
        "set",
    );
    terminal.send("begin echo o\"\"ne; f() { say b\r");
    terminal.expect("more: ");
    terminal.send("c\"; }; }\r");
    terminal.expect("one");
    terminal.expect(PROMPT);
    // The function keeps what the alias stood for.
    terminal.run("unalias say; f | tr '\\n' _; echo", "a b_c_");
    // The aliases are those of the line before.
    terminal.run("alias late='echo x'; type -t late", "alias");
    terminal.run("late y''z", "x yz");
}

#[test]
fn a_shell_that_is_told_to_keeps_no_history() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run(
        "[[ -o history && -o histexpand ]] && echo both:$((2))",
        "both:2",
    );
    terminal.send("set +o history\r");
    terminal.expect(PROMPT);
    terminal.run("echo secret:$((3))", "secret:3");
    // There is nothing to refer to either.
    terminal.run("echo ty'pe'd !!", "typed !!");
    terminal.send("set -o history\r");
    terminal.expect(PROMPT);
    terminal.send("set +H\r");
    terminal.expect(PROMPT);
    terminal.run("echo with'out' !!", "without !!");
    terminal.run(
        "history",
        "    1  [[ -o history && -o histexpand ]] && echo both:$((2))\r\n    2  set +o history\r\n    3  set +H\r\n    4  echo with'out' !!",
    );
}

#[test]
fn an_error_ends_the_line_and_not_the_shell() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    for failing in [
        "echo ${missing?not there}; echo unreached:$((1))",
        "for i in 1 2; do echo ${missing?not there}; done; echo unreached:$((1))",
        "read_it() { echo ${missing:?not there}; echo unreached:$((1)); }; read_it; echo unreached:$((1))",
    ] {
        terminal.send(&format!("{failing}\r"));
        terminal.expect("missing: not there\r\n");
        terminal.expect(PROMPT);
        terminal.run("echo status:$?", "status:1");
    }
    // In a subshell it ends the subshell, and in eval the text of eval.
    terminal.send("(echo ${missing?not there}; echo unreached:$((1))); echo after:$((2))\r");
    terminal.expect("missing: not there\r\nafter:2\r\n");
    terminal.expect(PROMPT);
    terminal.send("eval 'echo ${missing?not there}; echo unreached:$((1))'; echo after:$?\r");
    terminal.expect("missing: not there\r\nafter:1\r\n");
    terminal.expect(PROMPT);
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("unreached:1"));
}

#[test]
fn the_interrupt_key_ends_the_line_out_of_eval() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal
        .send("eval 'echo begun:$((1)); sleep 30; echo unreached:$((2))'; echo unreached:$((2))\r");
    terminal.expect("begun:1\r\n");
    // The program has to have the terminal before the key means it.
    std::thread::sleep(Duration::from_millis(200));
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:130");
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("unreached:2"));
}

#[test]
fn what_fc_runs_is_kept_when_the_history_is_off() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.run("echo one", "one");
    terminal.send("set +o history\r");
    terminal.expect(PROMPT);
    terminal.run("echo hidden", "hidden");
    terminal.send("fc -s one=two echo\r");
    terminal.expect("\r\ntwo\r\n");
    terminal.expect(PROMPT);
    terminal.run(
        "history",
        "    1  echo one\r\n    2  set +o history\r\n    3  echo two",
    );
}

#[test]
fn a_shell_for_one_command_gives_the_terminal_back() {
    let home = home();
    for command in [
        "trap /bin/true EXIT; true",
        "exec /bin/true",
        "trap /bin/true EXIT; exec /nonexistent",
        "/bin/true; exit 0",
    ] {
        let script = format!("ponsh --norc -ic '{command}'; echo ended; read x; echo \"got $x\"");
        let mut terminal = Terminal::start_script(home.path(), &script);
        terminal.expect("ended\r\n");
        terminal.send("line\r");
        terminal.expect("got line\r\n");
    }
}

#[test]
fn an_exec_that_fails_leaves_the_shell_and_its_terminal_usable() {
    let home = home();
    std::fs::write(home.path().join("text"), "no program").expect("the home can be written");
    // The shell is not the first of its group, so it had to make one of its own.
    let script = format!("PS1='{PROMPT}' ponsh --norc -i; echo ended; read x; echo \"got $x\"");
    let mut terminal = Terminal::start_script(home.path(), &script);
    terminal.expect(PROMPT);
    for (command, status) in [("nosuch", 127), ("./nosuch", 127), ("./text", 126)] {
        terminal.send(&format!("exec {command}\r"));
        terminal.expect(PROMPT);
        terminal.run("echo status:$?", &format!("status:{status}"));
    }
    // The keys still reach a program, and not the shell.
    terminal.send("echo begun:$((1)); sleep 30\r");
    terminal.expect("begun:1\r\n");
    std::thread::sleep(Duration::from_millis(200));
    terminal.send(CTRL_Z);
    terminal.expect("Stopped");
    terminal.expect(PROMPT);
    terminal.send("fg\r");
    std::thread::sleep(Duration::from_millis(200));
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo status:$?", "status:130");
    terminal.send("exit\r");
    terminal.expect("ended\r\n");
    terminal.send("line\r");
    terminal.expect("got line\r\n");
}

#[test]
fn a_trap_for_children_that_starts_programs_leaves_the_prompt_usable() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("n=0; t() { n=$((n+1)); [ $n -lt 50 ] || trap - CHLD; }\r");
    terminal.expect(PROMPT);
    terminal.send("trap 't; x=$(/bin/echo run); /bin/echo $x:$n.' CHLD\r");
    terminal.expect(PROMPT);
    terminal.run("/bin/true; echo after:$n", "run:1.\r\nafter:1");
    // One that ends at the prompt.
    terminal.send("(/bin/sleep 0.1; echo over) &\r");
    terminal.expect("over\r\n");
    terminal.send("wait\r");
    terminal.expect("run:2.");
    terminal.expect(PROMPT);
    terminal.send("trap - CHLD; echo less:$((n < 50))\r");
    terminal.expect("\r\nless:1\r\n");
    terminal.expect(PROMPT);
}

#[test]
fn an_exit_in_a_trap_that_runs_at_the_prompt_ends_the_shell() {
    for (signal, command) in [("USR1", "kill -USR1 $$; "), ("CHLD", "")] {
        let home = home();
        let mut terminal = Terminal::start(home.path());
        terminal.send(&format!(
            "trap 'echo bye:$?.' EXIT; trap 'exit 5' {signal}\r"
        ));
        terminal.expect(PROMPT);
        // The child lives until the prompt is there.
        terminal.send(&format!(
            "({command}echo $((6*7)):$BASHPID.; exec sleep 0.2) &\r"
        ));
        terminal.expect("42:");
        terminal.expect(".");
        let output = String::from_utf8_lossy(terminal.session.output()).into_owned();
        let (_, pid) = output.rsplit_once("42:").expect("the number was seen");
        let (pid, _) = pid.split_once('.').expect("its end was seen");
        let process = Path::new("/proc").join(pid);
        let deadline = Instant::now() + TIMEOUT;
        while process.exists() {
            assert!(Instant::now() < deadline, "{signal}: it was not collected");
            std::thread::sleep(Duration::from_millis(5));
        }
        terminal.send("echo reached:$((1))\r");
        terminal.expect("\r\nbye:5.\r\n");
        let closed = terminal.session.wait_for(b"never printed", 0, TIMEOUT);
        assert!(matches!(closed, Err(WaitError::Closed)), "{closed:?}");
        let output = String::from_utf8_lossy(terminal.session.output()).into_owned();
        assert!(!output.contains("reached:1"), "{signal}: {output:?}");
    }
}

#[test]
fn an_exit_in_a_trap_that_runs_after_the_editor_ends_the_shell() {
    let home = home();
    let editor = home.path().join("editor");
    std::fs::write(&editor, "#!/bin/sh\nkill -USR1 $PPID\n").expect("the editor is written");
    let made = Command::new("chmod").arg("+x").arg(&editor).status();
    assert!(made.is_ok_and(|status| status.success()), "chmod works");
    let mut terminal = Terminal::start(home.path());
    terminal.send("VISUAL=./editor; trap 'echo bye:$?.' EXIT; trap 'exit 5' USR1\r");
    terminal.expect(PROMPT);
    terminal.send("echo word\x18\x05");
    terminal.expect("bye:5.");
}

#[test]
fn an_exit_in_a_trap_ends_the_shell_while_it_starts() {
    for action in [
        "trap 'exit 5' USR1; kill -USR1 $$",
        "trap 'exit 5' CHLD; /bin/true",
    ] {
        let home = home();
        let startup = format!("{action}; echo reached:$((1))\necho reached:$((1))\n");
        std::fs::write(home.path().join("rc"), startup).expect("the startup file is written");
        let mut terminal =
            Terminal::start_script(home.path(), "ponsh --rcfile rc -i; echo left:$?.");
        terminal.expect("left:5.");
        let output = String::from_utf8_lossy(terminal.session.output()).into_owned();
        assert!(!output.contains("reached:1"), "{action}: {output:?}");
    }
}

#[test]
fn an_exit_in_a_trap_that_a_completion_runs_leaves_later_traps() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("f() { trap 'exit 3' CHLD; /bin/true; COMPREPLY=(); }; complete -F f cmd\r");
    terminal.expect(PROMPT);
    terminal.send("f2() { COMPREPLY=(word); }; complete -F f2 other\r");
    terminal.expect(PROMPT);
    // The function of the completion is given up, and the shell goes on.
    terminal.send("cmd a\t");
    terminal.send("\x15");
    terminal.complete("other \t", "word");
    terminal.send("\x15");
    terminal.send("trap 'echo run:$((1))' CHLD; /bin/true\r");
    terminal.expect("run:1\r\n");
}

#[test]
fn a_trap_for_the_signal_of_the_background_does_not_hang_the_shell() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("trap 'echo caught' TTOU\r");
    terminal.expect(PROMPT);
    for command in ["/bin/true", "exec ./nosuch"] {
        terminal.send(&format!("{command}\r"));
        terminal.expect(PROMPT);
    }
    terminal.run("echo still:$((1))", "still:1");
}

#[test]
fn the_interrupt_key_ends_all_that_a_shell_for_one_command_runs() {
    let home = home();
    for endless in [
        "echo begun; sleep 30",
        "echo begun; while :; do sleep 0.1; done",
    ] {
        let script = format!("ponsh --norc -ic '{endless}\necho unreached'; echo \"status:$?\"");
        let mut terminal = Terminal::start_script(home.path(), &script);
        terminal.expect("begun\r\n");
        // The program has to have the terminal before the key means it.
        std::thread::sleep(Duration::from_millis(200));
        terminal.send(CTRL_C);
        terminal.expect("status:130\r\n");
        assert!(!String::from_utf8_lossy(terminal.session.output()).contains("unreached"));
    }
}

#[test]
fn an_interrupt_that_comes_while_a_program_is_started_ends_the_program() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    // The signal is there before the program has the terminal, as when the key is hit at
    // that moment: only the shell gets it.
    for slow in [
        "sleep 30 $(kill -INT $$)",
        // This one is started by a copy of the shell, which looks into the redirection.
        "sleep 30 $(kill -INT $$) > $(echo /dev/null)",
    ] {
        terminal.send(&format!("{slow}; echo not reached\r"));
        terminal.expect(PROMPT);
        // It ends one line, and is not kept for the next.
        terminal.run("echo status:$?", "status:130");
    }
    // Programs that share the group of the shell are no exception.
    for slow in [
        "echo $(kill -INT $$) $(sleep 30)",
        "set +m; sleep 30 $(kill -INT $$)",
    ] {
        terminal.send(&format!("{slow}; echo not reached\r"));
        terminal.expect(PROMPT);
        terminal.run("echo status:$?", "status:130");
    }
    terminal.send("set -m\r");
    terminal.expect(PROMPT);
    // One that is trapped is for the trap, once the program has ended.
    terminal.send("trap 'echo trapped' INT\r");
    terminal.expect(PROMPT);
    terminal.run(
        "sleep 0.1 $(kill -INT $$); echo status:$?",
        "trapped\r\nstatus:0",
    );
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("\nnot reached"));
}

#[test]
fn an_interrupt_between_two_lines_does_not_reach_what_the_shell_runs_next() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    // What comes right before a prompt sets it apart from the line that defines it.
    let prompt = "\x1b[?2004h\r[branch]> ";
    // The first of these prompts interrupts the shell while it is made.
    terminal.send(
        "p() { [ -e seen ] || { : > seen; kill -INT $$; }; (echo branch); }; \
         trap '(echo bye > bye)' EXIT; PS1='[$(p)]> '\r",
    );
    terminal.expect(prompt);
    terminal.send("\r");
    terminal.expect(prompt);
    // Nor what is run at the end, with nothing but a signal since the last line.
    terminal.send("rm seen\r");
    terminal.expect(prompt);
    terminal.send(CTRL_D);
    terminal.expect("exit");
    let begun = std::time::Instant::now();
    while !home.path().join("bye").exists() {
        assert!(begun.elapsed() < TIMEOUT, "the trap did not run");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_missing_parameter_ends_the_shell_under_errexit() {
    let home = home();
    let script = "ponsh --norc -ic 'set -e; echo ${missing?not there} || true\necho unreached'; echo \"status:$?\"";
    let mut terminal = Terminal::start_script(home.path(), script);
    terminal.expect("missing: not there\r\nstatus:1\r\n");
}

/// Where the bash-completion package puts the script that sets it up.
const BASH_COMPLETION: &str = "/usr/share/bash-completion/bash_completion";

#[test]
fn the_completions_of_the_bash_completion_package_work_unchanged() {
    if !Path::new(BASH_COMPLETION).exists() {
        return;
    }
    let (home, tools) = (home(), home());
    let mut terminal = completing(home.path(), tools.path());
    terminal.send(&format!("source {BASH_COMPLETION}\r"));
    terminal.expect(PROMPT);
    // The options are read out of what the command says about itself.
    terminal.complete("ls --colo\t", "--color");
    terminal.send(CTRL_A);
    terminal.run("echo ", "ls --color");
    // The functions of the package find the words of the line in the variables of
    // their callers.
    terminal.send("_words() { local cur prev words cword; _comp_initialize -- \"$@\" || return; echo \"$cword:$prev:$cur\" > seen; COMPREPLY=(done); }; complete -F _words probe\r");
    terminal.expect(PROMPT);
    terminal.send("probe first sec\t");
    terminal.send(CTRL_A);
    terminal.run("echo ", "probe first done");
    terminal.run("cat seen", "2:first:sec");
}

#[test]
fn tab_asks_carapace_for_the_commands_it_knows() {
    let (home, tools) = (home(), home());
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("mytool() { echo \"got $*\"; }\r");
    terminal.expect(PROMPT);
    terminal.send("mytool sub b\t");
    terminal.expect("Build the thing");
    terminal.expect("Bundle the thing");
    terminal.send("\t\r");
    terminal.run("", "got sub bundle");
    terminal.run("cat ~/asked", "mytool export mytool sub b");
    // What the shell blocks and ignores for itself is not handed on.
    let signals = std::fs::read_to_string(home.path().join("signals")).unwrap_or_default();
    // SIGTERM and the signals of job control; the sh of the stand-in may ignore others.
    let of_the_shell: u64 = (1 << 14) | (1 << 19) | (1 << 20) | (1 << 21);
    for line in signals.lines() {
        let mut fields = line.split_whitespace();
        let (name, set) = (fields.next(), fields.next().unwrap_or_default());
        let set = u64::from_str_radix(set, 16).expect("a set of signals");
        let wanted = if name == Some("SigBlk:") {
            0
        } else {
            set & !of_the_shell
        };
        assert_eq!(set, wanted, "{signals}");
    }
    // No blank after a word that carapace says goes on.
    terminal.complete("mytool --le\t", "--level=");
    terminal.run("3", "got --level=3");
    // What the user sets up comes before carapace, and completer can turn that around.
    terminal.send("complete -W 'mine' mytool\r");
    terminal.expect(PROMPT);
    terminal.run("mytool mi\t", "got mine");
    terminal.send("completer carapace mytool\r");
    terminal.expect(PROMPT);
    terminal.complete("mytool bui\t", " build");
    terminal.run("", "got build");
    terminal.run("completer", "completer carapace mytool");
}

/// A stand-in for carapace that lists where its words come from. What it knows of `gone`
/// is no longer there when it is asked for by the place.
const PLACED: &str = r#"#!/bin/sh
sleep 0.15
echo "$*" >> "$HOME/asked"
case $1 in
--list) [ -f "$HOME/.config/carapace/specs/mytool.yaml" ] &&
        echo '{"mytool": [{"group": "user", "spec": "/specs/other.yaml"}]}' && exit
        echo '{"mytool": [{"group": "unix"}], "other": [{"group": "user", "spec": "/specs/other.yaml"}],
               "gone": [{"group": "user", "spec": "/specs/gone.yaml"}]}';;
mytool@unix) echo '{"version":"v1","values":[{"value":"build"}]}';;
--run) [ "$2" = /specs/other.yaml ] && echo '{"version":"v1","values":[{"value":"bundle"}]}';;
gone) echo '{"version":"v1","values":[{"value":"bust"}]}';;
esac
"#;

#[test]
fn carapace_is_asked_for_a_command_by_where_its_words_come_from() {
    let (home, tools) = (home(), home());
    script(tools.path(), "carapace", PLACED);
    let path = format!("{}:/usr/bin:/bin", tools.path().display());
    let mut terminal = Terminal::start_with(home.path(), &[("PATH", &path)], PROMPT);
    terminal.send("for name in mytool other gone; do eval \"$name() { echo got \\$*; }\"; done\r");
    terminal.expect(PROMPT);
    for (typed, completed) in [
        ("mytool b\t", "build"),
        ("other b\t", "bundle"),
        // By its name alone, as the spec is gone, and the next time at once.
        ("gone b\t", "bust"),
        ("gone bu\t", "bust"),
    ] {
        // With the blank that follows it, which a suggestion from the history has not.
        terminal.complete(typed, &format!("{completed} "));
        terminal.run("", &format!("got {completed}"));
    }
    // A spec that comes later is found by the shell that runs.
    let specs = home.path().join(".config/carapace/specs");
    std::fs::create_dir_all(&specs).expect("a directory for specs");
    std::fs::write(specs.join("mytool.yaml"), "name: mytool\n").expect("a spec");
    terminal.complete("mytool bun\t", "bundle ");
    terminal.run("", "got bundle");
    let asked = std::fs::read_to_string(home.path().join("asked")).expect("what was asked");
    assert_eq!(
        asked.lines().collect::<Vec<_>>(),
        [
            "--list",
            "mytool@unix export mytool b",
            "--run /specs/other.yaml _carapace export other b",
            "--run /specs/gone.yaml _carapace export gone b",
            "gone export gone b",
            "gone export gone bu",
            "--list",
            "--run /specs/other.yaml _carapace export mytool bun",
        ]
    );
}

#[test]
fn keys_typed_right_after_the_one_that_completes_find_the_word_completed() {
    let (home, tools) = (home(), home());
    let quick = CARAPACE.replace("sleep 0.15\n", "");
    script(tools.path(), "carapace", &quick);
    let path = format!("{}:/usr/bin:/bin", tools.path().display());
    let mut terminal = Terminal::start_with(home.path(), &[("PATH", &path)], PROMPT);
    terminal.send("mytool() { echo \"got $*.\"; }\r");
    terminal.expect(PROMPT);
    // An answer that is late is dropped, which a busy machine can make of any of them.
    let completed = (0..20).any(|_| {
        terminal.send("mytool bui\t\r");
        terminal.expect("\r\ngot bui");
        let from = terminal.seen;
        terminal.expect(PROMPT);
        terminal.session.output()[from..].starts_with(b"ld.")
    });
    assert!(completed, "no key waited for the answer");
}

#[test]
fn carapace_can_be_turned_off_and_on_again() {
    let (home, tools) = (home(), home());
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("mytool() { echo \"got $*\"; }; touch buildfile\r");
    terminal.expect(PROMPT);
    terminal.run("completer | head -n 1", "completer -e carapace");
    // Turned off, it is not run at all, not even to list what it knows, and the next
    // source has the word.
    terminal.send("completer -d carapace\r");
    terminal.expect(PROMPT);
    terminal.run("mytool bui\t", "got buildfile");
    terminal.send("complete -W 'mine' mytool\r");
    terminal.expect(PROMPT);
    terminal.run("mytool mi\t", "got mine");
    // Nor for a command that was said to be its own, which is completed as if that had
    // not been said.
    terminal.send("completer carapace mytool\r");
    terminal.expect(PROMPT);
    terminal.run("mytool mi\t", "got mine");
    terminal.run(
        "test -e ~/.started || echo nobody was asked",
        "nobody was asked",
    );
    terminal.run("completer | head -n 1", "completer -d carapace");
    terminal.send("completer -e carapace\r");
    terminal.expect(PROMPT);
    terminal.send("mytool bun\t");
    terminal.expect("bundle");
    terminal.run("", "got bundle");
    // A program that there is no way of asking is refused.
    terminal.run("completer -d nosuch; echo $?", "2");
}

#[test]
fn typing_goes_on_while_a_completion_is_waited_for() {
    let (home, tools) = (home(), home());
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("mytool() { echo \"got $*\"; }; touch slow\r");
    terminal.expect(PROMPT);
    // Until carapace was asked for candidates that many times. It is slow to answer.
    let asked = |times: usize| {
        let begun = Instant::now();
        let count = || {
            let asked = std::fs::read_to_string(home.path().join("asked"));
            asked.unwrap_or_default().lines().count()
        };
        while count() < times {
            assert!(begun.elapsed() < TIMEOUT, "asked {} times", count());
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    // A key that comes before the answer is taken at once, and the answer is dropped.
    terminal.send("mytool b\t");
    asked(1);
    terminal.send("x");
    terminal.run("", "got bx");
    // The interrupt key gives up the completion and leaves the line.
    terminal.send("mytool b\t");
    asked(2);
    terminal.send(CTRL_C);
    terminal.send("z");
    terminal.run("", "got bz");
    // With no key, the answer is used when it comes.
    terminal.send("mytool bui\t");
    terminal.expect("build");
    terminal.run("", "got build");
    // Each of the three was asked for once: a question is not put twice.
    terminal.run("grep -c export asked", "3");
}

/// A stand-in for carapace that is slow to list what it knows and has no words for
/// anything.
const SLOW_LISTING: &str = r#"#!/bin/sh
echo "$*" >> "$HOME/asked"
if [ "$1" = --list ]; then
    sleep 10
    exit 0
fi
echo '{"version":"v1","values":[]}'
"#;

#[test]
fn a_listing_that_is_late_is_not_asked_for_over_and_over() {
    let (home, tools) = (home(), home());
    std::fs::write(home.path().join("xylophone"), "").expect("a file");
    script(tools.path(), "carapace", SLOW_LISTING);
    let path = format!("{}:/usr/bin:/bin", tools.path().display());
    let variables = [
        ("PATH", path.as_str()),
        ("CARAPACE_BRIDGES", "bash"),
        ("PONSH_COMPLETE_WAIT", "1000"),
    ];
    let mut terminal = Terminal::start_with(home.path(), &variables, PROMPT);
    // The listing is given up, the bridges have nothing, and the files are looked at.
    terminal.send("echo xy\t");
    terminal.expect("xylophone");
    terminal.run("", "xylophone");
    terminal.run("wc -l < asked", "2");
}

#[test]
fn a_listing_that_fails_is_asked_for_again_for_the_next_completion() {
    let (home, tools) = (home(), home());
    // As carapace does while a spec that it lists is half written.
    let failing = CARAPACE.replace(
        "if [ \"$1\" = --list ]; then\n",
        "if [ \"$1\" = --list ]; then\n    [ -f \"$HOME/whole\" ] || exit 1\n",
    );
    script(tools.path(), "carapace", &failing);
    let path = format!("{}:/usr/bin:/bin", tools.path().display());
    let mut terminal = Terminal::start_with(home.path(), &[("PATH", &path)], PROMPT);
    // Not by a command, which would suggest the name from the history.
    std::fs::write(home.path().join("bundlefile"), "").expect("a file");
    terminal.send("mytool() { echo \"got $*\"; }\r");
    terminal.expect(PROMPT);
    terminal.complete("mytool bun\t", "bundlefile");
    terminal.run("", "got bundlefile");
    std::fs::write(home.path().join("whole"), "").expect("a file");
    terminal.complete("mytool bui\t", "build ");
    terminal.run("", "got build");
}

#[test]
fn a_completion_that_does_not_end_can_be_interrupted() {
    let (home, tools) = (home(), home());
    let mut terminal = completing(home.path(), tools.path());
    terminal.send("_hang() { while :; do :; done; }; complete -F _hang hang\r");
    terminal.expect(PROMPT);
    terminal.send("hang x\t");
    std::thread::sleep(std::time::Duration::from_millis(300));
    terminal.send(CTRL_C);
    std::thread::sleep(std::time::Duration::from_millis(300));
    terminal.send(CTRL_C);
    terminal.expect(PROMPT);
    terminal.run("echo alive", "alive");
}

#[test]
fn a_directory_typed_as_a_command_is_entered() {
    let home = home();
    std::fs::create_dir_all(home.path().join("projects/app"))
        .expect("the scratch directory can be written");
    let mut terminal = Terminal::start(home.path());
    terminal.send("setopt autocd autopushd pushdminus; alias 1='cd -1'\r");
    terminal.expect(PROMPT);
    terminal.send("projects/app\r");
    terminal.expect(PROMPT);
    terminal.run("basename \"$PWD\"", "app");
    terminal.send("..\r");
    terminal.expect(PROMPT);
    terminal.run("basename \"$PWD\"", "projects");
    // The directory before this one is the first on the stack.
    terminal.send("1\r");
    terminal.expect(PROMPT);
    terminal.run("basename \"$PWD\"", "app");
    terminal.run("no-such-directory 2>&1 | grep -c 'not found'", "1");
}

#[test]
fn the_widgets_of_the_example_configuration_work() {
    let home = home();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/config");
    let directory = home.path().join("config/ponsh/conf.d");
    std::fs::create_dir_all(&directory).expect("the scratch directory can be written");
    std::fs::copy(
        examples.join("conf.d/fzf.ponsh"),
        directory.join("fzf.ponsh"),
    )
    .expect("the example is there");
    let work = home.path().join("work");
    std::fs::create_dir_all(work.join("a project")).expect("the scratch directory can be written");
    std::fs::write(work.join("a project/some file"), "found\n")
        .expect("the scratch directory can be written");
    // Stand-ins for the programs: fzf picks the last line it is given.
    script(home.path(), "fzf", "#!/bin/sh\ntail -n 1\n");
    script(
        home.path(),
        "git",
        "#!/bin/sh\nif [ \"$1\" = branch ]; then echo main; echo topic; else echo \"git $*\"; fi\n",
    );
    let config = home.path().join("config").display().to_string();
    let path = format!("{}:/usr/bin:/bin", home.path().display());
    let environment = [
        ("XDG_CONFIG_HOME", config.as_str()),
        ("PATH", path.as_str()),
    ];
    let mut terminal = Terminal::start_with(home.path(), &environment, PROMPT);
    terminal.send("cd work\r");
    terminal.expect(PROMPT);
    // Control-t: the name of a file goes into the line, quoted.
    terminal.send("cat ");
    terminal.send("\x14");
    terminal.run("", "found");
    // Meta-c: into a directory.
    terminal.send("\x1bc");
    terminal.expect(PROMPT);
    terminal.run("echo \"${PWD##*/}\"", "a project");
    // Control-g: the name of a branch goes into the line.
    terminal.send("git switch ");
    terminal.send("\x07");
    terminal.run("", "git switch topic");
    // Control-r: the stand-in picks the oldest command, `cd work`.
    terminal.send(CTRL_R);
    terminal.run(" 2> /dev/null || echo not here", "not here");
}

/// Starts a shell at a terminal that can only print.
fn printing_only(home: &Path) -> Terminal {
    Terminal::start_with(home, &[("TERM", "dumb")], PROMPT)
}

#[test]
fn a_shell_without_the_line_editor_only_prints() {
    let home = home();
    let mut command = Command::new(env!("CARGO_BIN_EXE_ponsh"));
    command.arg("--noediting");
    let mut terminal = Terminal::spawn(home.path(), &[], command);
    terminal.expect(PROMPT);
    terminal.send("echo \"$TERM\"\r");
    terminal.expect("echo \"$TERM\"\r\nxterm\r\n");
    terminal.expect(PROMPT);
    assert!(
        !terminal.session.output().contains(&0x1b),
        "an escape was written"
    );
}

#[test]
fn a_terminal_that_can_only_print_gets_what_is_typed_and_nothing_else() {
    let home = home();
    let mut terminal = printing_only(home.path());
    // The first prompt came with nothing before it, and the line comes back as typed.
    assert_eq!(terminal.session.output(), PROMPT.as_bytes());
    terminal.send("echo plain\r");
    terminal.expect("echo plain\r\nplain\r\n");
    terminal.expect(PROMPT);
    assert!(
        !terminal.session.output().contains(&0x1b),
        "an escape was written"
    );
    // The cursor moves with backspaces, and what follows it is written again.
    terminal.send("echo ac\x02b");
    terminal.expect("echo ac\u{8}bc\u{8}");
    terminal.send("\r");
    terminal.expect("\r\nabc\r\n");
    terminal.expect(PROMPT);
    // The keys with an arrow bring back what ran, and a command goes on in another line.
    terminal.send(UP);
    terminal.expect("echo abc");
    terminal.send(CTRL_A);
    terminal.send(CTRL_K);
    terminal.send("echo 'two\r");
    terminal.expect("> ");
    terminal.send("lines'\r");
    terminal.expect("\r\ntwo\r\nlines\r\n");
    terminal.expect(PROMPT);
    terminal.send("echo gone");
    terminal.send(CTRL_C);
    terminal.expect("^C\r\n");
    terminal.expect(PROMPT);
    // Nothing is removed at the start of the line, and nothing is put there for it. The
    // command of two lines is passed over on the way through the history.
    terminal.send("\x7f");
    terminal.send(UP);
    terminal.expect("echo abc");
    terminal.send("\r");
    terminal.expect("\r\nabc\r\n");
    terminal.expect(PROMPT);
}

#[test]
fn a_terminal_that_can_only_print_lists_what_a_word_can_become() {
    let home = home();
    for name in ["alpha.txt", "alpine.txt", "beta.txt"] {
        std::fs::write(home.path().join(name), "").expect("a file");
    }
    let mut terminal = printing_only(home.path());
    terminal.send("completer -d carapace\r");
    terminal.expect(PROMPT);
    // One word is written into the line, with the blank after it.
    terminal.send("echo be\t");
    terminal.expect("echo beta.txt ");
    terminal.send("\r");
    terminal.expect("\r\nbeta.txt\r\n");
    terminal.expect(PROMPT);
    // Several are listed below the line, which is written anew with what they share.
    terminal.send("echo al\t");
    terminal.expect("echo al\r\nalpha.txt\r\nalpine.txt\r\n");
    terminal.expect(&format!("{PROMPT}echo alp"));
    terminal.send("h\t\r");
    terminal.expect("\r\nalpha.txt\r\n");
    terminal.expect(PROMPT);
    // What a function was told about the line is gone when it has answered.
    terminal.send("_words() { COMPREPLY=(one-\"$COMP_CWORD\"); }; complete -F _words mytool\r");
    terminal.expect(PROMPT);
    terminal.send("mytool() { echo \"got $*\"; }\r");
    terminal.expect(PROMPT);
    terminal.send("mytool o\t\r");
    terminal.expect("\r\ngot one-1\r\n");
    terminal.expect(PROMPT);
    terminal.send("echo \"${COMP_LINE-none} ${COMP_CWORD-none} ${COMPREPLY-none}\"\r");
    terminal.expect("\r\nnone none none\r\n");
    terminal.expect(PROMPT);
}

#[test]
fn an_escape_right_before_the_sequence_of_a_key_does_not_break_that() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    // What is pasted would run at its first line if its start were not seen.
    terminal.send("\x1b\x1b[200~echo p:$((1))\recho p:$((2))\x1b[201~");
    terminal.run("", "p:1\r\np:2");
    // The start of the sequence of another key, which goes no further, is no better.
    for start in ["\x1b[", "\x1bO", "\x1b[1;"] {
        terminal.send(&format!(
            "{start}\x1b[200~echo p:$((1))\recho p:$((2))\x1b[201~"
        ));
        terminal.run("", "p:1\r\np:2");
    }
    // The same for an arrow: it is the key, and not the text `[D`.
    terminal.send("echo ac\x1b\x1b[Db\r");
    terminal.expect("\r\nabc\r\n");
    terminal.expect(PROMPT);
}

#[test]
fn an_unset_variable_under_nounset_does_not_end_a_shell_that_is_typed_to() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("set -u\r");
    terminal.expect(PROMPT);
    terminal.send("echo $nothing_here; echo not reached\r");
    terminal.expect("nothing_here: unbound variable");
    terminal.expect(PROMPT);
    terminal.run("echo \"still here $?\"", "still here 1");
    terminal.send("echo ${#nothing_there}; echo not reached\r");
    terminal.expect("nothing_there: unbound variable");
    terminal.expect(PROMPT);
    terminal.send("declare -i number=nothing_either; echo not reached\r");
    terminal.expect("nothing_either: unbound variable");
    terminal.expect(PROMPT);
    terminal.run("echo \"here $?\"", "here 1");
}

#[test]
fn a_script_with_job_control_hands_its_jobs_the_terminal() {
    let home = home();
    let script = r#"ponsh -c 'set -m
        echo ready; /bin/head -n 1; read -r line; echo "shell:$line"
        /bin/sh -c "echo waits; exec /bin/sleep 60"; echo "stopped:$?"
        kill -KILL %1; /bin/sh -c "echo waits again; exec /bin/sleep 60"; echo not reached'
        echo "ended:$?"; read -r line; echo "outside:$line""#;
    let mut terminal = Terminal::start_script(home.path(), script);
    terminal.expect("ready");
    terminal.send("one\r");
    // What the terminal echoes, and what the program writes.
    terminal.expect("one");
    terminal.expect("one");
    terminal.send("two\r");
    terminal.expect("shell:two");
    terminal.expect("waits");
    terminal.send(CTRL_Z);
    terminal.expect("stopped:148");
    terminal.expect("waits again");
    // The key reaches the job alone, and ends the script too.
    terminal.send(CTRL_C);
    terminal.expect("ended:130");
    terminal.send("three\r");
    terminal.expect("outside:three");
    assert!(!String::from_utf8_lossy(terminal.session.output()).contains("\nnot reached"));
}

#[test]
fn a_script_with_job_control_in_the_background_leaves_the_terminal_alone() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send("\"$BASH\" -c 'set -m; (:); /bin/true; echo script:$((1 + 1))' &\r");
    terminal.expect("script:2");
    terminal.run("wait; echo waited:$?", "waited:0");
    terminal.run("/bin/echo front:$((1 + 1))", "front:2");
}

#[test]
fn a_script_that_was_put_in_the_background_does_not_take_the_terminal_back() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    // Only the script is stopped, and its job runs on. That ends when the script is in the
    // background, and the shell is at the prompt.
    terminal.send(
        r#""$BASH" -c 'set -m; echo $$ > pid
        /bin/sh -c "echo job:\$((1 + 1)); until [ -e go ]; do /bin/sleep 0.01; done"
        /bin/true; echo script:$((1 + 2)); :'"#,
    );
    terminal.send("\r");
    terminal.expect("job:2");
    let pid = std::fs::read_to_string(home.path().join("pid")).expect("the script wrote its ID");
    let stopped = Command::new("kill").args(["-STOP", pid.trim()]).status();
    assert!(stopped.expect("kill runs").success());
    terminal.expect("Stopped");
    terminal.expect(PROMPT);
    terminal.send("bg\r");
    terminal.expect(PROMPT);
    std::fs::write(home.path().join("go"), "").expect("the directory is writable");
    terminal.expect("script:3");
    terminal.run("wait; /bin/echo front:$((1 + 1))", "front:2");
}

#[test]
fn a_script_runs_its_trap_when_it_is_continued_while_a_job_runs() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send(
        r#""$BASH" -c 'set -m; trap "echo continued:\$((1 + 1))" CONT
        /bin/sh -c "kill -STOP \$PPID; kill -CONT \$PPID"; echo next:$((1 + 2))'"#,
    );
    terminal.send("\r");
    terminal.expect("continued:2");
    terminal.expect("next:3");
}

#[test]
fn a_script_leaves_the_terminal_to_what_runs_after_it_was_put_in_the_background() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    terminal.send(
        r#""$BASH" -c 'set -m; echo $$ > pid
        /bin/sh -c "echo job:\$((1 + 1)); until [ -e go ]; do /bin/sleep 0.01; done"
        /bin/true; : > done; :'"#,
    );
    terminal.send("\r");
    terminal.expect("job:2");
    let pid = std::fs::read_to_string(home.path().join("pid")).expect("the script wrote its ID");
    let stopped = Command::new("kill").args(["-STOP", pid.trim()]).status();
    assert!(stopped.expect("kill runs").success());
    terminal.expect("Stopped");
    terminal.expect(PROMPT);
    terminal.send("bg\r");
    terminal.expect(PROMPT);
    // The job of the script ends while another program has the terminal, which reads it then.
    terminal.send(": > go; /bin/sh -c 'until [ -e done ]; do /bin/sleep 0.01; done; echo up:$((1 + 1)); read -r line; echo read:$line'\r");
    terminal.expect("up:2");
    terminal.run("typed", "read:typed");
}

#[test]
fn a_script_gets_the_terminal_back_from_what_its_job_has_left_behind() {
    let home = home();
    let mut terminal = Terminal::start(home.path());
    // The shell within is killed, and its own job still has the terminal.
    terminal.send(
        r#""$BASH" -c 'set -m; "$BASH" -c "set -m; /bin/sh -c \"kill -KILL \\\$PPID; /bin/sleep 3\"; :"
        echo after:$((1 + 1)); read -r line </dev/tty; echo read:$line'"#,
    );
    terminal.send("\r");
    terminal.expect("after:2");
    terminal.run("typed", "read:typed");
}
