//! What the shell does when the system refuses it something: a descriptor, a process, room
//! to write. It says so, the command fails, and nothing it put aside for the command is left
//! where it was not. What is no failure, such as a call that a signal interrupts or data that
//! comes in pieces, makes no difference.
//!
//! The calls of the lists below are made to fail with the fault injection of strace: the
//! first that each process makes, then the second, and so on. Some of the lists run with the
//! other tests, and `make fail-calls` goes through them all. Other calls are not tried.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Commands that end with success only if all of what they do was done.
const SCRIPTS: &[(&str, &str)] = &[
    ("builtin to a file", "echo a >out && echo done"),
    (
        "nested groups",
        "{ echo a && { echo b >&3; } 3>&1; } >out 2>messages && echo done",
    ),
    ("program to a file", "/bin/echo a >out 2>&1 && echo done"),
    ("program", "/bin/echo a && echo done"),
    ("substitution of a builtin", "x=$(echo a) && echo \"$x\""),
    (
        "substitution of a program",
        "x=$(/bin/echo a) && echo \"$x\"",
    ),
    (
        "substitution with redirections",
        "x=$({ echo a && echo b >&3; } 3>&1) && y=$(/bin/echo c 2>messages) && echo \"$x$y\"",
    ),
    (
        "substitution of a function",
        "f() { local v=$1; echo \"$v\"; }; x=$(f a) && echo \"$x\"",
    ),
    (
        "substitution of a function with a redirection",
        "f() { local v; read -r v <<<\"$1\" && echo \"$v\"; }; x=$(f a) && echo \"$x\"",
    ),
    (
        "substitutions of builtins and a program in a function",
        "f() { local v w; v=$(type -t cd) && w=$(/bin/echo a) && echo \"$v$w\"; }; x=$(f) && echo \"$x\"",
    ),
    ("substitution of a file", "x=$(<lines) && echo \"$x\""),
    (
        "pipeline",
        "set -o pipefail; echo a | /bin/cat | /bin/cat && echo done",
    ),
    (
        "pipeline into the shell",
        "set -o pipefail; shopt -s lastpipe; echo a | read -r x && echo \"$x\"",
    ),
    ("subshell", "(echo a) && echo done"),
    ("here-string", "read -r x <<<abc && echo \"$x\""),
    (
        "here-document",
        "/bin/cat <<EOF && echo done\na $((1 + 1))\nEOF",
    ),
    (
        "long here-document",
        "printf -v long '%0100000d' 1; mapfile -t x <<<\"$long\" && [ \"$x\" = \"$long\" ] && echo done",
    ),
    (
        "process substitution",
        "read -r x < <(echo a) && echo \"$x\"",
    ),
    (
        "lines of a pipe",
        "n=0; while read -r x; do n=$((n + 1)); done < <(printf 'line %0300d\n' 1 2 3) && \
         [ \"$n\" = 3 ] && read -r x < <(echo 'a line of some length') && echo \"$x\"",
    ),
    ("background", "{ echo a >out & } && wait $! && echo done"),
    ("sourced file", ". ./library && echo \"$sourced\""),
    ("lines of a file", "mapfile -t x <lines && echo \"${x[*]}\""),
    (
        "exec of descriptors",
        "exec 5>out; echo a >&5; left=$?; exec 5>&-; [ \"$left\" = 0 ] && echo done",
    ),
    (
        "function with redirections",
        "f() { echo a && echo b >&2; } >out 2>&1; f && echo done",
    ),
    ("eval", "eval 'echo a >out 2>&1' && echo done"),
    (
        "a line of a file",
        "read -r x <lines && echo \"$x\" && { read -r x && read -r x; } <lines && echo \"$x\"",
    ),
    (
        "both outputs",
        "echo a &>out && echo b &>>out && /bin/echo c &>>out && echo done",
    ),
    (
        "descriptor in a variable",
        "exec {fd}>out; echo a >&\"$fd\"; left=$?; exec {fd}>&-; [ \"$left\" = 0 ] && echo done",
    ),
    (
        "coprocess",
        "coproc { read -r x; echo \"$x$x\"; }; from=${COPROC[0]} to=${COPROC[1]}; \
         eval \"echo b $to>out\" && echo a >&\"$to\" && read -r x <&\"$from\" && echo \"$x\"; left=$?; \
         exec {from}<&- {to}>&-; wait; [ \"$left\" = 0 ] && echo done",
    ),
    ("exec of a program", "(exec /bin/echo a >out) && echo done"),
];

/// A call and the way it fails.
#[derive(Debug, Clone, Copy)]
struct Failure {
    call: &'static str,
    error: &'static str,
    calls: Calls,
}

/// Which of the calls of a process count.
#[derive(Debug, Clone, Copy)]
enum Calls {
    All,
    /// Those that have to do with the files of the scripts. The calls with which the shell
    /// starts are not among them, which otherwise fail before those of the command do.
    OfFiles,
}

const fn all(call: &'static str, error: &'static str) -> Failure {
    Failure {
        call,
        error,
        calls: Calls::All,
    }
}

const fn of_files(call: &'static str, error: &'static str) -> Failure {
    Failure {
        call,
        error,
        calls: Calls::OfFiles,
    }
}

/// The files that the scripts read and write.
const FILES: &[&str] = &["lines", "library", "out", "messages"];

/// The programs that they run.
const PROGRAMS: &[&str] = &["/bin/echo", "/bin/cat"];

/// The calls that start a process, with or without a copy of the shell.
const PROCESSES: Failure = all("/^(clone|clone3|fork|vfork)$", "EAGAIN");

/// Those of [`SCRIPTS`] that start a program without a copy of the shell.
const SPAWNING: &[&str] = &["program", "program to a file", "substitution of a program"];

/// Calls that are refused, but for those that `make check` goes through as well.
const REFUSED: &[Failure] = &[
    all("openat", "EMFILE"),
    all("read", "EIO"),
    all("write", "ENOSPC"),
];

/// Those that are quick to go through, and in which most of what can go wrong does.
const REFUSED_MOST: &[Failure] = &[
    all("fcntl", "EMFILE"),
    all("pipe2", "EMFILE"),
    all("memfd_create", "EMFILE"),
    all("tee", "ENOMEM"),
    all("tee", "EINVAL"),
    PROCESSES,
    of_files("execve", "ENOMEM"),
    of_files("openat", "ENFILE"),
    of_files("read", "EIO"),
    of_files("write", "ENOSPC"),
];

/// Calls that a signal interrupts.
const INTERRUPTED: &[Failure] = &[
    all("openat", "EINTR"),
    all("dup2", "EINTR"),
    all("dup3", "EINTR"),
    all("read", "EINTR"),
    all("write", "EINTR"),
    all("wait4", "EINTR"),
    all("tee", "EINTR"),
    of_files("openat", "EINTR"),
    of_files("read", "EINTR"),
    of_files("write", "EINTR"),
];

/// How a shell ended, and what it left.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    /// The status, with 128 and the signal for a shell that one ended.
    status: i32,
    stdout: String,
    stderr: String,
    /// The files that the script made.
    files: BTreeMap<String, String>,
    /// What the script found its descriptors to be after the command: `None` if the shell
    /// ended with the command.
    descriptors: Option<String>,
}

/// Where in a run the call was that was made to fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// There were not so many calls.
    None,
    /// While the shell started.
    Start,
    /// In the command, in a process that is the shell.
    Command,
    /// In a program, or in a call that does not fail this way: the shell is not to blame
    /// for what comes of it.
    Elsewhere,
}

/// The shell to test: another one can be named, to see what the tests make of it.
fn shell() -> String {
    std::env::var("PONSH_FAIL_SHELL").unwrap_or_else(|_| env!("CARGO_BIN_EXE_ponsh").to_owned())
}

/// Puts `command` between marks that show in a trace, and has the shell look at its own
/// descriptors before and after it. It looks again if they are not the same, as the call
/// that is to fail may be one of those that looking takes.
///
/// strace counts the calls of each thread and of each name, and the shell runs scripts in
/// another thread than the one it starts in. What comes before the first mark takes the
/// first counts, with which the start of the shell fails: that of a copy of the shell, of a
/// program that starts without one, and of what reads files. A process that the shell starts
/// counts from the beginning again, so its first calls fail only if they are chosen by file.
fn framed(command: &str) -> String {
    format!(
        "(:); (:); /bin/true; /bin/true
for before in 1 2 3 4 5 6 7 8; do . ./library; done; sourced=
before=(/proc/$$/fd/*); [ -e /mark-begin ]
{command}
status=$?; [ -e /mark-end ]
for try in 1 2 3; do
    after=(/proc/$$/fd/*); left=same
    [ \"${{before[*]}}\" = \"${{after[*]}}\" ] || left=\"${{before[*]##*/}} became ${{after[*]##*/}}\"
    for pair in 0:stdin 1:stdout 2:stderr; do
        [ \"/proc/$$/fd/${{pair%:*}}\" -ef \"${{pair#*:}}\" ] || left=\"$left, ${{pair%:*}} is another file\"
    done
    echo \"$left\" >descriptors && [ \"$left\" = same ] && break
done
exit $status"
    )
}

/// Stands for the directory of the script in the arguments of what it runs through.
const HERE: &str = "@here";

/// Runs `script` in a directory of its own, by way of `through`, a command that runs the
/// one after it.
fn run(through: &[&str], script: &str) -> Outcome {
    let home = tempfile::tempdir().expect("a scratch directory");
    let path = |name: &str| home.path().join(name);
    fs::write(path("script"), script).expect("the script is written");
    fs::write(path("library"), "sourced=yes\n").expect("a file is written");
    fs::write(path("lines"), "one\ntwo\n").expect("a file is written");
    fs::write(path("stdin"), "").expect("a file is written");
    let create = |name: &str| File::create(path(name)).expect("a file is made");
    let here = home.path().to_string_lossy();
    let through = through.iter().map(|arg| arg.replace(HERE, &here));
    // Whatever hangs is stopped with all that it started.
    let status = Command::new("timeout")
        .args(["-k", "1", "20"])
        .args(through)
        .args([&shell(), "script"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path())
        .current_dir(home.path())
        .stdin(File::open(path("stdin")).expect("the file is there"))
        .stdout(create("stdout"))
        .stderr(create("stderr"))
        .status()
        .expect("timeout runs");
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(home.path()).expect("the directory is there") {
        let entry = entry.expect("the directory is read");
        let name = entry.file_name().to_string_lossy().into_owned();
        files.insert(name, read(&entry.path()));
    }
    let mut take = |name: &str| files.remove(name);
    let (stdout, stderr) = (take("stdout"), take("stderr"));
    let descriptors = take("descriptors");
    for name in ["script", "library", "lines", "stdin"] {
        take(name);
    }
    Outcome {
        status: status.code().unwrap_or(-1),
        stdout: stdout.unwrap_or_default(),
        stderr: stderr.unwrap_or_default(),
        files,
        descriptors,
    }
}

fn read(path: &Path) -> String {
    String::from_utf8_lossy(&fs::read(path).unwrap_or_default()).into_owned()
}

/// How strace is called, but for what it traces and where it writes that.
const STRACE: &[&str] = &[
    "strace",
    "-f",
    "--seccomp-bpf",
    "-y",
    "-qq",
    "-e",
    "signal=none",
];

/// Runs `command` with `failure` the `nth` time that a process makes the call.
fn run_failing(command: &str, failure: Failure, nth: usize) -> (Outcome, Place) {
    let Failure { call, error, calls } = failure;
    let log = tempfile::NamedTempFile::new().expect("a scratch file");
    let log_name = log.path().to_string_lossy().into_owned();
    let trace = format!("trace=%file,{call}");
    let inject = format!("inject={call}:error={error}:when={nth}");
    let mut through = STRACE.to_vec();
    through.extend(["-o", &log_name, "-e", &trace, "-e", &inject]);
    // A file is opened by the name in the script and goes by its whole path afterwards, which
    // strace cannot find out while the file is not there.
    let whole: Vec<String> = FILES.iter().map(|name| format!("{HERE}/{name}")).collect();
    if let Calls::OfFiles = calls {
        let marks = ["/mark-begin", "/mark-end"].into_iter();
        let paths = marks.chain(PROGRAMS.iter().chain(FILES).copied());
        let paths = paths.chain(whole.iter().map(String::as_str));
        through.extend(paths.flat_map(|path| ["-P", path]));
    }
    let mut outcome = run(&through, &framed(command));
    // What strace says of the paths would pass for a message of the shell.
    let of_the_shell = |line: &&str| !line.starts_with("strace: Requested path ");
    let lines = outcome.stderr.split_inclusive('\n').filter(of_the_shell);
    outcome.stderr = lines.collect();
    let log = read(log.path());
    let place = place(&log);
    // Without a failure all of the script has to be in the trace. It is not if strace does
    // not take its options, such as the name of a call that it does not know.
    assert!(
        place != Place::None || log.contains("\"/mark-end\""),
        "strace did not run the shell for {failure:?}: {outcome:?}"
    );
    (outcome, place)
}

/// Finds the call that failed in the `log` of strace. Every process counts its calls for
/// itself, so there can be several: all in the command have to be the shell's.
fn place(log: &str) -> Place {
    let shell = format!("\"{}\"", shell());
    let mut found = Place::None;
    let mut begun = false;
    // The processes that a program took the place of the shell in.
    let mut programs = BTreeSet::new();
    // The first part of the calls that strace tells of in two.
    let mut unfinished = BTreeMap::new();
    for line in log.lines() {
        let (process, call) = line.split_once(' ').unwrap_or((line, ""));
        let mut call = call.trim_start().to_owned();
        if let Some(start) = call.strip_suffix(" <unfinished ...>") {
            unfinished.insert(process, start.to_owned());
        } else if let Some((_, end)) = call.split_once(" resumed>") {
            call = unfinished.remove(process).unwrap_or_default() + end;
        }
        begun |= call.contains("\"/mark-begin\"");
        if call.contains("\"/mark-end\"") {
            break;
        }
        if call.contains("(INJECTED)") {
            if !begun {
                found = Place::Start;
            } else if programs.contains(process) || cannot_fail(&call) {
                return Place::Elsewhere;
            } else {
                found = Place::Command;
            }
        } else if call.starts_with("execve(") && call.ends_with("= 0") && !call.contains(&shell) {
            programs.insert(process);
        }
    }
    found
}

/// Whether `call` is one that never fails the way it was made to.
fn cannot_fail(call: &str) -> bool {
    let name = call.split('(').next().unwrap_or_default();
    match name {
        // Only making a copy needs a free descriptor.
        "fcntl" => !call.contains("F_DUPFD"),
        // A pipe has no disk behind it. One that is full or closed is another matter.
        "read" | "write" => call.contains("pipe:[") && !call.contains("EINTR"),
        // A look that does not wait is not interrupted.
        "wait4" | "waitid" => call.contains("WNOHANG"),
        _ => false,
    }
}

/// Whether strace can be used here, in the way that it is.
fn can_trace() -> bool {
    let traced = Command::new(STRACE[0])
        .args(&STRACE[1..])
        .args(["-o", "/dev/null", "-P", "/mark-begin"])
        .args(["-e", "trace=%file,getppid"])
        .args(["-e", "inject=getppid:error=EPERM:when=1", "true"])
        .output();
    let can = traced.is_ok_and(|traced| traced.status.success());
    if !can {
        eprintln!("skipped: strace cannot trace the shell here");
    }
    can
}

/// What is wrong with a shell that did not get to a proper end.
fn breakdown(outcome: &Outcome) -> Option<&'static str> {
    match outcome.status {
        // The status of timeout, also for what it had to kill.
        124 | 137 => Some("it did not end"),
        _ if outcome.stderr.contains("panicked") => Some("it panicked"),
        // An abort, as a panic is.
        134 => Some("it was aborted"),
        _ => None,
    }
}

/// What is wrong with how a command went that something was refused to, if it is not how it
/// goes otherwise.
fn complaint(usual: &Outcome, failed: &Outcome) -> Option<&'static str> {
    let broken = breakdown(failed);
    if broken.is_some() {
        return broken;
    }
    let left = failed.descriptors.as_deref();
    if left.is_some_and(|left| left != "same\n") {
        return Some("the descriptors are not what they were");
    }
    let result = |outcome: &Outcome| {
        (
            outcome.status,
            outcome.stdout.clone(),
            outcome.files.clone(),
        )
    };
    if result(failed) == result(usual) {
        return None;
    }
    if failed.status == 0 {
        return Some("it did less than it should, and ended with success");
    }
    // The file that takes the messages may be the one that could not be written.
    let told = !failed.stderr.is_empty() || failed.files.values().any(|file| file.contains(": "));
    (!told).then_some("it failed without a word")
}

/// One command and what fails in it.
struct Case {
    name: &'static str,
    command: &'static str,
    failure: Failure,
}

/// Lets the call of `case` fail the first time, the second time and so on, up to the last
/// time the command makes it. Returns how often it failed in the command, which leaves out
/// the start of the shell, and what went wrong.
fn sweep(case: &Case) -> (usize, Vec<String>) {
    let usual = run(&[], &framed(case.command));
    assert_eq!(usual.status, 0, "{}: {usual:?}", case.name);
    assert_eq!(
        usual.descriptors.as_deref(),
        Some("same\n"),
        "{}",
        case.name
    );
    let mut wrong = Vec::new();
    let mut runs = 0;
    for nth in 1.. {
        let (outcome, place) = run_failing(case.command, case.failure, nth);
        let complaint = match place {
            Place::None => break,
            Place::Elsewhere => continue,
            // Not even the libraries may be there: all that is asked is that it ends.
            Place::Start => breakdown(&outcome),
            Place::Command if case.failure.error == "EINTR" => {
                (outcome != usual).then_some("an interrupted call made a difference")
            }
            Place::Command => complaint(&usual, &outcome),
        };
        runs += usize::from(place == Place::Command);
        if let Some(complaint) = complaint {
            wrong.push(format!(
                "{} ({}), call {nth} of {:?}: {complaint}\n{outcome:#?}",
                case.name, case.command, case.failure
            ));
        }
    }
    (runs, wrong)
}

/// Sweeps over all commands with each of `failures`, several at a time.
fn sweep_all(failures: &[Failure]) {
    if !can_trace() {
        return;
    }
    let of = |&failure: &Failure| {
        SCRIPTS.iter().map(move |&(name, command)| Case {
            name,
            command,
            failure,
        })
    };
    let cases: Vec<Case> = failures.iter().flat_map(of).collect();
    let next = AtomicUsize::new(0);
    let done = Mutex::new((BTreeMap::new(), Vec::new()));
    let threads = thread::available_parallelism().map_or(2, |count| count.get().min(8));
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(case) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (runs, wrong) = sweep(case);
                    let mut done = done.lock().expect("no thread panicked");
                    let Failure { call, error, calls } = case.failure;
                    let failure = format!("{call} {error} {calls:?}");
                    done.0.insert((failure, case.name), runs);
                    done.1.extend(wrong);
                }
            });
        }
    });
    let (runs, wrong) = done.into_inner().expect("no thread panicked");
    let mut of_failure = BTreeMap::new();
    for ((failure, _), runs) in &runs {
        *of_failure.entry(failure).or_insert(0) += runs;
    }
    for (failure, runs) in &of_failure {
        println!("{failure}: {runs} calls failed");
    }
    println!("{} went wrong", wrong.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    // A test that lets nothing fail has not tested anything.
    for (failure, runs) in of_failure {
        assert!(runs > 0, "no call failed in a command: {failure}");
    }
    for ((failure, name), runs) in &runs {
        if failure.starts_with(PROCESSES.call) && SPAWNING.contains(name) {
            println!("{name}: {runs} starts of a process failed");
            assert!(*runs > 0, "no start of a process failed: {name}");
        }
    }
}

#[test]
fn a_call_that_is_refused_is_an_error_of_the_command() {
    sweep_all(REFUSED_MOST);
}

#[test]
#[ignore = "takes a while: make fail-calls"]
fn any_other_call_that_is_refused_is_an_error_of_the_command_too() {
    sweep_all(REFUSED);
}

#[test]
#[ignore = "takes a while: make fail-calls"]
fn a_call_that_is_interrupted_makes_no_difference() {
    sweep_all(INTERRUPTED);
}

/// Every one of the commands with room for only so many descriptors, for real.
#[test]
fn a_command_that_runs_out_of_descriptors_fails_and_undoes_what_it_did() {
    let mut wrong = Vec::new();
    for &(name, command) in SCRIPTS {
        let usual = run(&[], &framed(command));
        for limit in 3..24 {
            let limited =
                format!("ulimit -Sn {limit}\n{command}\nleft=$?; ulimit -Sn 256; (exit \"$left\")");
            let failed = run(&[], &framed(&limited));
            if let Some(complaint) = complaint(&usual, &failed) {
                wrong.push(format!(
                    "{name} ({command}), {limit} descriptors: {complaint}\n{failed:#?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[test]
fn what_cannot_be_written_is_an_error_of_the_command() {
    // There is room for some of it in the file with the limit: the rest is refused.
    for command in [
        "echo a >/dev/full",
        "printf a >/dev/full",
        "{ echo a; } >/dev/full",
        "f() { echo a; }; f >/dev/full",
        "(echo a) >/dev/full",
        "eval 'echo a' >/dev/full",
        "declare -p HOME >/dev/full",
        "set >/dev/full",
        "type cd >/dev/full",
        "/bin/echo a >/dev/full",
        "echo a | /bin/cat >/dev/full",
        "trap '' XFSZ; ulimit -f 1; printf '%03000d' 1 >out",
    ] {
        let failed = run(&[], &framed(command));
        assert_eq!(failed.status, 1, "{command}: {failed:?}");
        assert!(!failed.stderr.is_empty(), "{command}: {failed:?}");
        let left = failed.descriptors.as_deref();
        assert_eq!(left, Some("same\n"), "{command}: {failed:?}");
        if let Some(out) = failed.files.get("out") {
            assert_eq!(out.len(), 1024, "{command}");
        }
    }
}

#[test]
fn input_that_comes_in_pieces_is_read_whole() {
    let command =
        "pieces() { local x; while read -rN1 x; do printf '%s' \"$x\"; /bin/sleep 0.002; done; }
[ \"$(pieces <lines)\" = $'one\\ntwo' ] || echo substitution
pieces <lines | { read -r x; read -r y; [ \"$x $y\" = 'one two' ]; } || echo read
mapfile -t x < <(pieces <lines); [ \"${x[*]}\" = 'one two' ] || echo mapfile
[ \"$(pieces <<<'echo a; echo b' | \"$BASH\")\" = $'a\\nb' ] || echo script
[ \"$(. <(pieces <library); echo \"$sourced\")\" = yes ] || echo source";
    let outcome = run(&[], &framed(command));
    assert_eq!(
        (outcome.status, outcome.stdout.as_str()),
        (0, ""),
        "{outcome:?}"
    );
    assert_eq!(outcome.stderr, "");
}

#[test]
fn signals_that_a_trap_takes_do_not_cut_what_is_read_and_written() {
    // Both ends of the pipes wait for each other all the time, and are interrupted then.
    let command = "trap 'n=$((n + 1))' USR1; n=0
{ while kill -USR1 $$; do /bin/sleep 0.001; done 2>/dev/null; } & killer=$!
printf -v long '%0100000d' 1
for i in 1 2 3 4 5; do
    x=$(/bin/sleep 0.01; printf '%s' \"$long\"); [ \"$x\" = \"$long\" ] || echo substitution
    printf '%s\\n' \"$long\" > >(/bin/sleep 0.01; /bin/cat >part; /bin/mv part \"out$i\")
    until [ -e \"out$i\" ]; do /bin/sleep 0.001; done
    [ \"$(<\"out$i\")\" = \"$long\" ] || echo written
    mapfile -t x <<<\"$long\"; [ \"$x\" = \"$long\" ] || echo here-string
done
kill \"$killer\"; wait \"$killer\"; [ \"$n\" -gt 5 ] || echo \"only $n signals\"; /bin/rm -f out*";
    let outcome = run(&[], &framed(command));
    assert_eq!(
        (outcome.status, outcome.stdout.as_str()),
        (0, ""),
        "{outcome:?}"
    );
}

#[test]
fn a_descriptor_with_the_highest_number_there_is_does_no_harm() {
    // The job makes the shell keep track of the numbers that are used.
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", ": & : 2147483647</dev/null; echo \"status:$?\""])
        .output()
        .expect("the shell starts");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "status:1\n");
}
