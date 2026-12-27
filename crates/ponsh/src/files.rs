//! Whether the words of a command line name files and programs, asked without waiting for
//! a file system that does not answer.
//!
//! The line is colored at every key, and a word that may be a file is looked up for that,
//! as is a word that may be a program, in every directory of `PATH`.
//! On a network file system whose server is gone the lookup takes seconds, or forever, and
//! typing must not wait for it. So another thread does the looking up. The editor waits
//! for it for a moment, which is far more than a file system that is there needs; after
//! that the word is drawn as no file, and as a file at a later key once the answer is in.
//! While an answer is outstanding nothing else is asked: the thread is stuck, and a
//! question behind it would only wait as well.

use std::collections::HashMap;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::Duration;

use ponsh_sys::Access;

/// How long the editor waits for an answer before it draws the line without it. A lookup
/// on a disk takes microseconds; a key that is drawn this much later is not yet felt.
const PATIENCE: Duration = Duration::from_millis(10);

/// What is asked about a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    /// Whether there is a file of that name.
    File,
    /// Whether there is a program of that name that can be run.
    Program,
}

/// Looks a path up: whether it is what is wanted.
type Lookup = fn(Want, &Path) -> bool;

fn look_up(want: Want, path: &Path) -> bool {
    match want {
        Want::File => std::fs::symlink_metadata(path).is_ok(),
        Want::Program => {
            let is_file = std::fs::metadata(path).is_ok_and(|file| file.is_file());
            let name = CString::new(path.as_os_str().as_bytes());
            is_file && name.is_ok_and(|name| ponsh_sys::can_access(&name, Access::Execute))
        }
    }
}

/// A question to the thread, and its answer: the word that was typed, which lot of words
/// it belongs to, and the paths of which one is to be what is wanted.
struct Question {
    lot: u64,
    want: Want,
    word: String,
    paths: Vec<PathBuf>,
}

struct Answer {
    lot: u64,
    want: Want,
    word: String,
    found: bool,
}

struct Worker {
    questions: Sender<Question>,
    answers: Receiver<Answer>,
}

/// What is known about the words seen so far.
pub(crate) struct Files {
    lookup: Lookup,
    patience: Duration,
    /// Whether the words that were asked about name files, and whether they name programs.
    named: HashMap<String, bool>,
    programs: HashMap<String, bool>,
    /// Counts up whenever what is known is dropped: an answer to an older question says
    /// nothing any more.
    lot: u64,
    /// Whether the thread has a question it has not answered.
    asked: bool,
    worker: Option<Worker>,
}

impl Default for Files {
    fn default() -> Self {
        Files::with(look_up)
    }
}

impl Files {
    fn with(lookup: Lookup) -> Self {
        Files {
            lookup,
            patience: PATIENCE,
            named: HashMap::new(),
            programs: HashMap::new(),
            lot: 0,
            asked: false,
            worker: None,
        }
    }

    /// Drops what is known: the files there are may have changed.
    pub(crate) fn forget(&mut self) {
        self.named.clear();
        self.programs.clear();
        self.lot += 1;
    }

    /// Whether `word`, which stands for `path`, names a file, as far as that is known by
    /// now: a file system that takes its time has its files drawn as files later.
    pub(crate) fn has(&mut self, word: &str, path: impl FnOnce() -> PathBuf) -> bool {
        self.ask(Want::File, word, || vec![path()])
    }

    /// Whether `word` names a program, as far as that is known by now, if the question was
    /// asked before.
    pub(crate) fn program(&mut self, word: &str) -> Option<bool> {
        self.take_answers();
        self.programs.get(word).copied()
    }

    /// Whether `word` names a program: whether one of `paths` is a file that can be run,
    /// as far as that is known by now.
    pub(crate) fn has_program(&mut self, word: &str, paths: Vec<PathBuf>) -> bool {
        self.ask(Want::Program, word, || paths)
    }

    fn known(&mut self, want: Want) -> &mut HashMap<String, bool> {
        match want {
            Want::File => &mut self.named,
            Want::Program => &mut self.programs,
        }
    }

    fn ask(&mut self, want: Want, word: &str, paths: impl FnOnce() -> Vec<PathBuf>) -> bool {
        self.take_answers();
        if let Some(&known) = self.known(want).get(word) {
            return known;
        }
        if self.asked {
            return false;
        }
        let question = Question {
            lot: self.lot,
            want,
            word: word.to_owned(),
            paths: paths(),
        };
        let patience = self.patience;
        let Some(worker) = self.worker() else {
            // Without a thread the question is answered here, as slowly as it may be.
            let lookup = self.lookup;
            let found = question.paths.iter().any(|path| lookup(want, path));
            self.known(want).insert(question.word, found);
            return found;
        };
        let answered = match worker.questions.send(question) {
            Ok(()) => worker.answers.recv_timeout(patience),
            Err(_) => Err(RecvTimeoutError::Disconnected),
        };
        match answered {
            // Nothing was outstanding, so this is the answer to the question just asked.
            Ok(answer) => {
                let found = answer.found;
                self.take(answer);
                found
            }
            Err(RecvTimeoutError::Timeout) => {
                self.asked = true;
                false
            }
            // The thread is gone: the next question starts another.
            Err(RecvTimeoutError::Disconnected) => {
                self.worker = None;
                false
            }
        }
    }

    fn take_answers(&mut self) {
        while let Some(worker) = &self.worker {
            match worker.answers.try_recv() {
                Ok(answer) => self.take(answer),
                Err(TryRecvError::Empty) => break,
                // The thread is gone, and what it was asked with it.
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    self.asked = false;
                }
            }
        }
    }

    fn take(&mut self, answer: Answer) {
        self.asked = false;
        if answer.lot == self.lot {
            self.known(answer.want).insert(answer.word, answer.found);
        }
    }

    /// The thread that looks files up, started when it is first needed.
    fn worker(&mut self) -> Option<&Worker> {
        if self.worker.is_none() {
            let (questions, asked) = mpsc::channel::<Question>();
            let (answer, answers) = mpsc::channel();
            let lookup = self.lookup;
            let looking = move || {
                for question in asked {
                    let Question {
                        lot,
                        want,
                        word,
                        paths,
                    } = question;
                    let found = paths.iter().any(|path| lookup(want, path));
                    let answer = answer.send(Answer {
                        lot,
                        want,
                        word,
                        found,
                    });
                    if answer.is_err() {
                        break;
                    }
                }
            };
            // The signals of the shell are for the thread that runs it, which they wake from
            // its waits: this one starts with all of them blocked, and so never takes one.
            let signals = ponsh_sys::block_signals();
            let spawned = std::thread::Builder::new()
                .name("ponsh-files".to_owned())
                .spawn(looking);
            ponsh_sys::restore_signals(&signals);
            // The thread ends when the questions do, or with the shell.
            if spawned.is_ok() {
                self.worker = Some(Worker { questions, answers });
            }
        }
        self.worker.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn files_that_are_there_are_found() {
        let scratch = tempfile::tempdir().expect("a scratch directory");
        let there = scratch.path().join("there");
        std::fs::write(&there, "").expect("the file is written");
        // However busy the machine is, the answer is waited for here.
        let mut files = Files {
            patience: Duration::from_secs(60),
            ..Files::default()
        };
        assert!(files.has("there", || there.clone()));
        assert!(!files.has("missing", || scratch.path().join("missing")));
        // What is known is not asked again.
        assert!(files.has("there", || unreachable!("the word is known")));
        std::fs::remove_file(&there).expect("the file is removed");
        files.forget();
        assert!(!files.has("there", || there.clone()));
    }

    #[test]
    fn a_file_system_that_does_not_answer_is_not_waited_for() {
        const SLOW: Duration = Duration::from_millis(300);
        let mut files = Files::with(|_, path| {
            if path.starts_with("/slow") {
                std::thread::sleep(SLOW);
            }
            true
        });
        let started = Instant::now();
        assert!(!files.has("/slow/file", || PathBuf::from("/slow/file")));
        // Nothing else is asked while the answer is outstanding.
        for _ in 0..100 {
            assert!(!files.has("other", || PathBuf::from("/other")));
        }
        assert!(started.elapsed() < SLOW / 2, "{:?}", started.elapsed());
        std::thread::sleep(SLOW * 2);
        // The answer has come, and the next question is asked again.
        files.patience = Duration::from_secs(60);
        assert!(files.has("/slow/file", || unreachable!("the word is known")));
        assert!(files.has("other", || PathBuf::from("/other")));
    }

    #[test]
    fn an_answer_to_a_question_from_before_is_dropped() {
        const SLOW: Duration = Duration::from_millis(100);
        let mut files = Files::with(|_, _| {
            std::thread::sleep(SLOW);
            true
        });
        assert!(!files.has("word", || PathBuf::from("/word")));
        files.forget();
        std::thread::sleep(SLOW * 3);
        files.take_answers();
        assert!(files.named.is_empty());
    }

    #[test]
    fn a_program_is_the_first_file_of_its_name_that_can_be_run() {
        use std::os::unix::fs::PermissionsExt;

        let scratch = tempfile::tempdir().expect("a scratch directory");
        let in_directory = |directory: &str, name: &str| {
            let directory = scratch.path().join(directory);
            std::fs::create_dir_all(&directory).expect("the directory is made");
            directory.join(name)
        };
        // A file that cannot be run, a directory, and then the program.
        let plain = in_directory("one", "tool");
        std::fs::write(&plain, "").expect("the file is written");
        std::fs::create_dir(in_directory("two", "tool")).expect("the directory is made");
        let program = in_directory("three", "tool");
        std::fs::write(&program, "").expect("the file is written");
        let runs = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&program, runs).expect("the mode is set");
        let candidates = |name: &str| {
            let directories = ["one", "two", "missing", "three"];
            let paths = directories.map(|directory| scratch.path().join(directory).join(name));
            paths.to_vec()
        };
        let mut files = Files {
            patience: Duration::from_secs(60),
            ..Files::default()
        };
        assert_eq!(files.program("tool"), None);
        assert!(files.has_program("tool", candidates("tool")));
        assert_eq!(files.program("tool"), Some(true));
        assert!(!files.has_program("other", candidates("other")));
        assert!(!files.has_program("early", candidates("tool")[..3].to_vec()));
        // A word is asked about as a file and as a program apart from each other.
        assert!(files.has("early", || plain.clone()));
        assert_eq!(files.program("early"), Some(false));
    }

    #[test]
    fn a_directory_of_programs_that_does_not_answer_is_not_waited_for() {
        const SLOW: Duration = Duration::from_millis(300);
        let mut files = Files::with(|_, path| {
            if path.starts_with("/slow") {
                std::thread::sleep(SLOW);
            }
            path.starts_with("/bin")
        });
        let paths = || vec![PathBuf::from("/slow/tool"), PathBuf::from("/bin/tool")];
        let started = Instant::now();
        assert!(!files.has_program("tool", paths()));
        assert!(started.elapsed() < SLOW / 2, "{:?}", started.elapsed());
        std::thread::sleep(SLOW * 2);
        assert_eq!(files.program("tool"), Some(true));
    }
}
