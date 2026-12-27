//! Where the prompt comes from: the variable `PS1`, or a program that draws it.

use std::time::Duration;

use ponsh_interp::Shell;
use ponsh_prompt::{Facts, Late, Part, Pending};

/// How long a prompt of a program is waited for before the last one is shown in its place.
const DEFAULT_WAIT: Duration = Duration::from_millis(50);

/// How long the first prompt is waited for, when there is no last one to show.
const FIRST_WAIT: Duration = Duration::from_secs(2);

/// Makes the prompts of a shell.
#[derive(Debug, Default)]
pub(crate) struct Prompter {
    /// The last prompt a program drew.
    last: Option<String>,
    /// How long the last command ran.
    pub(crate) duration: Option<Duration>,
    /// Whether the program was reported as missing, which is done once.
    warned: bool,
}

impl Prompter {
    /// The program that draws the prompt, if the user asked for one with `PONSH_PROMPT`.
    fn program(shell: &Shell) -> Option<String> {
        let chosen = shell.variable("PONSH_PROMPT")?;
        let chosen = String::from_utf8_lossy(&chosen).into_owned();
        (!chosen.is_empty() && chosen != "ps1").then_some(chosen)
    }

    /// The prompt to show now, and the one still being made that is to take its place.
    ///
    /// `meanwhile` is work that has to be done before the prompt is shown and has no part
    /// in what it shows. It runs while a program draws the prompt, so that the time it
    /// takes is not added to the time the program takes.
    pub(crate) fn next(
        &mut self,
        shell: &mut Shell,
        meanwhile: impl FnOnce(&mut Shell),
    ) -> (String, Option<Pending>) {
        let Some(program) = Self::program(shell) else {
            meanwhile(shell);
            return (shell.prompt("PS1"), None);
        };
        let columns =
            ponsh_sys::terminal_size(ponsh_sys::STDERR).map_or(80, |(columns, _)| columns);
        let environment = shell.exported();
        let facts = Facts {
            status: shell.status(),
            pipestatus: shell.pipe_statuses(),
            duration: self.duration,
            jobs: shell.job_count(),
            columns: usize::from(columns),
            environment: &environment,
        };
        let requested = ponsh_prompt::request(program.as_ref(), Part::Main, &facts);
        meanwhile(shell);
        let pending = match requested {
            Ok(pending) => pending,
            Err(error) => return (self.failed(shell, &error), None),
        };
        let wait = shell
            .variable("PONSH_PROMPT_WAIT")
            .and_then(|wait| String::from_utf8_lossy(&wait).trim().parse().ok())
            .map_or(DEFAULT_WAIT, Duration::from_millis);
        let wait = if self.last.is_some() {
            wait
        } else {
            FIRST_WAIT
        };
        match pending.wait(wait) {
            Ok(prompt) => {
                self.last = Some(prompt.clone());
                (prompt, None)
            }
            Err(Late::Pending(pending)) => {
                let shown = self.last.clone().unwrap_or_else(|| shell.prompt("PS1"));
                (shown, Some(pending))
            }
            Err(Late::Failed(error)) => (self.failed(shell, &error), None),
        }
    }

    /// The prompt to show when the program has not drawn one: that of `PS1`. Why is said
    /// once.
    pub(crate) fn failed(&mut self, shell: &mut Shell, error: &std::io::Error) -> String {
        if !std::mem::replace(&mut self.warned, true) {
            let program = Self::program(shell).unwrap_or_default();
            eprintln!("ponsh: {program}: {error}");
        }
        self.last = None;
        shell.prompt("PS1")
    }

    /// Takes note of a prompt that arrived while the last one was shown.
    pub(crate) fn arrived(&mut self, prompt: &str) {
        self.last = Some(prompt.to_owned());
    }
}
