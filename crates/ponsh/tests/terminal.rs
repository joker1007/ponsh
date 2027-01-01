//! Which process group is in the foreground of the terminal when a program starts.
//!
//! A shell hands the terminal over itself as well, so what it runs shows now and then only
//! whether the program had it in time. Here nothing but the start of the program does that.

use std::ffi::CString;
use std::process::Command;
use std::time::Duration;

use ponsh_sys::{Handover, Pid, STDIN, Setup, Strings};
use ponsh_testkit::pty::PtySession;

/// Starts a program that sleeps, in a process group of its own, with the terminal.
fn start(handover: Handover) -> Pid {
    let mut args = Strings::new();
    args.push(&[b"sleep"]);
    args.push(&[b"60"]);
    let setup = Setup {
        group: Some(0),
        terminal: Some((STDIN, handover)),
        ..Setup::default()
    };
    let path = CString::new("/bin/sleep").expect("there is no NUL");
    ponsh_sys::spawn(&path, &args, &Strings::new(), &setup).expect("the program starts")
}

#[test]
#[ignore = "takes the terminal: the next test runs it on one of its own"]
fn on_this_terminal() {
    let front = || ponsh_sys::foreground_group(STDIN).expect("there is a terminal");
    let first = start(Handover::FromCaller);
    assert_eq!(front(), first, "the caller had it");
    // This process is in the background from here on.
    let second = start(Handover::FromCaller);
    assert_eq!(front(), first, "somebody else had it");
    let third = start(Handover::Always);
    assert_eq!(front(), third, "it is taken from whoever has it");
    for pid in [first, second, third] {
        ponsh_sys::kill(pid, ponsh_sys::SIGKILL).expect("the program runs");
        ponsh_sys::wait(pid).expect("the program is a child");
    }
    let last = start(Handover::FromCaller);
    assert_eq!(front(), last, "the group that had it is gone");
    ponsh_sys::kill(last, ponsh_sys::SIGKILL).expect("the program runs");
    ponsh_sys::wait(last).expect("the program is a child");
}

#[test]
fn a_program_gets_the_terminal_as_it_is_told() {
    let mut command = Command::new(std::env::current_exe().expect("the test has a path"));
    command.args(["--ignored", "--exact", "on_this_terminal"]);
    let mut session = PtySession::spawn(command).expect("the test starts");
    let passed = session.wait_for(b"1 passed", 0, Duration::from_secs(20));
    assert!(
        passed.is_ok(),
        "{}",
        String::from_utf8_lossy(session.output())
    );
}
