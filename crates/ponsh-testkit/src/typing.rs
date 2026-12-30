//! Makes up what somebody types at a shell, and cuts it down while it still shows what it was
//! picked for.
//!
//! Everything that is run comes from a fixed table, and none of it reaches out of the
//! directory the shell is started in. A line that was edited at random is therefore never
//! run: it could have become anything. The commands of the tables that no shell has
//! (`hold`, `feed`, `endjob` and others) are set up by [`terminal`](crate::terminal).

use std::fmt::{self, Write as _};
use std::time::Duration;

use crate::script::Random;

/// How many steps a session has at most.
const MOST_STEPS: usize = 14;

/// How many keys are pressed in a row at most.
const MOST_KEYS: usize = 12;

/// How often [`Typing::shrink`] tries something smaller.
const MAX_TRIES: usize = 400;

/// The key that interrupts.
pub(crate) const INTERRUPT: &str = "\x03";

/// How a program in the foreground is made to give the terminal back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Control-C.
    Interrupt,
    /// Control-Z.
    Stop,
    /// Control-D, for what reads the terminal.
    EndOfInput,
}

impl End {
    pub(crate) fn key(self) -> &'static str {
        match self {
            End::Interrupt => INTERRUPT,
            End::Stop => "\x1a",
            End::EndOfInput => "\x04",
        }
    }
}

/// One thing the hands do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// A key, or text that is typed or pasted in one go.
    Keys(&'static str),
    /// The window gets this many rows and columns.
    Resize(u16, u16),
    /// Nothing for this many microseconds.
    Pause(u16),
    /// Nothing until the shell has answered what came before.
    Look,
}

/// Something done at the prompt, after which there is a prompt again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Lines that come to an end by themselves, typed without waiting for one another.
    Lines(Vec<&'static str>),
    /// A line that goes on until it is ended. It says when it has begun.
    Held(&'static str, Vec<Press>, End),
    /// A line that brings a job to the foreground, if there is one, which is then ended.
    Resume(&'static str, Vec<Press>, End),
    /// Keys that edit a line, which is then abandoned.
    Edit(Vec<Press>),
    /// Keys that bring back a line that was run before, which is run again.
    Recall(Vec<Press>),
    /// The start of a command that has more lines, which is then abandoned.
    Open(&'static str),
    /// A line, and keys that send signals right after it.
    Hurried(&'static str, Vec<Press>),
    /// Keys that send signals, on an empty line.
    Signals(Vec<Press>),
}

/// The lines of [`Step::Lines`]. The first is the plainest.
const LINES: &[&str] = &[
    "true",
    "false",
    "",
    "echo one",
    "echo -n partial",
    "nosuch",
    "exec nosuch",
    "exec ./plain",
    "exec ./many",
    "exec > /nosuch/file",
    "./plain",
    "jobs",
    "jobs -l",
    "bg",
    "bg %1",
    "bg %-",
    "bg %nosuch",
    "endjob",
    "hold &",
    "hold > /dev/null 2>&1 &",
    "feed &",
    "true &",
    "(exit 3) &",
    "sleep 0.01 &",
    "hold | cat &",
    "true & false & hold &",
    "{ hold; echo after; } &",
    "echo a | cat",
    "yes | head -n 1",
    "true | false | true",
    "echo $(echo b)",
    "trap 'echo got' INT; trap - INT",
    "set -b; set +b",
    "true & wait $!",
    "exec 5< ~/plain 5<&-",
    "read x < <(echo a)",
    "x=$(true &)",
    "cat <<E\rtext\rE",
    "for x in 1 2; do\recho $x\rdone",
    "history | tail -n 3",
    "fc -l",
    "cd many",
    "cd",
    "f() { echo f; }; f",
    "echo a )",
    "cat <(echo sub)",
    "echo a > made; cat made",
    "echo > /nosuch/file",
    "read x < ~/plain",
    "time true",
    "(exit 4)",
    "echo ${nosuch?no}",
    "sh -c 'kill -INT $$'",
    "sh -c 'kill -TERM $$'",
    "sh -c 'kill -STOP $$'",
    "sh -c 'stty -echo; kill -KILL $$'",
];

const ALWAYS: &[End] = &[End::Interrupt];
const JOB: &[End] = &[End::Interrupt, End::Stop];
const READER: &[End] = &[End::Interrupt, End::EndOfInput];

/// The lines of [`Step::Held`], and what ends each. The first is the plainest.
const HELD: &[(&str, &[End])] = &[
    ("hold", JOB),
    ("feed", &[End::Interrupt, End::Stop, End::EndOfInput]),
    ("hold | cat", JOB),
    ("true | hold", JOB),
    ("cat | hold", JOB),
    ("(hold)", JOB),
    ("(hold; hold)", ALWAYS),
    ("(hold | cat)", JOB),
    ("{ hold; }", JOB),
    ("hold && true", JOB),
    ("hold; echo after", ALWAYS),
    ("! hold", JOB),
    ("time hold", JOB),
    ("eval hold", JOB),
    ("command hold", JOB),
    ("exec 2>&1; hold", JOB),
    ("hold > /dev/null 2>&1", JOB),
    ("x=1 hold < ~/plain", JOB),
    (". ~/held", ALWAYS),
    ("g() { hold; }; g", JOB),
    ("sh -c 'stty -echo -icanon; exec hold'", JOB),
    ("env hold", JOB),
    ("time (hold)", JOB),
    ("( (hold) )", JOB),
    ("if hold; then :; fi", JOB),
    ("hold <<< x", JOB),
    ("hold <<E\rtext\rE", JOB),
    ("hold & fg", ALWAYS),
    ("hold & hold > /dev/null 2>&1 & fg %-", ALWAYS),
    ("hold & wait -n", ALWAYS),
    ("(trap 'exit 3' INT; hold)", ALWAYS),
    ("[[ -n $(hold) ]]", ALWAYS),
    ("case $(hold) in a) ;; esac", ALWAYS),
    ("x=(a $(hold))", ALWAYS),
    ("read x < <(hold)", ALWAYS),
    ("cat <<< $(hold)", ALWAYS),
    ("hold | while read x; do :; done", JOB),
    ("{ hold; } | cat", JOB),
    ("x=$(hold)", ALWAYS),
    ("echo $(hold | cat)", ALWAYS),
    ("echo $(hold) | cat", ALWAYS),
    ("while :; do hold; done", ALWAYS),
    ("for x in 1 2 3; do hold; done", ALWAYS),
    ("until hold; do :; done | cat", ALWAYS),
    ("hold & wait", ALWAYS),
    ("hold & wait $!", ALWAYS),
    ("printf '\\133up]'; while :; do :; done", ALWAYS),
    ("printf '\\133up]\\n'; read x", READER),
    ("printf '\\133up]\\n'; read -s x", READER),
    ("printf '\\133up]\\n'; read -n 3 x", ALWAYS),
    ("printf '\\133up]\\n'; read -t 100 x", READER),
    ("printf '\\133up]\\n'; select x in a b; do :; done", ALWAYS),
    ("printf '\\133up]\\n'; mapfile x", READER),
    ("printf '\\133up]\\n'; x=$(cat)", READER),
    ("printf '\\133up]\\n'; x=$(< /dev/tty)", READER),
    ("printf '\\133up]\\n'; . /dev/tty", READER),
    ("printf '\\133up]'; : < ~/pipe", ALWAYS),
    ("printf '\\133up]'; cat < ~/pipe", ALWAYS),
    ("printf '\\133up]'; echo a > ~/pipe", ALWAYS),
    ("printf '\\133up]'; . ~/pipe", ALWAYS),
];

/// Lines that go on, but in which the interrupt key may meet a program that is just ending, and
/// then does nothing, in any shell.
const SPINNING: &[&str] = &[
    "while :; do true | true; done",
    "while sleep 0.001; do :; done",
    "while :; do x=$(true); done",
    "while :; do (:); done",
];

/// The lines of [`Step::Resume`].
const RESUME: &[&str] = &["fg", "fg %1", "fg %-", "fg %hold", "%+"];

/// The keys that edit. None of them ends the line or the shell.
const KEYS: &[&str] = &[
    "a",
    "echo ",
    "hold",
    "ho",
    " ",
    "'",
    "\"",
    "$(",
    "${",
    "many/",
    "./",
    "~/",
    "tool ",
    "tool b",
    "slow ",
    "!!",
    "!h",
    "!nosuch",
    "\\",
    "| cat",
    "\u{3042}\u{3044}",
    "e\u{301}",
    "\x01",
    "\x02",
    "\x05",
    "\x06",
    "\x08",
    "\x7f",
    "\t",
    "\t",
    "\t",
    "\t\t",
    "\x0b",
    "\x0c",
    "\x0e",
    "\x10",
    "\x12",
    "\x14",
    "\x15",
    "\x16\x01",
    "\x16\t",
    "\x17",
    "\x18\x15",
    "\x18\x05",
    "\x18a",
    "\x18s",
    "\x18p",
    "\x19",
    "\x1f",
    "\x1b",
    "\x1bb",
    "\x1bf",
    "\x1bd",
    "\x1b\x7f",
    "\x1by",
    "\x1bc",
    "\x1bu",
    "\x1bl",
    "\x1b.",
    "\x1b<",
    "\x1b>",
    "\x1b[A",
    "\x1b[A",
    "\x1b[B",
    "\x1b[C",
    "\x1b[D",
    "\x1b[H",
    "\x1b[F",
    "\x1b[3~",
    "\x1b[1;5C",
    "\x1b[1;5D",
    "\x1b[Z",
    "\x1b[24~",
    "\x1b[200~one\rtwo\x1b[201~",
    "\x1b[200~\x1b[201~",
    "\x1b[200~\ttab\x07 'bell\x1b[201~",
];

/// What brings back a whole line, to be run by Return.
const RECALLS: &[&str] = &[
    "\x1b[A",
    "\x1b[A\x1b[A",
    "\x1b[A\x1b[A\x1b[A\x1b[B",
    "\x10\x10\x0e",
    "\x12ho",
    "\x12e\x12",
    "\x12nosuchline",
    "!!",
    "!ho",
    "!-2",
    "!nosuchline",
];

/// The lines of [`Step::Open`].
const OPEN: &[&str] = &[
    "echo 'one",
    "echo \"one\rtwo",
    "for x in 1 2; do",
    "if true\rthen",
    "cat <<E\rtext",
    "echo $(echo",
    "{ hold",
    "true &&",
    "echo a \\",
    "f() {",
];

/// The keys that a terminal makes signals of.
const SIGNALS: &[&str] = &[INTERRUPT, INTERRUPT, "\x1a", "\x1c"];

/// The sizes of a window, as rows and columns.
const SIZES: &[(u16, u16)] = &[
    (40, 120),
    (24, 80),
    (50, 200),
    (5, 20),
    (2, 8),
    (1, 1),
    (3, 2),
];

fn resize(random: &mut Random) -> Press {
    let (rows, columns) = random.pick(SIZES);
    Press::Resize(rows, columns)
}

fn pause(random: &mut Random) -> Press {
    let time = random.below(4_000);
    Press::Pause(u16::try_from(time).expect("it is below the limit"))
}

/// Between none and `most` presses that `make` makes.
fn presses(random: &mut Random, most: usize, make: fn(&mut Random) -> Press) -> Vec<Press> {
    let count = random.below(most + 1);
    (0..count).map(|_| make(random)).collect()
}

/// What is done while something has the terminal, besides ending it.
fn meanwhile(random: &mut Random) -> Vec<Press> {
    presses(random, 1, |random| match random.below(2) {
        0 => pause(random),
        _ => resize(random),
    })
}

/// The same for a job, which a line that is typed does not end.
fn meanwhile_in_job(random: &mut Random) -> Vec<Press> {
    let mut presses = meanwhile(random);
    if random.below(4) == 0 {
        presses.push(Press::Keys("typed\r"));
    }
    presses
}

fn signal(random: &mut Random) -> Press {
    match random.below(3) {
        0 => pause(random),
        _ => Press::Keys(random.pick(SIGNALS)),
    }
}

fn edit(random: &mut Random) -> Press {
    match random.below(20) {
        0 => resize(random),
        1 => pause(random),
        2 | 3 => Press::Look,
        _ => Press::Keys(random.pick(KEYS)),
    }
}

impl Step {
    fn random(random: &mut Random) -> Step {
        match random.below(16) {
            0..=3 => {
                let more = random.below(3) / 2 * random.below(4);
                Step::Lines((0..=more).map(|_| random.pick(LINES)).collect())
            }
            4..=6 => {
                let (line, ends) = random.pick(HELD);
                let presses = if ends.contains(&End::Stop) {
                    meanwhile_in_job(random)
                } else {
                    meanwhile(random)
                };
                Step::Held(line, presses, random.pick(ends))
            }
            7..=8 => {
                let presses = meanwhile_in_job(random);
                Step::Resume(random.pick(RESUME), presses, random.pick(JOB))
            }
            9..=11 => Step::Edit(presses(random, MOST_KEYS, edit)),
            12 => {
                let mut keys = presses(random, 1, resize);
                keys.push(Press::Keys(random.pick(RECALLS)));
                Step::Recall(keys)
            }
            13 => Step::Open(random.pick(OPEN)),
            14 => {
                let line = match random.below(5) {
                    0 | 1 => random.pick(LINES),
                    2 | 3 => random.pick(HELD).0,
                    _ => random.pick(SPINNING),
                };
                Step::Hurried(line, presses(random, 4, signal))
            }
            _ => Step::Signals(presses(random, 6, signal)),
        }
    }

    /// Plainer steps to try in the place of this one.
    fn smaller(&self) -> Vec<Step> {
        match self {
            Step::Lines(lines) => {
                let shorter = without_one(lines).filter(|lines| !lines.is_empty());
                let mut found: Vec<Step> = shorter.map(Step::Lines).collect();
                if lines.as_slice() != [LINES[0]] {
                    found.push(Step::Lines(vec![LINES[0]]));
                }
                found
            }
            Step::Held(line, presses, end) => {
                let mut found: Vec<Step> = without_one(presses)
                    .map(|presses| Step::Held(line, presses, *end))
                    .collect();
                let (plainest, ends) = HELD[0];
                if *line != plainest && ends.contains(end) {
                    found.push(Step::Held(plainest, presses.clone(), *end));
                }
                found
            }
            Step::Resume(line, presses, end) => without_one(presses)
                .map(|presses| Step::Resume(line, presses, *end))
                .collect(),
            Step::Edit(presses) => without_one(presses).map(Step::Edit).collect(),
            Step::Recall(presses) => without_one(presses).map(Step::Recall).collect(),
            Step::Open(_) => Vec::new(),
            Step::Hurried(line, presses) => without_one(presses)
                .map(|presses| Step::Hurried(line, presses))
                .collect(),
            Step::Signals(presses) => without_one(presses).map(Step::Signals).collect(),
        }
    }
}

/// `items` with each one left out in turn.
fn without_one<T: Clone>(items: &[T]) -> impl Iterator<Item = Vec<T>> {
    (0..items.len()).map(|at| [&items[..at], &items[at + 1..]].concat())
}

/// Text with the keys that have no character written as `^C` or `ESC`.
struct Shown<'a>(&'a str);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for character in self.0.chars() {
            match character {
                '\x1b' => f.write_str("<ESC>")?,
                '\r' => f.write_str("<CR>")?,
                '\t' => f.write_str("<TAB>")?,
                '\x7f' => f.write_str("<DEL>")?,
                '\0'..='\x1f' => {
                    let letter = char::from_u32(u32::from(character) ^ 0x40);
                    write!(f, "<^{}>", letter.unwrap_or('?'))?;
                }
                _ => f.write_char(character)?,
            }
        }
        Ok(())
    }
}

fn write_presses(f: &mut fmt::Formatter<'_>, presses: &[Press]) -> fmt::Result {
    for press in presses {
        f.write_char(' ')?;
        match press {
            Press::Keys(keys) => write!(f, "[{}]", Shown(keys))?,
            Press::Resize(rows, columns) => write!(f, "(resize {rows}x{columns})")?,
            Press::Pause(time) => write!(f, "(wait {time} us)")?,
            Press::Look => f.write_str("(look)")?,
        }
    }
    Ok(())
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ended = |f: &mut fmt::Formatter<'_>, end: End| write!(f, " [{}]", Shown(end.key()));
        match self {
            Step::Lines(lines) => {
                f.write_str("lines:")?;
                lines
                    .iter()
                    .try_for_each(|line| write!(f, " [{}]", Shown(line)))
            }
            Step::Held(line, presses, end) => {
                write!(f, "held: [{}]", Shown(line))?;
                write_presses(f, presses)?;
                ended(f, *end)
            }
            Step::Resume(line, presses, end) => {
                write!(f, "resume: [{}]", Shown(line))?;
                write_presses(f, presses)?;
                ended(f, *end)
            }
            Step::Edit(presses) => {
                f.write_str("edit:")?;
                write_presses(f, presses)
            }
            Step::Recall(presses) => {
                f.write_str("recall:")?;
                write_presses(f, presses)
            }
            Step::Open(line) => write!(f, "open: [{}]", Shown(line)),
            Step::Hurried(line, presses) => {
                write!(f, "hurried: [{}]", Shown(line))?;
                write_presses(f, presses)
            }
            Step::Signals(presses) => {
                f.write_str("signals:")?;
                write_presses(f, presses)
            }
        }
    }
}

impl Press {
    /// How long a pause is.
    pub(crate) fn time(time: u16) -> Duration {
        Duration::from_micros(time.into())
    }
}

/// What is typed in one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typing {
    steps: Vec<Step>,
}

impl From<Vec<Step>> for Typing {
    fn from(steps: Vec<Step>) -> Self {
        Typing { steps }
    }
}

impl Typing {
    /// Makes up the session of `seed`.
    #[must_use]
    pub fn random(seed: u64) -> Typing {
        let mut random = Random::new(seed);
        let count = 1 + random.below(MOST_STEPS);
        let steps = (0..count).map(|_| Step::random(&mut random)).collect();
        Typing { steps }
    }

    /// The steps, in their order.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Smaller sessions to try in the place of this one, those that leave out most first.
    fn smaller(&self) -> Vec<Typing> {
        let steps = &self.steps;
        let mut found = Vec::new();
        let mut size = steps.len() / 2;
        while size > 0 {
            for start in (0..steps.len()).step_by(size) {
                let end = (start + size).min(steps.len());
                found.push([&steps[..start], &steps[end..]].concat());
            }
            size /= 2;
        }
        for (at, step) in steps.iter().enumerate() {
            for smaller in step.smaller() {
                let mut steps = steps.clone();
                steps[at] = smaller;
                found.push(steps);
            }
        }
        found.into_iter().map(Typing::from).collect()
    }

    /// Cuts the session down as long as `shows` holds for what is left.
    ///
    /// No single step makes the result smaller, unless that took more tries than are made.
    #[must_use]
    pub fn shrink(self, mut shows: impl FnMut(&Typing) -> bool) -> Typing {
        let mut best = self;
        let mut tries = 0;
        loop {
            let next = best
                .smaller()
                .into_iter()
                .take_while(|_| {
                    tries += 1;
                    tries <= MAX_TRIES
                })
                .find(|typing| shows(typing));
            match next {
                Some(typing) => best = typing,
                None => return best,
            }
        }
    }
}

impl fmt::Display for Typing {
    /// Writes each step on a line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.steps.iter().try_for_each(|step| writeln!(f, "{step}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_always_gives_the_same_session() {
        for seed in 0..100 {
            assert_eq!(Typing::random(seed), Typing::random(seed));
        }
        assert_ne!(Typing::random(1), Typing::random(2));
    }

    #[test]
    fn no_key_that_edits_runs_the_line_or_ends_the_shell() {
        for keys in KEYS {
            let pasted = keys.starts_with("\x1b[200~");
            assert!(pasted || !keys.contains(['\r', '\n', '\x04']), "{keys:?}");
        }
    }

    #[test]
    fn a_line_that_says_when_it_has_begun_does_not_say_so_when_it_is_typed() {
        for (line, _) in HELD {
            assert!(!line.contains(crate::terminal::BEGUN), "{line}");
        }
    }

    #[test]
    fn what_is_left_after_shrinking_is_what_matters() {
        let resizes = |press: &Press| matches!(press, Press::Resize(..));
        let shows = |typing: &Typing| {
            typing.steps().iter().any(|step| match step {
                Step::Edit(presses) => presses.iter().any(resizes),
                _ => false,
            })
        };
        let mut found = 0;
        for seed in 0..300 {
            let typing = Typing::random(seed);
            if shows(&typing) {
                found += 1;
                let small = typing.shrink(shows);
                assert!(
                    matches!(small.steps(), [Step::Edit(presses)] if presses.len() == 1),
                    "{small}"
                );
            }
        }
        assert!(found > 0, "no session resized the window while editing");
    }

    #[test]
    fn a_session_is_shown_a_step_to_a_line() {
        let typing = Typing::from(vec![
            Step::Held("hold", vec![Press::Resize(1, 2)], End::Stop),
            Step::Edit(vec![Press::Keys("a\t\x1b[A"), Press::Look]),
        ]);
        assert_eq!(
            typing.to_string(),
            "held: [hold] (resize 1x2) [<^Z>]\nedit: [a<TAB><ESC>[A] (look)\n"
        );
    }
}
