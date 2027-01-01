//! A script that is read from the standard input while it runs.

use std::io;
use std::rc::Rc;

use ponsh_syntax::{Aliases, Lines, ParseError, Script};

use crate::builtins::read::read_script_line;
use crate::shell::{Chunk, Exec, Shell};
use crate::util::{Bytes, describe};

/// Reads the script one command line after the other, and no further than that: what follows is
/// also the input of the commands. Each line comes from what is the standard input at that time.
pub(crate) struct ScriptInput {
    /// What was written of the lines that are read, from the last one on before which nothing was
    /// left to run.
    text: Bytes,
    /// A copy of the text for the chunks, which share it. It is out of date if it is shorter.
    written: Option<Rc<[u8]>>,
    /// How much of that was shown under `set -v`.
    shown: usize,
    /// What is left of it to run: nothing, but for the value of an alias with line breaks.
    lines: Lines,
    /// How many lines and bytes come before the text.
    lines_before: i64,
    bytes_before: usize,
}

impl ScriptInput {
    pub(crate) fn new() -> Self {
        ScriptInput {
            text: Bytes::new(),
            written: None,
            shown: 0,
            lines: Lines::new("", 0),
            lines_before: 0,
            bytes_before: 0,
        }
    }

    /// Waits for the next command line and reads it with the options and the aliases of `shell`.
    /// Returns `None` at the end of the input.
    pub(crate) fn next_line(
        &mut self,
        shell: &mut Shell,
    ) -> Exec<Option<Result<(Chunk, Script), ParseError>>> {
        while self.lines.is_at_end() {
            self.bytes_before += self.text.len();
            let lines = memchr::memchr_iter(b'\n', &self.text).count();
            self.lines_before += i64::try_from(lines).unwrap_or(i64::MAX);
            self.shown = 0;
            self.written = None;
            self.text = match read_script_line(shell, Shell::run_pending_traps)? {
                Ok(line) => line,
                Err(error) => {
                    self.text.clear();
                    self.report(shell, &error);
                    return Ok(None);
                }
            };
            if self.text.is_empty() {
                return Ok(None);
            }
            // A trap does not have to wait for a command that comes after these.
            let blanks = self.text.iter().take_while(|byte| b" \t\n".contains(byte));
            if matches!(self.text[blanks.count()..], [] | [b'#', ..]) {
                self.show(shell);
            } else {
                self.lines = Lines::new(&self.text, 0);
            }
        }
        let mut failure = None;
        let read = self.parse(shell, &mut failure);
        self.show(shell);
        if let (Err(_), Some(error)) = (&read, failure) {
            self.report(shell, &error);
            return Ok(None);
        }
        Ok(Some(read))
    }

    /// Reads a command that starts in the text. Sets `failure` if the input could not be read, which
    /// is then the end of what the parser gets.
    fn parse(
        &mut self,
        shell: &mut Shell,
        failure: &mut Option<io::Error>,
    ) -> Result<(Chunk, Script), ParseError> {
        let options = shell.parse_options();
        let reserved = shell
            .replaces_aliases()
            .then(|| shell.reserved_words_to_replace());
        // The shell is needed to read on.
        let table = std::mem::take(&mut shell.aliases);
        let aliases = reserved.map_or(Aliases::NONE, |reserved| Aliases::new(&table, reserved));
        let text = &mut self.text;
        let mut more = || {
            // As in bash a trap waits for the command that is read.
            let line = read_script_line(shell, |shell| {
                if shell.is_told_to_end() {
                    shell.aliases = table.clone();
                    shell.end_if_told();
                }
                Ok(())
            });
            let line = match line {
                Ok(Ok(line)) => line,
                Ok(Err(error)) => {
                    *failure = Some(error);
                    Bytes::new()
                }
                Err(_) => Bytes::new(),
            };
            text.extend_from_slice(&line);
            line
        };
        let read = self.lines.read_growing(options, aliases, &mut more);
        shell.aliases = table;
        let mut expanded = read.map_err(|error| error.behind(self.bytes_before))?;
        let charset = shell.vars.charset();
        if expanded.replacements.is_empty() {
            let chunk = Chunk::new(
                expanded.text,
                &mut expanded.script,
                self.lines_before,
                charset,
            );
            return Ok((chunk, expanded.script));
        }
        let written = self.written();
        let lines_before = self.lines_before;
        Ok(Chunk::expanded(expanded, &written, lines_before, charset))
    }

    /// The text for a chunk. Much of it can be here already where the parser had to look far
    /// ahead, so it is not copied for each of the commands in it.
    fn written(&mut self) -> Rc<[u8]> {
        let written = self.written.take();
        let written = written.filter(|written| written.len() == self.text.len());
        let written = written.unwrap_or_else(|| Rc::from(self.text.as_slice()));
        Rc::clone(self.written.insert(written))
    }

    fn show(&mut self, shell: &Shell) {
        shell.show_input(&self.text, &mut self.shown, self.text.len());
    }

    /// Says that the input could not be read, unless the script has closed it.
    fn report(&self, shell: &mut Shell, error: &io::Error) {
        if self.bytes_before > 0 && !ponsh_sys::is_open(ponsh_sys::STDIN) {
            return;
        }
        shell.report(format_args!("standard input: {}", describe(error)));
        shell.status = 2;
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use ponsh_syntax::Lines;

    use super::ScriptInput;
    use crate::Shell;

    #[test]
    fn lines_that_are_here_already_are_copied_once() {
        let mut shell = Shell::new(b"ponsh".to_vec(), Vec::new());
        let mut input = ScriptInput::new();
        input.text = b"echo a line\n".repeat(1000);
        input.lines = Lines::new(&input.text, 0);
        let mut copies: Vec<Rc<[u8]>> = Vec::new();
        while !input.lines.is_at_end() {
            let read = input.next_line(&mut shell);
            assert!(matches!(read, Ok(Some(Ok(_)))));
            if let Some(written) = &input.written
                && copies.last().is_none_or(|last| !Rc::ptr_eq(last, written))
            {
                copies.push(Rc::clone(written));
            }
        }
        let total: usize = copies.iter().map(|copy| copy.len()).sum();
        assert_eq!(total, input.text.len());
    }
}
