//! Looking for what a script written for zsh does differently under bash rules.

use std::fmt;

use crate::ast::{
    AndOrList, Arg, AssignValue, Assignment, Command, CommandKind, CondExpr, List, ParamOp,
    Pipeline, RedirectOp, RedirectTarget, Subscript, Word, WordPart, WordPartKind,
};

/// Something in a script that means another thing here than in zsh, or nothing at all.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Finding {
    /// The line, counted from one.
    pub line: usize,
    /// The byte in the line, counted from one.
    pub column: usize,
    /// A short name for the kind of finding.
    pub code: &'static str,
    /// What is found and what to write instead.
    pub message: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Finding {
            line,
            column,
            code,
            message,
        } = self;
        write!(f, "{line}:{column}: {code}: {message}")
    }
}

/// Finds what a script moved over from zsh has to change: constructs only zsh has, and
/// expansions without quotes, which zsh leaves whole and bash splits at blanks.
///
/// The constructs are looked for in the text, so a script that does not parse is checked for
/// them all the same; where it stops parsing is a finding too. The findings come in the
/// order of the source.
#[must_use]
pub fn lint(source: &str) -> Vec<Finding> {
    let mut found: Vec<(usize, &'static str, String)> = Vec::new();
    let parsed = crate::parse(source);
    // The bodies of here-documents are text, not commands. Where they are is known only
    // for a script that parses; only then is a quote followed over the end of a line too,
    // as an apostrophe in a body that is taken for a command would open one for good.
    let bodies: Vec<std::ops::Range<usize>> = parsed.as_ref().map_or_else(
        |_| Vec::new(),
        |script| {
            script
                .heredocs
                .iter()
                .map(|heredoc| heredoc.body.span.range())
                .collect()
        },
    );
    let mut start = 0;
    let mut quote = None;
    for line in source.split_inclusive('\n') {
        if !bodies.iter().any(|body| body.contains(&start)) {
            text_checks(line, start, &mut quote, &mut found);
        }
        if parsed.is_err() {
            quote = None;
        }
        start += line.len();
    }
    match parsed {
        Ok(script) => {
            let mut walker = Walker {
                source,
                found: &mut found,
            };
            walker.list(&script.items);
        }
        Err(error) => {
            let message = format!("bash does not read this: {error}");
            // At the end of the input, the last character that is no blank is the place.
            let last = source.trim_end().char_indices().next_back();
            let end = last.map_or(0, |(at, _)| at);
            found.push(((error.span().start as usize).min(end), "syntax", message));
        }
    }
    found.sort_by_key(|&(offset, code, _)| (offset, code));
    found.dedup_by_key(|(offset, code, _)| (*offset, *code));
    let located = found.into_iter().map(|(offset, code, message)| {
        let before = &source[..offset.min(source.len())];
        let line_start = before.rfind('\n').map_or(0, |at| at + 1);
        Finding {
            line: before.matches('\n').count() + 1,
            column: offset - line_start + 1,
            code,
            message,
        }
    });
    located.collect()
}

/// Commands that zsh has and this shell does not, with what does their work.
const ZSH_COMMANDS: &[(&str, &str)] = &[
    (
        "autoload",
        "functions are defined when their file is read; drop the line",
    ),
    ("compdef", "use complete or completer"),
    ("compinit", "completion needs no setup; drop the line"),
    ("emulate", "there is one mode, that of bash"),
    ("fc", "use history"),
    ("foreach", "use for name in words; do ...; done"),
    ("nocorrect", "nothing is corrected; drop the word"),
    ("noglob", "quote the patterns instead"),
    ("print", "use printf"),
    ("rehash", "use hash -r"),
    ("repeat", "use for ((i = 0; i < n; i++)); do ...; done"),
    ("unfunction", "use unset -f"),
    ("vared", "use read -e -i"),
    ("whence", "use type or command -v"),
    ("zcompile", "nothing is compiled; drop the line"),
    ("zmodload", "there are no modules; drop the line"),
    ("zparseopts", "use getopts"),
    ("zstyle", "completion is not set up with styles"),
];

/// Which quotes hide what is between them from a check.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Blank {
    /// Single quotes only: between double quotes, expansions still happen.
    Single,
    Both,
}

/// The line with what stands in quotes blanked out and a comment cut off, so that what is
/// found in it is syntax. The offsets stay those of the line.
fn masked(line: &str, blank: Blank, open: &mut Option<char>) -> String {
    /// What stands for the quote that opens with a dollar sign, where a backslash quotes.
    const ANSI_C: char = 'a';
    let mut out = String::with_capacity(line.len());
    let mut quote = *open;
    let mut previous = ' ';
    let mut escaped = false;
    for letter in line.chars() {
        let keep = match (quote, letter) {
            _ if escaped => {
                escaped = false;
                false
            }
            (None | Some('"' | ANSI_C), '\\') => {
                escaped = true;
                quote.is_none()
            }
            (None, '\'') if previous == '$' => {
                quote = Some(ANSI_C);
                true
            }
            (None, '\'' | '"') => {
                quote = Some(letter);
                true
            }
            (Some(ANSI_C), '\'') => {
                quote = None;
                true
            }
            (Some(open), close) if open == close => {
                quote = None;
                true
            }
            (None, '#') if previous.is_whitespace() => break,
            (None, _) => true,
            (Some('"'), _) => blank == Blank::Single,
            (Some(_), _) => false,
        };
        if keep {
            out.push(letter);
        } else {
            // As many bytes as the letter has, so that offsets stay.
            out.extend(std::iter::repeat_n(' ', letter.len_utf8()));
        }
        previous = letter;
    }
    *open = quote;
    out
}

/// The words of zsh's glob qualifiers that ask for kinds of files, as in `*(N-/)`.
fn is_glob_qualifier(inside: &str) -> bool {
    !inside.is_empty()
        && inside.len() <= 6
        && inside
            .chars()
            .all(|letter| "N/.@-^*DFLUGfdprwxsugoOnm0123456789".contains(letter))
        && inside.chars().any(|letter| "N/.@".contains(letter))
}

#[expect(clippy::too_many_lines, reason = "one block for each construct")]
fn text_checks(
    line: &str,
    start: usize,
    quote: &mut Option<char>,
    found: &mut Vec<(usize, &'static str, String)>,
) {
    if quote.is_none() && line.trim_start().starts_with('#') {
        return;
    }
    let raw_line = line;
    let expanded = masked(line, Blank::Single, &mut quote.clone());
    let syntax = masked(line, Blank::Both, quote);
    let line = expanded.as_str();
    let mut add = |at: usize, code: &'static str, message: &str| {
        found.push((start + at, code, message.to_owned()));
    };
    for (at, _) in line.match_indices("${(") {
        add(
            at,
            "zsh-flag",
            "parameter flags are zsh's; use read -ra, printf or a loop",
        );
    }
    for (at, _) in line.match_indices("$+").chain(line.match_indices("${+")) {
        add(
            at,
            "zsh-plus",
            "$+name is zsh's; use [[ -v name ]], or type name for a command",
        );
    }
    for pattern in ["&!", "&|"] {
        for (at, _) in syntax.match_indices(pattern) {
            // `&||` does not happen, and `|&|` neither; what is left is zsh's disown.
            add(at, "zsh-disown", "&! is zsh's; write: command & disown");
        }
    }
    for (at, _) in syntax.match_indices(">!") {
        add(at, "zsh-clobber", ">! is zsh's; write >|");
    }
    for name in ["path", "fpath", "cdpath", "manpath"] {
        for operator in ["=(", "+=("] {
            let pattern = format!("{name}{operator}");
            for (at, _) in syntax.match_indices(&pattern) {
                let boundary = syntax[..at].chars().next_back();
                if boundary.is_none_or(|letter| !letter.is_alphanumeric() && letter != '_') {
                    let message = "the lower-case arrays tied to PATH and its kin are zsh's; \
                                   use: path prepend dir ...";
                    add(at, "zsh-path", message);
                }
            }
        }
    }
    for (at, _) in syntax.match_indices(" =(") {
        add(
            at + 1,
            "zsh-equals",
            "=(command) is zsh's; use <(command) or a temporary file",
        );
    }
    // A parenthesis right after a word, holding only letters that qualify a glob.
    for (at, _) in syntax.match_indices('(') {
        let before = syntax[..at].chars().next_back().unwrap_or(' ');
        let Some(length) = syntax[at + 1..].find(')') else {
            continue;
        };
        if !before.is_whitespace()
            && !"$=+@!?*(|;&<>".contains(before)
            && is_glob_qualifier(&syntax[at + 1..at + 1 + length])
        {
            let message = "glob qualifiers are zsh's; test the names, as with [[ -d name ]]";
            add(at, "zsh-qualifier", message);
        }
    }
    // A subscript right after a name outside braces: bash takes the bracket for a pattern.
    for (at, _) in line.match_indices('$') {
        let name: String = line[at + 1..]
            .chars()
            .take_while(|letter| letter.is_alphanumeric() || *letter == '_')
            .collect();
        let after = line[at + 1 + name.len()..].chars().next();
        if !name.is_empty()
            && !name.starts_with(|first: char| first.is_ascii_digit())
            && after == Some('[')
        {
            add(
                at,
                "zsh-subscript",
                "a subscript needs braces: ${name[index]}",
            );
        }
    }
    // The modifiers of zsh, as in name:t between braces.
    for (at, _) in line.match_indices("${") {
        let rest = &line[at + 2..];
        // In bytes, as it is where the name ends in the line.
        let name: usize = rest
            .chars()
            .take_while(|letter| letter.is_alphanumeric() || *letter == '_')
            .map(char::len_utf8)
            .sum();
        let mut after = rest[name..].chars();
        if name > 0
            && after.next() == Some(':')
            && after
                .next()
                .is_some_and(|letter| "threaAlu".contains(letter))
            && after.next() == Some('}')
        {
            let message = "history modifiers on parameters are zsh's; \
                           use ${name##*/}, ${name%/*} or ${name%.*}";
            add(at, "zsh-modifier", message);
        }
    }
    if let Some(at) = syntax.find("**/") {
        add(
            at,
            "globstar",
            "**/ matches across directories only after: shopt -s globstar",
        );
    }
    // The word a command starts with.
    let mut at_start = true;
    let mut offset = 0;
    for word in
        syntax.split_inclusive(|letter: char| letter.is_whitespace() || ";|&(){}".contains(letter))
    {
        let name = word
            .trim_end_matches(|letter: char| letter.is_whitespace() || ";|&(){}".contains(letter));
        let ends_command = word.ends_with([';', '|', '&', '(', '{']);
        if at_start && !name.is_empty() {
            if let Some((_, instead)) = ZSH_COMMANDS.iter().find(|(command, _)| *command == name) {
                add(
                    offset,
                    "zsh-command",
                    &format!("{name} is zsh's; {instead}"),
                );
            }
            let rest = &syntax[offset + word.len()..];
            let rest = rest.trim_start();
            match name {
                "alias" if rest.starts_with("-g") || rest.starts_with("-s") => {
                    add(
                        offset,
                        "zsh-alias",
                        "global and suffix aliases are zsh's; use abbr -g",
                    );
                }
                "typeset" | "declare" | "local" if rest.starts_with("-U") => {
                    let message =
                        "-U is zsh's; path prepend and path dedup keep PATH free of repeats";
                    add(offset, "zsh-unique", message);
                }
                "echo" if !rest.starts_with("-e") && !rest.starts_with("-ne") => {
                    let raw = &raw_line[(offset + word.len()).min(raw_line.len())..];
                    let escape = ["\\e", "\\033", "\\n", "\\t", "\\x1b"];
                    if escape.iter().any(|escape| raw.contains(escape)) {
                        let message = "echo leaves backslash escapes alone; use printf or echo -e";
                        add(offset, "echo-escape", message);
                    }
                }
                _ => {}
            }
        }
        if !name.is_empty() {
            let keyword = [
                "then", "do", "else", "elif", "if", "while", "until", "!", "time",
            ];
            at_start = keyword.contains(&name);
        }
        if ends_command {
            at_start = true;
        }
        offset += word.len();
    }
    // A function on one line whose brace closes without a semicolon before it.
    let code = syntax.trim_end();
    if let Some(body) = code.strip_suffix('}')
        && let Some(open) = body.find("{ ")
        && (body[..open].contains("()") || body.trim_start().starts_with("function "))
        && !body.trim_end().ends_with([';', '{', '}'])
        && !body[open..].contains('$')
    {
        let message = "a command needs ; or a line break before the closing brace";
        add(code.len() - 1, "zsh-brace", message);
    }
}

/// Walks a tree for the expansions that bash splits and zsh does not.
struct Walker<'a> {
    source: &'a str,
    found: &'a mut Vec<(usize, &'static str, String)>,
}

impl Walker<'_> {
    fn list(&mut self, list: &List) {
        for item in list {
            self.and_or(&item.list);
        }
    }

    fn and_or(&mut self, list: &AndOrList) {
        self.pipeline(&list.first);
        for (_, pipeline) in &list.rest {
            self.pipeline(pipeline);
        }
    }

    fn pipeline(&mut self, pipeline: &Pipeline) {
        self.command(&pipeline.first);
        for (_, command) in &pipeline.rest {
            self.command(command);
        }
    }

    fn command(&mut self, command: &Command) {
        for redirect in &command.redirects {
            if let RedirectTarget::Word(word) = &redirect.target {
                // The text of a here-string is not split.
                if redirect.op == RedirectOp::HereString {
                    self.inside(&word.parts);
                } else {
                    self.split(word);
                }
            }
        }
        match &command.kind {
            CommandKind::Simple(simple) => {
                for assignment in &simple.assignments {
                    self.assignment(assignment);
                }
                for arg in &simple.args {
                    match arg {
                        Arg::Word(word) => self.split(word),
                        Arg::Assignment(assignment) => self.assignment(assignment),
                    }
                }
            }
            CommandKind::BraceGroup(list) | CommandKind::Subshell(list) => self.list(list),
            CommandKind::If(command) => {
                for branch in &command.branches {
                    self.list(&branch.condition);
                    self.list(&branch.body);
                }
                if let Some(body) = &command.else_body {
                    self.list(body);
                }
            }
            CommandKind::While(command) | CommandKind::Until(command) => {
                self.list(&command.condition);
                self.list(&command.body);
            }
            CommandKind::For(command) | CommandKind::Select(command) => {
                for word in command.words.iter().flatten() {
                    self.split(word);
                }
                self.list(&command.body);
            }
            CommandKind::ArithFor(command) => self.list(&command.body),
            CommandKind::Case(command) => {
                self.inside(&command.subject.parts);
                for arm in &command.arms {
                    self.list(&arm.body);
                }
            }
            CommandKind::Cond(expression) => self.cond(expression),
            CommandKind::Arith(_) => {}
            CommandKind::Function(function) => self.command(&function.body),
            CommandKind::Coproc(coprocess) => self.command(&coprocess.body),
        }
    }

    fn cond(&mut self, expression: &CondExpr) {
        match expression {
            CondExpr::Or(left, right) | CondExpr::And(left, right) => {
                self.cond(left);
                self.cond(right);
            }
            CondExpr::Not(inner) | CondExpr::Group(inner) => self.cond(inner),
            CondExpr::Unary(_, word) | CondExpr::Word(word) => self.inside(&word.parts),
            CondExpr::Binary(left, operator, right) => {
                self.inside(&left.parts);
                self.inside(&right.parts);
                let quoted = |part: &WordPart| {
                    let is_quoted = matches!(
                        part.kind,
                        WordPartKind::SingleQuoted | WordPartKind::DoubleQuoted(_)
                    );
                    is_quoted
                        && part
                            .span
                            .text(self.source)
                            .contains(['^', '$', '(', '|', '*', '+', '['])
                };
                if operator.text(self.source) == "=~" && right.parts.iter().any(quoted) {
                    let message =
                        "a quoted pattern after =~ is matched as plain text; drop the quotes";
                    self.found.push((
                        right.span.start as usize,
                        "regex-quoted",
                        message.to_owned(),
                    ));
                }
            }
        }
    }

    fn assignment(&mut self, assignment: &Assignment) {
        match &assignment.value {
            // The value of a plain assignment is not split.
            AssignValue::Scalar(word) => self.inside(&word.parts),
            AssignValue::Array(elements) => {
                for element in elements {
                    self.split(&element.value);
                }
            }
        }
    }

    /// Looks at a word that is split after expansion.
    fn split(&mut self, word: &Word) {
        for part in &word.parts {
            let WordPartKind::Param(param) = &part.kind else {
                continue;
            };
            let name = param.name.text(self.source);
            // Numbers, and what says itself how it is to be split.
            let whole = matches!(name, "?" | "#" | "$" | "!" | "-")
                || matches!(param.op, Some(ParamOp::Length | ParamOp::Test { .. }));
            if whole {
                continue;
            }
            let text = part.span.text(self.source);
            let list = matches!(name, "@" | "*")
                || matches!(param.subscript, Some(Subscript::At | Subscript::Star));
            let message = if list {
                format!("{text} without quotes is split again at blanks; write \"{text}\"")
            } else {
                format!("{text} is split at blanks and globbed, unlike in zsh; write \"{text}\"")
            };
            self.found
                .push((part.span.start as usize, "unquoted", message));
        }
        self.inside(&word.parts);
    }

    /// Looks at the commands inside the substitutions of a word.
    fn inside(&mut self, parts: &[WordPart]) {
        for part in parts {
            match &part.kind {
                WordPartKind::DoubleQuoted(parts) | WordPartKind::Locale(parts) => {
                    self.inside(parts);
                }
                WordPartKind::CommandSubst(list) | WordPartKind::ProcessSubst(_, list) => {
                    self.list(list);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::lint;

    fn codes(source: &str) -> Vec<(usize, &'static str)> {
        let found = lint(source);
        found
            .iter()
            .map(|finding| (finding.line, finding.code))
            .collect()
    }

    #[test]
    fn a_script_for_bash_has_no_findings() {
        let source = "f() { local x=$1; echo \"$x\" \"$@\"; }\nfor f in *.txt; do cat \"$f\"; done\n\
                      x=$y; case $x in a) ;; esac; [[ $x == $y ]]; echo $? $# ${#x} ${x:+\"$x\"}\n\
                      echo 'print $var ${(z)x}' # print $var\ncat <<< $x; a=(1 2); echo \"${a[@]}\"\n";
        assert_eq!(codes(source), []);
    }

    #[test]
    fn expansions_without_quotes_are_found_where_bash_splits_them() {
        assert_eq!(codes("rake $task\n"), [(1, "unquoted")]);
        assert_eq!(codes("for x in $list; do :; done\n"), [(1, "unquoted")]);
        assert_eq!(
            codes("a=($x)\ncat > $file\n"),
            [(1, "unquoted"), (2, "unquoted")]
        );
        assert_eq!(codes("echo $(basename $path)\n"), [(1, "unquoted")]);
        assert_eq!(
            codes("run $@ ${a[@]}\n"),
            [(1, "unquoted"), (1, "unquoted")]
        );
        let found = lint("  curl -d ${json}\n");
        assert_eq!(found[0].column, 11);
        assert_eq!(
            found[0].to_string(),
            "1:11: unquoted: ${json} is split at blanks and globbed, unlike in zsh; write \"${json}\""
        );
    }

    #[test]
    fn what_only_zsh_has_is_found() {
        assert_eq!(codes("words=(${(z)line})\n"), [(1, "zsh-flag")]);
        assert_eq!(
            codes("path=(~/bin(N-/) $path)\n"),
            [(1, "zsh-path"), (1, "syntax"), (1, "zsh-qualifier")]
        );
        assert_eq!(codes("sleep 100 &!\n"), [(1, "zsh-disown"), (1, "syntax")]);
        assert_eq!(
            codes("print -r -- hello\nautoload -Uz zmv; zstyle x y z\n"),
            [(1, "zsh-command"), (2, "zsh-command"), (2, "zsh-command")]
        );
        assert_eq!(
            codes("alias -g G='| grep'\ntypeset -U path PATH\n"),
            [(1, "zsh-alias"), (2, "zsh-unique")]
        );
        assert_eq!(codes("(( $+commands[rbenv] )) && :\n"), [(1, "zsh-plus")]);
        assert_eq!(
            codes("echo \"${file:t}\" \"${file:h}\"\n"),
            [(1, "zsh-modifier"), (1, "zsh-modifier")]
        );
        assert_eq!(codes("echo \"$fpath[1]\"\n"), [(1, "zsh-subscript")]);
        assert_eq!(codes("alias reset='echo \"\\ec\"'\n"), []);
        assert_eq!(codes("echo \"\\e[0m\"\n"), [(1, "echo-escape")]);
        assert_eq!(
            codes("[[ $line =~ \"^(rm|ls)\" ]]\n"),
            [(1, "regex-quoted")]
        );
        assert_eq!(codes("ls **/*.rs\n"), [(1, "globstar")]);
    }

    #[test]
    fn text_that_is_no_command_is_left_alone() {
        let heredoc = "cat <<EOF\nprint this $+x ${(z)y} path=(a) don't\nEOF\nprint that\n";
        assert_eq!(codes(heredoc), [(4, "zsh-command")]);
        let quoted = "awk '\n{ print $1 }\n' file\necho $'it\\'s' \"a\nprint b\"\nprint c\n";
        assert_eq!(codes(quoted), [(6, "zsh-command")]);
    }

    #[test]
    fn letters_of_more_than_one_byte_are_no_trouble() {
        let named = "echo ${日本}\necho \"${変数:t}\"\n";
        assert_eq!(codes(named), [(2, "zsh-modifier")]);
        assert_eq!(codes("if true; then echo あ"), [(1, "syntax")]);
        assert!(codes(" =(#あ").contains(&(1, "syntax")));
        let mixed = "print 「${(z)名前}」 $名前[1] &!\n";
        assert!(
            codes(mixed).contains(&(1, "zsh-flag")),
            "{:?}",
            codes(mixed)
        );
    }

    #[test]
    fn a_script_that_bash_cannot_read_is_checked_as_far_as_the_text_goes() {
        let found = codes("_autols () { eza --icons }\nprint done\n");
        assert_eq!(found, [(1, "zsh-brace"), (2, "zsh-command"), (2, "syntax")]);
    }
}
