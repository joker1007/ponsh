//! Makes up shell scripts, and cuts one down while it still shows what it was picked for.
//!
//! A script is a tree. Every node is a piece of shell text from a fixed table, with holes for
//! the nodes below it, so nothing but what the tables hold is ever run: no command that
//! reaches out of the directory it is started in, no function that calls itself, and loops
//! that count. What still gets out of hand meets the limits that the runner sets.

use std::fmt::Write as _;

/// How many constructs a made-up script may put inside each other.
const DEPTH: u32 = 4;

/// A source of numbers that are the same for the same seed (the `SplitMix64` generator).
#[derive(Debug, Clone)]
pub struct Random(u64);

impl Random {
    /// Starts the sequence of `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Random(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A number below `end`, which must not be zero.
    pub(crate) fn below(&mut self, end: usize) -> usize {
        let end = u64::try_from(end).expect("a length fits in 64 bits");
        usize::try_from(self.next() % end).expect("it is below a length")
    }

    pub(crate) fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// What can stand in a hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Commands on lines of their own.
    List,
    /// A list, written as one word in single quotes.
    Quoted,
    Command,
    /// A command that is neither compound nor a list, as `command` and assignments need it.
    Simple,
    Word,
    Redirect,
    Number,
    /// What an expansion matches against. It has no side effects, as whether it is looked
    /// at when there is nothing to match is each shell's own affair.
    Pattern,
}

/// What starts a hole in a text; the letter after it tells the kind.
const HOLE: char = '§';

impl Kind {
    fn of_letter(letter: char) -> Kind {
        match letter {
            'l' => Kind::List,
            'q' => Kind::Quoted,
            'c' => Kind::Command,
            's' => Kind::Simple,
            'w' => Kind::Word,
            'r' => Kind::Redirect,
            'n' => Kind::Number,
            'p' => Kind::Pattern,
            _ => panic!("no kind of hole has the letter {letter:?}"),
        }
    }

    /// Whether commands stand there.
    fn is_commands(self) -> bool {
        matches!(
            self,
            Kind::List | Kind::Quoted | Kind::Command | Kind::Simple
        )
    }

    /// The texts without holes, the plainest first.
    fn leaves(self) -> &'static [&'static str] {
        match self {
            Kind::List | Kind::Quoted | Kind::Command | Kind::Simple => COMMANDS,
            Kind::Word => WORDS,
            Kind::Redirect => REDIRECTS,
            Kind::Number => NUMBERS,
            Kind::Pattern => PATTERNS,
        }
    }

    /// The texts with holes.
    fn branches(self) -> &'static [&'static str] {
        match self {
            Kind::List | Kind::Quoted | Kind::Command => COMPOUNDS,
            Kind::Simple => SIMPLE,
            Kind::Word => EXPANSIONS,
            Kind::Redirect => &["<<< §w"],
            Kind::Number => &[
                "(§n)+(§n)",
                "§n?§n:§n",
                "§n&&§n",
                "§n,§n",
                "(x=§n)",
                "a[§n]",
            ],
            Kind::Pattern => &[],
        }
    }
}

const COMMANDS: &[&str] = &[
    ":",
    "true",
    "false",
    "echo a",
    "echo \"$?\"",
    "echo \"[$x]\"",
    "nosuch",
    "./nosuch",
    "./d",
    "./one",
    "exec nosuch",
    "exec ./one",
    "exec",
    "return",
    "return 3",
    "return x",
    "exit",
    "exit 4",
    "break",
    "continue",
    "break 2",
    "continue 2",
    "shift",
    "shift 9",
    "set -e",
    "set +e",
    "set -u",
    "set -f",
    "set -E",
    "set -T",
    "set -o pipefail",
    "shopt -s execfail",
    "shopt -s lastpipe",
    "shopt -s inherit_errexit",
    "shopt -s extglob",
    "shopt -s nullglob",
    "shopt -s failglob",
    "shopt -s dotglob",
    "unset x",
    "unset a",
    "unset 'a[0]'",
    "x=",
    "x+=b",
    "x=1,2",
    "IFS=,",
    "IFS=",
    "unset IFS",
    "a=(1 2 3)",
    "a+=(4)",
    "a[5]=z",
    "a[-1]=y",
    "a=()",
    "local x",
    "local y=1 x",
    "local -a a",
    "local -",
    "declare -i x",
    "declare -a a",
    "declare -u x",
    "declare -n y=x",
    "declare -g x=g",
    "export x",
    "readonly x",
    "x=v true",
    "wait",
    "trap - EXIT",
    "trap",
    "trap '' USR1",
    "((u++ < 3)) && kill -s USR1 $BASHPID",
    "cd d",
    "cd nosuch",
    "cd ''",
    "read x",
    "read -r x y",
    "read -a a",
    "read -n 1 x",
    "read -d 2 x",
    "cat",
    "cat one",
    "eval",
    "command",
    "command -v echo",
    "command -v nosuch",
    "type -t cat x",
    "let x=1",
    "let 0",
    "echo $((1/0))",
    "let 1/0",
    "echo \"${a[1/0]}\"",
    "let x++",
    "[ ]",
    "[ x = ]",
    "exec 3>&-",
    "exec 4>&3",
    "getopts ab: x -a -b",
    "set -- p q",
    "set --",
    "echo \"$#\"",
    "{ false | true; echo \"${PIPESTATUS[*]}\"; }",
    "echo \"${FUNCNAME[*]}\"",
    "echo \"$-\"",
    "echo \"$BASH_SUBSHELL\"",
    "mapfile -t a < one",
    "pwd > /dev/null",
    "test -t 0",
    "printf",
    "printf '%d\\n' x",
    "printf '%s-%s\\n' 1 2 3",
    "printf -v x '%03d' 7",
    ". ./nosuch",
    ". ./one",
    "\"\"",
    "$z",
    "umask 077",
    "times > /dev/null",
    "ulimit -n > /dev/null",
];

const SIMPLE: &[&str] = &[
    "echo §w",
    "{ printf '<%s>' §w §w; echo; }",
    "x=§w",
    "x=§w y=§w",
    "x=§w §s",
    "x=§w eval §q",
    "a=(§w §w)",
    "a[§n]=§w",
    "set -- §w §w",
    "readonly x=§w",
    "export x=§w",
    "declare x=§w",
    "local x=§w",
    "eval §q",
    "eval §w",
    "command §s",
    "builtin §s",
    "§s §r",
    "echo §w §r",
    "let §w",
    "exec §r",
    "read x §r",
    "return $((§n))",
    "[ §w = §w ]",
    "[ -n §w ]",
    "test §w",
    ". ./one §w",
    "trap §q EXIT",
    "trap §q ERR",
    "trap §q DEBUG",
    "trap §q RETURN",
    "trap §q USR1",
    "\"$BASH\" -c §q",
    "\"$BASH\" -c §q n §w",
    "\"$BASH\" -ec §q",
    "\"$BASH\" --norc -ic §q",
    "case §w in §w) echo m;; *) echo n;; esac",
];

/// Stands for a simple command among the compound ones.
const JUST_SIMPLE: &str = "§s";

const COMPOUNDS: &[&str] = &[
    "§s",
    "§s",
    "§s",
    "§s",
    "§s",
    "{ §l\n}",
    "( §l\n)",
    "{ §l\n} §r",
    "( §l\n) §r",
    "if §c; then\n§l\nelse\n§l\nfi",
    "§c && §c",
    "§c || §c",
    "! §c",
    "§c | cat",
    "{ §c | cat; echo \"${PIPESTATUS[*]}\"; }",
    "echo 1 2 | {\n§l\n}",
    "echo 1 2 | §c",
    "for i in 1 2; do\n§l\ndone",
    "for i in §w §w; do\n§l\ndone",
    "while ((n++ < 2)); do\n§l\ndone",
    "until ((m++ > 1)); do\n§l\ndone §r",
    "for ((j = 0; j < 2 && t++ < 9; j++)); do\n§l\ndone",
    "while ((k++ < 2)) && {\n§l\n}; do\n§l\ndone",
    "case §w in §w)\n§l\n;;& *)\n§l\n;; esac",
    "{ f() {\n§l\n}; f; }",
    "{ f() {\n§l\n}; f §w §w; }",
    "{ f() ( §l\n); f; }",
    "{ f() {\n§l\n} §r; f; }",
    "{ f() { local x=§w\n§l\n}; f; }",
    "{ printf '%s\\n' §q > t; . ./t; }",
    "{ printf '%s\\n' §q > t; . ./t §w; }",
    "{ { §l\n} & wait $!; }",
    "x=$( §l\n)",
    "echo \"$( §l\n)\"",
    "local x=$( §l\n)",
    "cat <( §l\n)",
    "((§n))",
    "echo $((§n))",
    "[[ §w == §p ]]",
    "[[ §w =~ §p ]]",
    "[[ -n §w && \"$x\" < b ]]",
    "{ cat <<E\n§w\nE\n}",
    "{ cat <<'E'\n§w\nE\n}",
];

const WORDS: &[&str] = &[
    "a",
    "${x:$#}",
    "${@:$#}",
    "b",
    "1",
    "''",
    "$x",
    "\"$x\"",
    "$y",
    "$i",
    "$#",
    "$1",
    "\"$1\"",
    "$*",
    "\"$*\"",
    "$@",
    "\"$@\"",
    "\"${@:2}\"",
    "${@: -1}",
    "${a[1]}",
    "\"${a[@]}\"",
    "\"${a[*]}\"",
    "${#a[@]}",
    "${!a[@]}",
    "\"${a[@]:1}\"",
    "${#x}",
    "${x^}",
    "${x,,}",
    "${x:1}",
    "${x: -1}",
    "\"${x:0:1}\"",
    "${x?}",
    "${x:?}",
    "${x@Q}",
    "${a[@]@Q}",
    "${x@a}",
    "${!x}",
    "{a,b}c",
    "{1..3}",
    "*",
    "o*",
    "?ne",
    "[a-z]*",
    "nosuch*",
    "$?",
    "\"a b\"",
    "' a  b '",
    "$'a\\tb'",
    "\\*",
    "-n",
    "-1",
    "x",
    "x=1",
    "\"\"\"\"",
    "a$*b",
    "\"a$@b\"",
    "1:2",
    "--",
];

const EXPANSIONS: &[&str] = &[
    "${x:-§w}",
    "\"${x-§w}\"",
    "${x:=§w}",
    "${x+§w}",
    "\"${x:+§w}\"",
    "${x:?§w}",
    "${x#§p}",
    "\"${x%%§p}\"",
    "${x/a/-}${x/§p}",
    "\"${x//§p/-}\"",
    "${1:-§w}",
    "\"${a[@]/§p/-}\"",
    "${a[§n]}",
    "${a[§n]:-§w}",
    "$((§n))",
    "$( §l\n)",
    "\"$( §l\n)\"",
    "§w§w",
    "\"$(echo §w)\"",
    "$(echo §w)",
    "x§w",
    "{§w,b}",
];

const REDIRECTS: &[&str] = &[
    "> out",
    ">> out",
    "< one",
    "< nosuch",
    "> d",
    "2> /dev/null",
    ">&3",
    "3> f3",
    "3>&-",
    ">&-",
    "<&-",
    "> nosuch/x",
    "> $z",
    "{v}> f4",
    "{v}>&-",
    "4< one",
    "<&4",
    "3> f3 >&3",
    "<> out",
    ">| out",
    "> out < nosuch",
];

const NUMBERS: &[&str] = &[
    "1", "0", "x", "x+1", "(x=2)", "x++", "2**3", "1<<2", "a[1]", "(a[1]=5)", "$#", "!x", "7%3",
    "z", "(x+=1)",
];

const PATTERNS: &[&str] = &[
    "a", "*", "?", "[ab]", "b*", "1", "$x", "\"$x\"", "\"*\"", "'a'", "nosuch",
];

/// How many smaller scripts are tried before the smallest so far has to do.
pub const MAX_TRIES: usize = 3000;

/// What every script starts with, so that there is something to read and to go to.
const BEFORE: &[&str] = &["printf '1 2\\n3\\n' > one", "mkdir d"];

/// What every script ends with: it shows the state that the rest left behind.
const AFTER: &[&str] = &[
    "echo \"end $? $#\"",
    "echo \"$-\"",
    "echo \"${x-unset} ${y-unset} ${a[*]-unset} ${1-unset}\"",
    "declare -p x 2> /dev/null",
    "declare -p a 2> /dev/null",
    "trap",
    "echo \"${PWD##*/}\" > where",
    "{ echo open >&3; } 2> /dev/null",
    "{ echo open >&4; } 2> /dev/null",
];

/// A piece of a script: a text and what is in its holes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Node {
    text: &'static str,
    children: Vec<Child>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Child {
    kind: Kind,
    /// Exactly one, unless the kind is a list.
    nodes: Vec<Node>,
}

impl Child {
    fn random(random: &mut Random, kind: Kind, depth: u32) -> Child {
        let count = match kind {
            Kind::List | Kind::Quoted => 1 + random.below(3),
            _ => 1,
        };
        Child {
            kind,
            nodes: (0..count)
                .map(|_| Node::random(random, kind, depth))
                .collect(),
        }
    }

    fn write(&self, script: &mut String) {
        match self.kind {
            Kind::List => write_lines(&self.nodes, script),
            Kind::Quoted => {
                let mut text = String::new();
                write_lines(&self.nodes, &mut text);
                let quoted = text.replace('\'', "'\\''");
                write!(script, "'{quoted}'").expect("writing to a string does not fail");
            }
            _ => self.nodes.iter().for_each(|node| node.write(script)),
        }
    }

    /// Smaller children to try in the place of this one.
    fn smaller(&self) -> Vec<Child> {
        let with = |nodes| Child {
            kind: self.kind,
            nodes,
        };
        let mut found = Vec::new();
        if matches!(self.kind, Kind::List | Kind::Quoted) {
            found.extend(smaller_lists(&self.nodes).into_iter().map(with));
            return found;
        }
        for (at, node) in self.nodes.iter().enumerate() {
            for smaller in node.smaller(self.kind) {
                let mut nodes = self.nodes.clone();
                nodes[at] = smaller;
                found.push(with(nodes));
            }
        }
        found
    }
}

impl Node {
    fn leaf(text: &'static str) -> Node {
        Node {
            text,
            children: Vec::new(),
        }
    }

    fn random(random: &mut Random, kind: Kind, depth: u32) -> Node {
        if depth == 0 || kind.branches().is_empty() || random.below(5) < 2 {
            return Node::leaf(random.pick(kind.leaves()));
        }
        let text = random.pick(kind.branches());
        if text == JUST_SIMPLE {
            return Node::random(random, Kind::Simple, depth);
        }
        let children = holes(text)
            .map(|kind| Child::random(random, kind, depth - 1))
            .collect();
        Node { text, children }
    }

    fn write(&self, script: &mut String) {
        let mut children = self.children.iter();
        let mut parts = self.text.split(HOLE);
        script.push_str(parts.next().unwrap_or_default());
        for part in parts {
            if let Some(child) = children.next() {
                child.write(script);
            }
            // The letter of the hole is not part of the text.
            let mut rest = part.chars();
            rest.next();
            script.push_str(rest.as_str());
        }
    }

    /// Whether this can stand where only a simple command can.
    fn is_simple(&self) -> bool {
        COMMANDS.contains(&self.text) || SIMPLE.contains(&self.text)
    }

    /// Smaller nodes that can stand where one of `kind` does.
    fn smaller(&self, kind: Kind) -> Vec<Node> {
        let mut found = Vec::new();
        let plainest = Node::leaf(kind.leaves()[0]);
        if *self != plainest {
            found.push(plainest);
        }
        for child in &self.children {
            let nodes = child.nodes.iter();
            match kind {
                Kind::Command if child.kind.is_commands() => found.extend(nodes.cloned()),
                Kind::Simple if child.kind.is_commands() => {
                    found.extend(nodes.filter(|node| node.is_simple()).cloned());
                }
                _ if child.kind == kind => found.extend(nodes.cloned()),
                _ => {}
            }
        }
        for (at, child) in self.children.iter().enumerate() {
            for smaller in child.smaller() {
                let mut node = self.clone();
                node.children[at] = smaller;
                found.push(node);
            }
        }
        found
    }

    /// The commands of every list below this node, each of which can take its place in a
    /// list, the outer ones first.
    fn inner_commands(&self) -> Vec<&[Node]> {
        let mut found = Vec::new();
        for child in &self.children {
            if child.kind.is_commands() {
                found.push(child.nodes.as_slice());
            }
        }
        let below = self.children.iter().flat_map(|child| &child.nodes);
        found.extend(below.flat_map(Node::inner_commands));
        found
    }
}

fn write_lines(nodes: &[Node], script: &mut String) {
    for (at, node) in nodes.iter().enumerate() {
        if at > 0 {
            script.push('\n');
        }
        node.write(script);
    }
}

/// Smaller lists to try in the place of `nodes`, those that leave out most first.
fn smaller_lists(nodes: &[Node]) -> Vec<Vec<Node>> {
    let mut found = Vec::new();
    let mut size = nodes.len() / 2;
    while size > 0 {
        for start in (0..nodes.len()).step_by(size) {
            let end = (start + size).min(nodes.len());
            found.push([&nodes[..start], &nodes[end..]].concat());
        }
        size /= 2;
    }
    for (at, node) in nodes.iter().enumerate() {
        for inner in node.inner_commands() {
            found.push([&nodes[..at], inner, &nodes[at + 1..]].concat());
        }
        for smaller in node.smaller(Kind::Command) {
            let mut nodes = nodes.to_vec();
            nodes[at] = smaller;
            found.push(nodes);
        }
    }
    found
}

/// The kinds of the holes in `text`.
fn holes(text: &str) -> impl Iterator<Item = Kind> {
    let after = text.split(HOLE).skip(1);
    after.filter_map(|part| part.chars().next().map(Kind::of_letter))
}

/// A made-up script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    commands: Vec<Node>,
}

impl Script {
    /// Makes up the script of `seed`.
    #[must_use]
    pub fn random(seed: u64) -> Script {
        let mut random = Random::new(seed);
        let mut commands: Vec<Node> = BEFORE.iter().copied().map(Node::leaf).collect();
        for _ in 0..=random.below(4) {
            commands.push(Node::random(&mut random, Kind::Command, DEPTH));
        }
        commands.extend(AFTER.iter().copied().map(Node::leaf));
        Script { commands }
    }

    /// The text of the script.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        write_lines(&self.commands, &mut text);
        text
    }

    /// Cuts the script down as long as `shows` holds for the text of what is left.
    ///
    /// No single step makes the result smaller, neither to leave out one more piece nor to
    /// put a piece in the place of what it is a part of, unless that took more than
    /// [`MAX_TRIES`] tries.
    #[must_use]
    pub fn shrink(self, mut shows: impl FnMut(&str) -> bool) -> Script {
        let mut best = self;
        let mut tries = 0;
        loop {
            let smaller = smaller_lists(&best.commands)
                .into_iter()
                .map(|commands| Script { commands });
            let length = best.text().len();
            // Only what is shorter counts, so that this comes to an end.
            let next = smaller
                .map(|script| (script.text(), script))
                .filter(|(text, _)| text.len() < length)
                .take_while(|_| {
                    tries += 1;
                    tries <= MAX_TRIES
                })
                .find(|(text, _)| shows(text));
            match next {
                Some((_, script)) => best = script,
                None => return best,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 7] = [
        Kind::List,
        Kind::Quoted,
        Kind::Command,
        Kind::Simple,
        Kind::Word,
        Kind::Redirect,
        Kind::Number,
    ];

    #[test]
    fn leaves_have_no_holes_and_branches_have_some() {
        for kind in KINDS {
            for text in kind.leaves() {
                assert_eq!(holes(text).count(), 0, "{text}");
            }
            for text in kind.branches() {
                assert_ne!(holes(text).count(), 0, "{text}");
            }
        }
    }

    #[test]
    fn a_seed_always_gives_the_same_script() {
        for seed in 0..100 {
            assert_eq!(Script::random(seed), Script::random(seed));
        }
        assert_ne!(Script::random(1).text(), Script::random(2).text());
    }

    #[test]
    fn every_hole_is_filled() {
        for seed in 0..1000 {
            let text = Script::random(seed).text();
            assert!(!text.contains(HOLE), "{text}");
        }
    }

    #[test]
    fn what_is_left_after_shrinking_is_what_matters() {
        let shows = |text: &str| text.contains("set -u");
        let mut found = 0;
        for seed in 0..300 {
            let script = Script::random(seed);
            if shows(&script.text()) {
                found += 1;
                assert_eq!(script.shrink(shows).text(), "set -u");
            }
        }
        assert!(found > 0, "no script had the command");
    }
}
