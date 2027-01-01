//! What `[[ =~ ]]` does beyond bash, or where the system has no locale for UTF-8.

use std::process::Command;

/// What `script` writes in the locale C.UTF-8, run with the variables of `environment`.
#[track_caller]
fn output(environment: &[(&str, &str)], script: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_ponsh"))
        .args(["-c", script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C.UTF-8")
        .envs(environment.iter().copied())
        .output()
        .expect("ponsh starts");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "", "{script}");
    String::from_utf8(output.stdout).expect("the output is text")
}

// Bash takes these ranges only in some locales, by their order of letters, and calls them
// wrong in C.UTF-8.
#[test]
fn a_range_of_letters_beyond_ascii_goes_by_their_numbers() {
    let script = "for x in あ ん ア 龍 a é - ']'; do for r in [ぁ-ん] [^ぁ-ん] [一-龠ァ-ヶ] []a-ý-]; do \
                  [[ $x =~ ^$r$ ]]; echo -n $?; done; echo -n ' '; done; echo";
    assert_eq!(
        output(&[], script),
        "0111 0111 1001 1001 1010 1010 1010 1010 \n"
    );
    let script = "[[ xひらがなy =~ ([ぁ-ん]+)(.) ]]; echo \"$? ${BASH_REMATCH[*]}\"; \
                  shopt -s nocasematch; [[ È =~ ^[á-ý]$ ]]; echo $?; \
                  LC_ALL=C; [[ あ =~ ^[ぁ-ん]$ ]]; echo $?";
    assert_eq!(output(&[], script), "0 ひらがなy ひらがな y\n0\n1\n");
}

/// Whether the C library finds no C.UTF-8 if it is to look for its locales in a directory that
/// does not exist. On some systems, such as Ubuntu, it has that one in any case.
#[cfg(target_env = "gnu")]
fn locpath_hides_the_locale() -> bool {
    Command::new("locale")
        .arg("charmap")
        .env("LOCPATH", "/nonexistent")
        .env("LC_ALL", "C.UTF-8")
        .output()
        .is_ok_and(|output| output.stdout.trim_ascii() != b"UTF-8")
}

// The C library looks for its locales where LOCPATH says.
#[cfg(target_env = "gnu")]
#[test]
fn without_a_locale_for_utf8_bytes_are_matched() {
    if !locpath_hides_the_locale() {
        return;
    }
    let script = "[[ あ =~ ^...$ ]]; echo $?; [[ xあ =~ x(あ) ]]; echo \"$? ${BASH_REMATCH[1]}\"";
    assert_eq!(output(&[("LOCPATH", "/nonexistent")], script), "0\n0 あ\n");
}

// Without a free descriptor the C library cannot read a locale. That says nothing about
// whether the system has one.
#[test]
fn a_locale_that_could_not_be_read_is_looked_for_again() {
    let script = "limit=$(ulimit -Sn); ulimit -Sn 3; [[ あ =~ ^.$ ]]; [[ あ =~ ^.$ ]]; echo $?; \
                  ulimit -Sn \"$limit\"; [[ あ =~ ^.$ ]]; echo $?";
    assert_eq!(output(&[], script), "1\n0\n");
}

#[test]
fn nocasematch_goes_for_a_negated_range_beyond_ascii() {
    let script = "r='^[^á-ý]$'; for x in é È あ; do [[ $x =~ $r ]]; echo -n $?; done; \
                  shopt -s nocasematch; for x in é È あ; do [[ $x =~ $r ]]; echo -n $?; done; echo";
    assert_eq!(output(&[], script), "100110\n");
}

// A backslash in a bracket expression is a member like any other.
#[test]
fn a_backslash_does_not_keep_a_bracket_expression_open() {
    let script = "r='^[a\\]-あ][ぁ-ん]$'; [[ '\\-あ]い' =~ $r ]]; echo $?; [[ いい =~ $r ]]; echo $?; \
                  r='^[\\-あ]$'; [[ ']' =~ $r ]]; echo $?; [[ い =~ $r ]]; echo $?";
    assert_eq!(output(&[], script), "0\n1\n0\n1\n");
}
