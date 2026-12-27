//! Where the prompts come from: the variable `PS1`, or a program that draws them.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use ponsh_interp::Shell;
use ponsh_line::layout::Prompts;
use ponsh_prompt::{Awaited, Drawn, Facts, Late, Part, Pending, Slotted};

/// How long a prompt of a program is waited for before the last one is shown in its place.
const DEFAULT_WAIT: Duration = Duration::from_millis(50);

/// How long the first prompt is waited for, when there is no last one to show.
const FIRST_WAIT: Duration = Duration::from_secs(2);

/// How long the prompt before the further lines of a command is waited for.
const CONTINUATION_WAIT: Duration = Duration::from_millis(500);

/// Prompts that a program is still drawing.
#[derive(Debug)]
pub(crate) enum Waiting {
    /// The prompt of a program that draws it whole.
    Program(Pending),
    /// The prompts of starship, which the shell knows the parts of.
    Starship(Box<Awaited>),
}

impl Waiting {
    /// The descriptor that can be read when more of the prompts has arrived.
    pub(crate) fn fd(&self) -> Option<ponsh_sys::Fd> {
        match self {
            Waiting::Program(pending) => Some(pending.fd()),
            Waiting::Starship(awaited) => awaited.fd(),
        }
    }
}

/// Makes the prompts of a shell.
#[derive(Debug, Default)]
pub(crate) struct Prompter {
    /// The prompts that were shown last, if a program drew them.
    last: Option<Prompts>,
    /// How long the last command ran.
    pub(crate) duration: Option<Duration>,
    /// Whether the program was reported as missing, which is done once.
    warned: bool,
    /// What is known of the prompts of starship.
    starship: Slotted,
    /// The prompt of starship before the further lines of a command, once it has drawn it.
    continuation: Option<String>,
    /// Prompts of starship that had not arrived when the line was done.
    unfinished: Option<Box<Awaited>>,
}

fn prompts(drawn: Drawn) -> Prompts {
    Prompts {
        left: drawn.left,
        right: drawn.right,
    }
}

impl Prompter {
    /// The program that draws the prompt, if the user asked for one with `PONSH_PROMPT`.
    fn program(shell: &Shell) -> Option<String> {
        let chosen = shell.variable("PONSH_PROMPT")?;
        let chosen = String::from_utf8_lossy(&chosen).into_owned();
        (!chosen.is_empty() && chosen != "ps1").then_some(chosen)
    }

    /// What a program that draws a prompt is told.
    fn facts<'a>(
        duration: Option<Duration>,
        shell: &'a Shell,
        environment: &'a [(OsString, OsString)],
    ) -> Facts<'a> {
        let columns =
            ponsh_sys::terminal_size(ponsh_sys::STDERR).map_or(80, |(columns, _)| columns);
        Facts {
            status: shell.status(),
            pipestatus: shell.pipe_statuses(),
            duration,
            jobs: shell.job_count(),
            columns: usize::from(columns),
            environment,
        }
    }

    /// How long a prompt is waited for when there is one to show in its place.
    fn patience(shell: &Shell) -> Duration {
        shell
            .variable("PONSH_PROMPT_WAIT")
            .and_then(|wait| String::from_utf8_lossy(&wait).trim().parse().ok())
            .map_or(DEFAULT_WAIT, Duration::from_millis)
    }

    /// The prompts to show now, and the ones still being drawn that may take their place.
    ///
    /// `meanwhile` is work that has to be done before the prompt is shown and has no part
    /// in what it shows. It runs while a program draws the prompt, so that the time it
    /// takes is not added to the time the program takes.
    pub(crate) fn next(
        &mut self,
        shell: &mut Shell,
        meanwhile: impl FnOnce(&mut Shell),
    ) -> (Prompts, Option<Waiting>) {
        let Some(program) = Self::program(shell) else {
            meanwhile(shell);
            return (Prompts::left(shell.prompt("PS1")), None);
        };
        let environment = shell.exported();
        let facts = Self::facts(self.duration, shell, &environment);
        let is_starship = Path::new(&program)
            .file_name()
            .is_some_and(|name| name == "starship");
        if is_starship {
            self.learn();
            let requested = self.starship.request(program.as_ref(), &facts);
            meanwhile(shell);
            return match requested {
                Ok(awaited) => self.ahead_of_starship(shell, awaited),
                Err(error) => (self.failed(shell, &error), None),
            };
        }
        let requested = ponsh_prompt::request(program.as_ref(), Part::Main, &facts, None);
        meanwhile(shell);
        let pending = match requested {
            Ok(pending) => pending,
            Err(error) => return (self.failed(shell, &error), None),
        };
        let wait = if self.last.is_some() {
            Self::patience(shell)
        } else {
            FIRST_WAIT
        };
        match pending.wait(wait) {
            Ok(prompt) => (self.shown(Prompts::left(prompt)), None),
            Err(Late::Pending(pending)) => {
                let shown = self.last.clone();
                let shown = shown.unwrap_or_else(|| Prompts::left(shell.prompt("PS1")));
                (shown, Some(Waiting::Program(pending)))
            }
            Err(Late::Failed(error)) => (self.failed(shell, &error), None),
        }
    }

    /// The prompts to show while starship draws its own: the ones it is going to draw, if
    /// they can be foreseen, and else its own if they are there soon.
    fn ahead_of_starship(
        &mut self,
        shell: &mut Shell,
        mut awaited: Awaited,
    ) -> (Prompts, Option<Waiting>) {
        if let Some(foreseen) = self.starship.foreseen(&awaited) {
            let shown = self.shown(prompts(foreseen));
            return (shown, Some(Waiting::Starship(Box::new(awaited))));
        }
        let wait = if self.last.is_some() {
            Self::patience(shell)
        } else {
            FIRST_WAIT
        };
        match awaited.wait(wait) {
            Ok(true) => {
                let drawn = self.starship.confirm(awaited);
                (self.shown(prompts(drawn)), None)
            }
            Ok(false) => {
                let guessed = self.starship.guessed(&awaited).map(prompts);
                let shown = guessed.or_else(|| self.last.clone());
                let shown = shown.unwrap_or_else(|| Prompts::left(shell.prompt("PS1")));
                self.last = Some(shown.clone());
                (shown, Some(Waiting::Starship(Box::new(awaited))))
            }
            Err(error) => (self.failed(shell, &error), None),
        }
    }

    /// The prompt before the further lines of a command: the one of starship, if that
    /// draws the prompts, and else the one of `PS2`. Starship is waited for, and asked once:
    /// its prompt for further lines is the same for every command.
    pub(crate) fn continuation(&mut self, shell: &mut Shell) -> String {
        if let Some(drawn) = &self.continuation {
            return drawn.clone();
        }
        let starship = Self::program(shell).filter(|program| {
            let name = Path::new(program).file_name();
            name.is_some_and(|name| name == "starship")
        });
        let Some(program) = starship else {
            return shell.continuation_prompt();
        };
        let environment = shell.exported();
        let facts = Self::facts(self.duration, shell, &environment);
        let drawn = ponsh_prompt::request(program.as_ref(), Part::Continuation, &facts, None)
            .map_err(Late::Failed)
            .and_then(|pending| pending.wait(CONTINUATION_WAIT));
        match drawn {
            Ok(prompt) => {
                self.continuation = Some(prompt.clone());
                prompt
            }
            Err(_) => shell.continuation_prompt(),
        }
    }

    /// Keeps the prompts that were still being drawn when the line was done. They are too
    /// late to be shown, but not to be learned from.
    pub(crate) fn keep(&mut self, waiting: Option<Waiting>) {
        self.unfinished = match waiting {
            Some(Waiting::Starship(awaited)) => Some(awaited),
            Some(Waiting::Program(_)) | None => None,
        };
    }

    /// Takes in the prompts that starship has drawn since the last line was done, so that
    /// a line typed faster than starship draws does not leave the shell with what it knew.
    fn learn(&mut self) {
        if let Some(mut awaited) = self.unfinished.take()
            && matches!(awaited.wait(Duration::ZERO), Ok(true))
        {
            self.starship.confirm(*awaited);
        }
    }

    /// Takes note of the prompts that are shown.
    fn shown(&mut self, prompts: Prompts) -> Prompts {
        self.last = Some(prompts.clone());
        prompts
    }

    /// The prompt to show when the program has not drawn one: that of `PS1`. Why is said
    /// once.
    pub(crate) fn failed(&mut self, shell: &mut Shell, error: &std::io::Error) -> Prompts {
        if !std::mem::replace(&mut self.warned, true) {
            let program = Self::program(shell).unwrap_or_default();
            eprintln!("ponsh: {program}: {error}");
        }
        self.last = None;
        Prompts::left(shell.prompt("PS1"))
    }

    /// Reads what has arrived of the prompts in `waiting`. Returns what is still waited
    /// for, and the prompts to show from now on if they are others than the ones shown.
    pub(crate) fn arrived(
        &mut self,
        shell: &mut Shell,
        mut waiting: Waiting,
    ) -> (Option<Waiting>, Option<Prompts>) {
        let read = match &mut waiting {
            Waiting::Program(pending) => pending.read().map(|prompt| prompt.map(Prompts::left)),
            Waiting::Starship(awaited) => awaited.read().map(|all| all.then(Prompts::default)),
        };
        let arrived = match (read, waiting) {
            (Ok(None), waiting) => return (Some(waiting), None),
            (Ok(Some(_)), Waiting::Starship(awaited)) => prompts(self.starship.confirm(*awaited)),
            (Ok(Some(prompt)), Waiting::Program(_)) => prompt,
            (Err(error), _) => return (None, Some(self.failed(shell, &error))),
        };
        if self.last.as_ref() == Some(&arrived) {
            return (None, None);
        }
        (None, Some(self.shown(arrived)))
    }
}
