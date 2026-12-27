//! What a shell says a name is where a command is expected, without looking at files.

use std::path::PathBuf;

use ponsh_interp::{CommandSearch, CommandWord, Shell};

fn programs(paths: &[&str]) -> CommandSearch {
    CommandSearch::Programs(paths.iter().map(PathBuf::from).collect())
}

#[test]
fn what_the_shell_has_itself_is_known_at_once() {
    let mut shell = Shell::new(b"ponsh".to_vec(), Vec::new());
    assert_eq!(shell.run(b"PATH=/one; mine() { :; }"), 0);
    let known = |shell: &mut Shell, name: &str| shell.command_search(name);
    assert_eq!(
        known(&mut shell, "mine"),
        CommandSearch::Known(CommandWord::Function)
    );
    assert_eq!(
        known(&mut shell, "if"),
        CommandSearch::Known(CommandWord::Keyword)
    );
    assert_eq!(
        known(&mut shell, "echo"),
        CommandSearch::Known(CommandWord::Builtin)
    );
    // A builtin that was turned off is a program, if there is one.
    assert_eq!(shell.run(b"enable -n echo"), 0);
    assert_eq!(known(&mut shell, "echo"), programs(&["/one/echo"]));
}

#[test]
fn a_program_is_looked_for_in_the_directories_of_the_path() {
    let mut shell = Shell::new(b"ponsh".to_vec(), Vec::new());
    // An entry with nothing in it is the directory the shell is in.
    assert_eq!(shell.run(b"PATH=/one::relative:"), 0);
    let expected = ["/one/tool", "./tool", "relative/tool", "./tool"];
    assert_eq!(shell.command_search("tool"), programs(&expected));
    // A name with a slash is the file itself.
    assert_eq!(shell.command_search("some/tool"), programs(&["some/tool"]));
    assert_eq!(shell.command_search("/bin/tool"), programs(&["/bin/tool"]));
    // Without the variable nothing is searched, not even that directory.
    assert_eq!(shell.run(b"unset PATH"), 0);
    assert_eq!(shell.command_search("tool"), programs(&[]));
}
