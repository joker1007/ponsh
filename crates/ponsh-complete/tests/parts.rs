//! Tests of the parts of completion.

use ponsh_complete::bash::{dequote, split};
use ponsh_complete::carapace;
use ponsh_complete::colors::{FileKind, LsColors};
use ponsh_complete::json::{self, Value};
use ponsh_complete::matcher::{self, Fit};
use ponsh_complete::menu::{Menu, MenuStyles, drawn_width};
use ponsh_complete::parse::{Role, parse, quote, typed_tildes};
use ponsh_complete::{Candidate, Completion, End, Quoting, common_prefix};
use proptest::prelude::*;

const BREAKS: &str = " \t\n\"'><=;|&(:";

#[test]
fn the_word_and_its_command_are_found() {
    let line = parse("git checkout ma");
    assert_eq!(line.role, Role::Argument);
    assert_eq!(line.words, ["git", "checkout"]);
    assert_eq!(line.current, "ma");
    assert_eq!(line.start, 13);
    assert_eq!(line.words_start, 0);

    let line = parse("echo hi; FOO=1 gi");
    assert_eq!(line.role, Role::Command);
    assert_eq!(line.current, "gi");
    assert_eq!(line.words, Vec::<String>::new());

    let line = parse("if true; then ls ");
    assert_eq!(line.role, Role::Argument);
    assert_eq!(line.words, ["ls"]);
    assert_eq!(line.current, "");
    assert_eq!(line.words_start, 14);

    let line = parse("ls | sort > out");
    assert_eq!((line.role, line.current.as_str()), (Role::Redirect, "out"));
    assert_eq!(line.words, ["sort"]);

    let line = parse("cat 2>");
    assert_eq!(line.role, Role::Redirect);
}

#[test]
fn quoting_is_taken_off_the_words() {
    let line = parse("cp 'my file' \"other $HOME\" a\\ b");
    assert_eq!(line.words, ["cp", "my file", "other $HOME"]);
    assert_eq!(line.current, "a b");
    let line = parse("cat \"half open");
    assert_eq!((line.current.as_str(), line.start), ("half open", 4));
}

#[test]
fn variables_and_substitutions_are_seen() {
    let line = parse("echo $HO");
    assert_eq!(
        (line.role, line.current.as_str(), line.start),
        (Role::Variable, "HO", 6)
    );
    let line = parse("echo \"x${PA");
    assert_eq!((line.role, line.current.as_str()), (Role::Variable, "PA"));
    let line = parse("echo $(git sta");
    assert_eq!((line.role, line.current.as_str()), (Role::Argument, "sta"));
    assert_eq!(line.words, ["git"]);
    let line = parse("echo $(date) x");
    assert_eq!(line.words, ["echo", "$(date)"]);
    let line = parse("FOO=ba");
    assert_eq!(
        (line.role, line.current.as_str(), line.start),
        (Role::Redirect, "ba", 4)
    );
}

#[test]
fn words_are_cut_as_bash_cuts_them() {
    let cut = |line: &str| split(line, BREAKS);
    assert_eq!(cut("cmd a::b=c").words, ["cmd", "a", "::", "b", "=", "c"]);
    let words = cut("cmd --opt=");
    assert_eq!(words.words, ["cmd", "--opt", "="]);
    assert_eq!(words.start, 10);
    assert_eq!(cut("cmd a >> b").words, ["cmd", "a", ">>", "b"]);
    assert_eq!(cut("cmd \"a b\" c\\ d").words, ["cmd", "\"a b\"", "c\\ d"]);
    let words = cut("cmd host:pa");
    assert_eq!(
        (words.words.last().map(String::as_str), words.start),
        (Some("pa"), 9)
    );
    assert_eq!(cut("cmd a ").words, ["cmd", "a", ""]);
    assert_eq!(cut("cmd 'x y").words, ["cmd", "'x y"]);
    assert_eq!(cut("cmd $(echo hi) x").words, ["cmd", "$(echo hi)", "x"]);
    assert_eq!(cut("").words, [""]);
    assert_eq!(dequote("'x y"), "x y");
    assert_eq!(dequote("a\\ b\"c\\\"d\""), "a bc\"d");
}

#[test]
fn candidates_fit_in_order_of_closeness() {
    assert_eq!(matcher::fit("Makefile", "Mak"), Some(Fit::Prefix));
    assert_eq!(matcher::fit("Makefile", "mak"), Some(Fit::PrefixAnyCase));
    assert_eq!(matcher::fit("Makefile", "file"), Some(Fit::Within));
    assert_eq!(matcher::fit("Makefile", "mfl"), Some(Fit::Scattered));
    assert_eq!(matcher::fit("Makefile", "x"), None);
    let names = ["main.rs", "Makefile", "domain", "mxa"];
    assert_eq!(matcher::best(names.iter().copied(), "ma"), [0, 1]);
    assert_eq!(matcher::best(names.iter().copied(), "omai"), [2]);
    assert_eq!(matcher::ranked(names.iter().copied(), "ma"), [0, 1, 2, 3]);
    assert_eq!(
        common_prefix(["checkout", "cherry", "check-attr"].into_iter()),
        "che"
    );
    assert_eq!(
        common_prefix(["\u{3042}\u{3044}", "\u{3042}\u{3046}"].into_iter()),
        "\u{3042}"
    );
}

#[test]
fn tildes_for_a_home_directory_are_told_apart() {
    assert_eq!(typed_tildes("~/x~"), [0]);
    assert_eq!(typed_tildes("PATH=~/a\\ b:~/c"), [5, 11]);
    // A quote before or around one makes it a character.
    for typed in ["\\~/x", "'~/x", "\"~/x", "x\\=~", "x=''~", "a~", ""] {
        assert!(typed_tildes(typed).is_empty(), "{typed}");
    }
    assert_eq!(parse("dd if=~/x").tildes, [3]);
    // The value of an assignment is a word of its own.
    assert_eq!(parse("PATH=~/a:~/b").tildes, [0, 4]);
}

#[test]
fn a_reference_that_starts_a_word_is_told_apart() {
    let reference = |text: &str| {
        let line = parse(text);
        (line.current, line.reference)
    };
    assert_eq!(reference("ls $HOME/do"), ("$HOME/do".to_owned(), 5));
    assert_eq!(reference("ls ${HOME}/do"), ("${HOME}/do".to_owned(), 7));
    assert_eq!(reference("ls \"$HOME/do"), ("$HOME/do".to_owned(), 5));
    assert_eq!(reference("cat <$HOME/do"), ("$HOME/do".to_owned(), 5));
    // The value that a word assigns starts after the name.
    assert_eq!(reference("x=$HOME/do"), ("$HOME/do".to_owned(), 5));
    assert_eq!(reference("x=\"${HOME}/do"), ("${HOME}/do".to_owned(), 7));
    assert_eq!(reference("x=a$HOME/do").1, 0);
    assert_eq!(reference("ls --at=$HOME/do").1, 0);
    // Not a reference to a variable, or not at the start.
    assert_eq!(reference("ls \\$HOME/do").1, 0);
    assert_eq!(reference("ls '$HOME'/do").1, 0);
    assert_eq!(reference("ls x$HOME/do").1, 0);
    assert_eq!(reference("ls ${HOME:-x}/do").1, 0);
    assert_eq!(reference("ls $(pwd)/do").1, 0);
    assert_eq!(reference("ls $/do").1, 0);
    let written = |value: &str, length: usize| {
        let completion = Completion {
            quoting: Quoting::ShellAfterReference(length),
            ..Completion::default()
        };
        completion.written(value)
    };
    assert_eq!(written("$HOME/my dir/$x", 5), "$HOME/my\\ dir/\\$x");
    // A length that is not one of the value quotes all of it.
    assert_eq!(written("$H", 5), "\\$H");
}

#[test]
fn words_are_quoted_for_the_shell() {
    assert_eq!(quote("my file (1).txt", &[]), "my\\ file\\ \\(1\\).txt");
    assert_eq!(quote("~/x", &[0]), "~/x");
    assert_eq!(quote("~x", &[]), "\\~x");
    assert_eq!(quote("x=~", &[]), "x=\\~");
    assert_eq!(quote("k=a:~b~", &[]), "k=a:\\~b~");
    assert_eq!(quote("~a:~/b c", &[3]), "\\~a:~/b\\ c");
    assert_eq!(quote("#a#", &[]), "\\#a#");
}

#[test]
fn json_is_read() {
    let value = json::parse(
        r#" {"a": [1, -2.5e1, "x\ny\u00e9\ud83d\ude00"], "b": {"c": null, "d": true}} "#,
    );
    let value = value.expect("valid JSON");
    let list = value.get("a").and_then(Value::as_array).expect("an array");
    assert_eq!(list[1], Value::Number(-25.0));
    assert_eq!(list[2].as_str(), Some("x\ny\u{e9}\u{1f600}"));
    assert_eq!(
        value.get("b").and_then(|b| b.get("d")),
        Some(&Value::Bool(true))
    );
    assert!(json::parse("{\"a\": }").is_err());
    assert!(json::parse("[1, 2").is_err());
    assert!(json::parse(&"[".repeat(1000)).is_err());
}

#[test]
fn the_lines_of_the_menu_are_the_ones_that_were_drawn() {
    // Eight columns each: a terminal forty wide has room for four, since its last column
    // stays free.
    let mut menu = Menu::new(names(12));
    assert_eq!(menu.render(40, 10).len(), 3);
    menu.move_lines(1);
    assert_eq!(chosen(&menu), Some("item04"));
    menu.move_lines(-1);
    assert_eq!(chosen(&menu), Some("item00"));
}

#[test]
fn a_style_that_is_no_color_is_left_out() {
    assert_eq!(carapace::style("#a2fé9 bold"), "1");
    assert_eq!(carapace::style("#zzzzzz #12"), "");
    assert_eq!(carapace::style("#102030"), "38;2;16;32;48");
}

#[test]
fn the_commands_of_carapace_are_read_from_either_listing() {
    let named = |name: &str| (name.to_owned(), vec![name.to_owned()]);
    let lines = "git  the stupid content tracker\ntar  an archiver\n";
    assert_eq!(carapace::commands(lines), [named("git"), named("tar")]);
    let object = r#"{"git": [{"name": "git"}], "tar": []}"#;
    assert_eq!(carapace::commands(object), [named("git"), named("tar")]);
    assert_eq!(carapace::commands("{ not json"), []);
    assert_eq!(carapace::commands(""), []);
}

#[test]
fn carapace_is_asked_in_the_way_that_reads_the_fewest_specs() {
    let asked_with = |entries: &str| {
        let listing = format!(r#"{{"tool": {entries}}}"#);
        let mut commands = carapace::commands(&listing);
        assert_eq!(commands.len(), 1, "{listing}");
        commands.remove(0).1
    };
    // A command that is built in is looked up in its group, which has no specs in it.
    assert_eq!(asked_with(r#"[{"group": "unix"}]"#), ["tool@unix"]);
    assert_eq!(
        asked_with(r#"[{"group": "bridge", "variant": "cobra"}]"#),
        ["tool/cobra@bridge"]
    );
    // One with a spec is completed from that file alone.
    assert_eq!(
        asked_with(r#"[{"group": "user", "spec": "/s/tool.yaml"}]"#),
        ["--run", "/s/tool.yaml", "_carapace"]
    );
    // The first is the one that carapace would choose.
    assert_eq!(
        asked_with(r#"[{"group": "user", "spec": "/s/tool.yaml"}, {"group": "common"}]"#),
        ["--run", "/s/tool.yaml", "_carapace"]
    );
    // What an overlay adds to a spec is lost when the file is run.
    assert_eq!(
        asked_with(r#"[{"group": "user", "spec": "/s/tool.yaml", "overlay": "/o/tool.yaml"}]"#),
        ["tool"]
    );
    assert_eq!(
        asked_with(r#"[{"group": "common", "overlay": "/o/tool.yaml"}]"#),
        ["tool@common"]
    );
}

#[test]
fn the_answers_of_carapace_are_read() {
    let answer = r##"{"version":"v1","nospace":"/","values":[
        {"value":"src/","display":"src/","style":"#89b4fa","tag":"files"},
        {"value":"--color","description":"colorize","style":"bold blue","tag":"flags"}]}"##;
    let candidates = carapace::candidates(answer).expect("an answer");
    assert_eq!(candidates.len(), 2);
    assert_eq!(candidates[0].end, End::Open);
    assert_eq!(candidates[0].style, "38;2;137;180;250");
    assert_eq!(candidates[1].display, "--color");
    assert_eq!(candidates[1].end, End::Space);
    assert_eq!(candidates[1].style, "1;34");
    assert_eq!(
        carapace::style("dim bg-bright-red color208 nonsense"),
        "2;101;38;5;208"
    );
    assert!(carapace::candidates("").is_err());
}

#[test]
fn files_get_the_colors_of_ls() {
    let colors = LsColors::parse("di=01;34:ln=36:*.rs=33:*.tar.gz=31:ex=32:bad=\u{1b}[0m");
    assert_eq!(colors.style("src", FileKind::Directory), "01;34");
    assert_eq!(colors.style("main.rs", FileKind::Plain), "33");
    assert_eq!(colors.style("a.tar.gz", FileKind::Plain), "31");
    assert_eq!(colors.style("run", FileKind::Executable), "32");
    assert_eq!(colors.style("notes", FileKind::Plain), "");
    assert_eq!(colors.style("x", FileKind::Link), "36");
}

fn names(count: usize) -> Vec<Candidate> {
    (0..count)
        .map(|index| Candidate::new(format!("item{index:02}")))
        .collect()
}

fn chosen(menu: &Menu) -> Option<&str> {
    menu.chosen().map(|chosen| chosen.value.as_str())
}

#[test]
fn a_menu_is_a_grid_that_one_moves_in() {
    let mut menu = Menu::new(names(10));
    let lines = menu.render(41, 10);
    // Eight columns each: five in a line.
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("\u{1b}[7mitem00\u{1b}[0m"), "{lines:?}");
    menu.next();
    assert_eq!(chosen(&menu), Some("item01"));
    menu.move_lines(1);
    assert_eq!(chosen(&menu), Some("item06"));
    menu.move_lines(1);
    assert_eq!(chosen(&menu), Some("item01"));
    menu.previous();
    menu.previous();
    assert_eq!(chosen(&menu), Some("item09"));
}

#[test]
fn a_menu_is_drawn_in_the_styles_it_is_given() {
    let candidates = vec![
        Candidate::new("checkout")
            .described("Switch branches")
            .tagged("main"),
        Candidate::new("commit")
            .described("Record changes")
            .tagged("other"),
    ];
    let mut styles = MenuStyles::default();
    styles.selected = "1;7".to_owned();
    styles.description = String::new();
    styles.group = "35".to_owned();
    let mut menu = Menu::new(candidates);
    menu.set_styles(styles);
    let lines = menu.render(60, 6);
    assert_eq!(lines[0], "\u{1b}[35mmain\u{1b}[0m");
    assert!(
        lines[1].starts_with("\u{1b}[1;7mcheckout\u{1b}[0m"),
        "{lines:?}"
    );
    // With no style the text is as it is.
    assert!(lines[1].ends_with("Switch branches"), "{lines:?}");
    assert_eq!(lines[2], "\u{1b}[35mother\u{1b}[0m");
    assert!(lines[3].starts_with("commit"), "{lines:?}");
    // The chosen candidate shows whatever is asked for.
    let mut styles = MenuStyles::default();
    styles.selected = String::new();
    menu.set_styles(styles);
    let lines = menu.render(60, 6);
    assert!(
        lines[1].starts_with("\u{1b}[7mcheckout\u{1b}[0m"),
        "{lines:?}"
    );
}

#[test]
fn a_menu_is_narrowed_grouped_and_scrolled() {
    let mut candidates = vec![
        Candidate::new("checkout")
            .described("Switch branches")
            .tagged("main"),
        Candidate::new("cherry")
            .described("Find commits")
            .tagged("other"),
        Candidate::new("commit")
            .described("Record changes")
            .tagged("main"),
    ];
    candidates.extend(names(30).into_iter().map(|name| name.tagged("other")));
    let mut menu = Menu::new(candidates);
    let lines = menu.render(60, 6);
    assert_eq!(lines.len(), 6);
    assert!(lines[0].contains("main"), "{lines:?}");
    assert!(lines[1].contains("checkout") && lines[1].contains("Switch branches"));
    assert!(
        lines[2].contains("commit"),
        "groups stay together: {lines:?}"
    );
    assert!(lines[5].contains("1/33"));
    for _ in 0..20 {
        menu.next();
    }
    let lines = menu.render(60, 6);
    assert!(
        lines.iter().any(|line| line.contains("\u{1b}[7mitem17")),
        "{lines:?}"
    );
    menu.set_filter("chr");
    assert_eq!(menu.len(), 1);
    assert_eq!(chosen(&menu), Some("cherry"));
    menu.set_filter("zzz");
    assert!(menu.is_empty());
    assert_eq!(menu.chosen(), None);
    menu.next();
    menu.move_lines(1);
}

proptest! {
    #[test]
    fn any_line_is_taken_apart(line in "[ a-z$'\"\\\\;|&(){}<>=:~`\u{3042}-]{0,30}") {
        let parsed = parse(&line);
        prop_assert!(parsed.start <= line.len());
        prop_assert!(line.is_char_boundary(parsed.start));
        prop_assert!(parsed.words_start <= line.len());
        let words = split(&line, BREAKS);
        prop_assert!(!words.words.is_empty());
        prop_assert!(line.is_char_boundary(words.start));
        let _ = dequote(&line);
    }

    #[test]
    fn a_quoted_word_reads_as_itself(word in "[ -~\u{3042}]{1,12}") {
        let quoted = quote(&word, &[]);
        let line = format!("echo {quoted}");
        let parsed = parse(&line);
        prop_assert_eq!(parsed.current, word.clone());
        prop_assert_eq!(dequote(&quoted), word);
    }

    #[test]
    fn a_menu_never_draws_wider_than_the_terminal(
        displays in prop::collection::vec("[a-z\u{3042}\u{1b}]{0,30}", 0..40),
        described in any::<bool>(),
        columns in 1_usize..100,
        height in 0_usize..12,
        moves in prop::collection::vec(0_u8..4, 0..20),
        filter in "[a-z]{0,2}",
    ) {
        let candidates = displays.iter().enumerate().map(|(index, display)| {
            let candidate = Candidate::new(display.clone()).tagged(if index % 3 == 0 { "a" } else { "" });
            if described { candidate.described("what it is, at some length") } else { candidate }
        });
        let mut menu = Menu::new(candidates.collect());
        menu.set_filter(&filter);
        for step in moves {
            match step {
                0 => menu.next(),
                1 => menu.previous(),
                2 => menu.move_lines(1),
                _ => menu.move_lines(-1),
            }
            let lines = menu.render(columns, height);
            prop_assert!(lines.len() <= height.max(2) + 1);
            for line in &lines {
                prop_assert!(drawn_width(line) < columns.max(2), "{line:?}");
            }
        }
    }

    #[test]
    fn any_text_is_json_or_an_error(text in "[\\[\\]{}\",:0-9a-z\\\\ u.-]{0,40}") {
        let _ = json::parse(&text);
    }
}
