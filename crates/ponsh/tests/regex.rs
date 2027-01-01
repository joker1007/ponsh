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

// The C library looks for its locales where LOCPATH says.
#[cfg(target_env = "gnu")]
#[test]
fn without_a_locale_for_utf8_bytes_are_matched() {
    let script = "[[ あ =~ ^...$ ]]; echo $?; [[ xあ =~ x(あ) ]]; echo \"$? ${BASH_REMATCH[1]}\"";
    assert_eq!(output(&[("LOCPATH", "/nonexistent")], script), "0\n0 あ\n");
}
