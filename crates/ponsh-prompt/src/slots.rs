//! Prompts of starship that are drawn before starship has drawn them.
//!
//! Most of what starship takes its time for is the same from one prompt to the next: the
//! version of a compiler, the name of the host. So the shell asks starship to mark where
//! the parts of its prompt end, by giving it a configuration with a separator between the
//! parts of `format` and `right_format`, and keeps what each part was drawn as, under what
//! the part depends on: the directory for most, the exit status for the character at the
//! end. The next prompt is put together from what was kept, and shown at once.
//!
//! Starship is still asked every time. What it draws takes the place of the prompt that
//! was foreseen if the two differ, so what stays on the screen is always its own work.

use std::collections::{HashMap, HashSet};
use std::ffi::{CString, OsStr, OsString};
use std::fmt::Write as _;
use std::hash::{Hash as _, Hasher as _};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fs, io};

use ponsh_sys::Fd;

use crate::own::{self, Module, Scene, Shown};
use crate::toml::{self, Settings};
use crate::{Facts, Part, Pending, format};

/// What starship is made to write between the parts of a prompt. It takes no room on a
/// terminal, so starship counts the widths as it does without it.
const SEPARATOR: char = '\u{1f}';

/// How many drawings of parts are kept. More than a long day in many directories makes.
const MOST: usize = 4096;

/// The prompts around a line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Drawn {
    /// The prompt before the line.
    pub left: String,
    /// The prompt at the right end of the line; empty if there is none.
    pub right: String,
}

/// What the drawing of a part of a prompt depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Nothing that changes while a shell runs.
    Constant,
    /// Whether the last command failed.
    Character,
    /// The exit statuses of the last command.
    Status,
    /// How many jobs there are.
    Jobs,
    /// The time of day.
    Time,
    /// How long the last command ran.
    Duration,
    /// The directory and what is in it.
    Directory,
    /// Several of these, or the width of the terminal.
    Mixed,
}

impl Kind {
    fn of(part: &str) -> Kind {
        let Some(name) = format::variable(part) else {
            return if format::has_variable(part) {
                Kind::Mixed
            } else {
                Kind::Constant
            };
        };
        match name {
            "character" => Kind::Character,
            "status" => Kind::Status,
            "jobs" => Kind::Jobs,
            "time" => Kind::Time,
            "cmd_duration" => Kind::Duration,
            "line_break" | "username" | "hostname" | "os" | "shell" | "localip" | "shlvl"
            | "container" | "netns" | "battery" | "memory_usage" | "sudo" => Kind::Constant,
            "all" | "fill" => Kind::Mixed,
            _ => Kind::Directory,
        }
    }

    /// What a drawing of a part of this kind is kept under. `None` if the drawing cannot
    /// be foreseen from an earlier one.
    fn key(self, facts: &Facts<'_>, directory: &str, shown_from: Duration) -> Option<String> {
        let quick = facts.duration.is_none_or(|duration| duration < shown_from);
        match self {
            Kind::Constant | Kind::Time => Some(String::new()),
            Kind::Character => Some(u8::from(facts.status != 0).to_string()),
            Kind::Status => Some(format!("{} {:?}", facts.status, facts.pipestatus)),
            Kind::Jobs => Some(facts.jobs.to_string()),
            Kind::Duration => quick.then(String::new),
            Kind::Directory => Some(directory.to_owned()),
            Kind::Mixed => quick.then(|| {
                let Facts {
                    status,
                    jobs,
                    columns,
                    ..
                } = facts;
                format!("{directory}\0{status}\0{jobs}\0{columns}")
            }),
        }
    }
}

/// How the prompts of a configuration are put together.
#[derive(Debug, Default)]
struct Layout {
    /// The parts of the prompt before the line and of the one at its right end. No parts
    /// before the line means that starship is asked for its prompts as they are.
    parts: [Vec<Kind>; 2],
    /// For each part, the module that it is if the shell works out the text of that one.
    modules: [Vec<Option<Module>>; 2],
    /// The configuration that makes starship mark where the parts end.
    config: Option<PathBuf>,
    /// How the time of day is written, in the notation of `strftime`, if it can be foreseen.
    time_format: Option<CString>,
    /// The shortest time of a command that is shown; zero if it is not known, so that no
    /// time counts as too short to show.
    shown_from: Duration,
}

impl Layout {
    /// The layout that the configuration `text` asks for, and the text of the configuration
    /// that marks the parts. `None` if the text is not understood.
    fn of(text: &str) -> Option<(Layout, String)> {
        // A style can ask for the colors of the part before it, which a mark between the
        // two would take the place of.
        if text.contains("prev_fg") || text.contains("prev_bg") {
            return None;
        }
        let settings = Settings::read(text)?;
        let formats = [
            settings.text("format", "$all")?,
            settings.text("right_format", "")?,
        ];
        let parts = formats.map(format::parts);
        let separator = SEPARATOR.to_string();
        let mut marked = String::new();
        for (key, parts) in ["format", "right_format"].iter().zip(&parts) {
            let joined = toml::quoted(&parts.join(&separator));
            let _ = writeln!(marked, "{key} = {joined}");
        }
        // What the text says of the formats itself goes, last first, so that the places of
        // the others stay right.
        let mut rest = text.to_owned();
        let set = |path: &str| matches!(path, "format" | "right_format");
        let entries = settings.entries().iter().rev();
        for entry in entries.filter(|entry| set(&entry.path)) {
            rest.replace_range(entry.span.clone(), "");
        }
        marked.push_str(&rest);

        let time_format = match (
            settings.text("time.time_format", ""),
            settings.flag("time.use_12hr", false),
        ) {
            (Some(""), Some(false)) => Some("%T"),
            (Some(""), Some(true)) => Some("%r"),
            (format, _) => format,
        };
        // Starship can be told to show the time of another place, which the shell does
        // not work out. A table written in one line is not looked into.
        let local = settings.text("time.utc_time_offset", "local") == Some("local");
        let foreseeable = local && !settings.is_set("time");
        let shown_from = match settings.integer("cmd_duration.min_time", 2000) {
            Some(millis) if !settings.is_set("cmd_duration") => u64::try_from(millis).ok(),
            _ => None,
        };
        let module =
            |part: &&str| format::variable(part).and_then(|name| Module::of(name, &settings));
        let layout = Layout {
            modules: [0, 1].map(|side| parts[side].iter().map(module).collect()),
            parts: parts.map(|parts| parts.into_iter().map(Kind::of).collect()),
            config: None,
            time_format: time_format
                .filter(|_| foreseeable)
                .and_then(|format| CString::new(format).ok()),
            // With no time that is known, none counts as too short to show.
            shown_from: shown_from.map_or(Duration::ZERO, Duration::from_millis),
        };
        Some((layout, marked))
    }

    /// Whether starship is asked for its prompts as they are.
    fn is_plain(&self) -> bool {
        self.parts[0].is_empty()
    }
}

/// The value of `name` in `environment`.
fn lookup<'e>(environment: &'e [(OsString, OsString)], name: &str) -> Option<&'e OsStr> {
    let found = environment.iter().find(|(key, _)| key == name);
    found
        .map(|(_, value)| value.as_os_str())
        .filter(|value| !value.is_empty())
}

/// Writes `text` to `path` in one step, so that a starship that reads it sees all of it.
fn put(path: &Path, text: &str) -> io::Result<()> {
    if fs::read_to_string(path).is_ok_and(|there| there == text) {
        return Ok(());
    }
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let scratch = path.with_extension(format!("{}.tmp", std::process::id()));
    // The configuration may hold commands and names that its owner keeps to themselves.
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&scratch)?;
    file.write_all(text.as_bytes())?;
    drop(file);
    fs::rename(&scratch, path)
}

/// The file a configuration was read from, and what tells that it has changed.
#[derive(Debug, PartialEq, Eq)]
struct Source {
    path: Option<PathBuf>,
    stamp: Option<(SystemTime, u64)>,
}

impl Source {
    fn of(environment: &[(OsString, OsString)]) -> Source {
        let path = lookup(environment, "STARSHIP_CONFIG")
            .map(PathBuf::from)
            .or_else(|| {
                let home = lookup(environment, "HOME")?;
                Some(Path::new(home).join(".config/starship.toml"))
            });
        let stamp = path.as_ref().and_then(|path| {
            let about = fs::metadata(path).ok()?;
            Some((about.modified().ok()?, about.len()))
        });
        Source { path, stamp }
    }

    /// Reads the layout of the configuration. One that cannot be read or is not understood
    /// gives the layout that leaves the prompts to starship.
    fn layout(&self, environment: &[(OsString, OsString)]) -> Layout {
        let read = || {
            let path = self.path.as_ref()?;
            let text = match fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
                Err(_) => return None,
            };
            let (mut layout, marked) = Layout::of(&text)?;
            let cache = lookup(environment, "XDG_CACHE_HOME")
                .map(PathBuf::from)
                .or_else(|| Some(Path::new(lookup(environment, "HOME")?).join(".cache")))?;
            let mut hasher = std::hash::DefaultHasher::new();
            path.hash(&mut hasher);
            let name = format!("ponsh/starship-{:016x}.toml", hasher.finish());
            let config = cache.join(name);
            put(&config, &marked).ok()?;
            layout.config = Some(config);
            Some(layout)
        };
        read().unwrap_or_default()
    }
}

/// The seconds since the epoch at `time`.
fn seconds(time: SystemTime) -> i64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
}

/// What starship was asked to draw prompts for.
#[derive(Debug)]
struct Asked {
    /// What the drawing of each part of the two prompts is kept under.
    keys: [Vec<Option<String>>; 2],
    /// What the modules show whose text the shell works out, for each part.
    shown: [Vec<Option<Shown>>; 2],
    /// When starship was asked.
    at: SystemTime,
}

/// Prompts that starship is drawing.
#[derive(Debug)]
pub struct Awaited {
    /// The prompts still being drawn.
    pending: [Option<Pending>; 2],
    /// The prompts that are there.
    texts: [Option<String>; 2],
    asked: Asked,
}

impl Awaited {
    fn side(&mut self) -> Option<usize> {
        self.pending.iter().position(Option::is_some)
    }

    /// The descriptor that can be read when more of the prompts has arrived; none once all
    /// of them are there.
    #[must_use]
    pub fn fd(&self) -> Option<Fd> {
        self.pending.iter().flatten().next().map(Pending::fd)
    }

    /// Reads what has arrived, which is waited for if nothing has. Returns whether the
    /// prompts are all there.
    ///
    /// # Errors
    ///
    /// Returns the system's error if a pipe cannot be read, and an error if starship
    /// failed or wrote nothing.
    pub fn read(&mut self) -> io::Result<bool> {
        let Some(side) = self.side() else {
            return Ok(true);
        };
        let read = self.pending[side].as_mut().map(Pending::read).transpose()?;
        if let Some(Some(text)) = read {
            self.texts[side] = Some(text);
            self.pending[side] = None;
        }
        Ok(self.side().is_none())
    }

    /// Waits for the prompts, but no longer than `limit`; with no time at all, takes what
    /// has arrived. Returns whether they are all there.
    ///
    /// # Errors
    ///
    /// As [`Awaited::read`].
    pub fn wait(&mut self, limit: Duration) -> io::Result<bool> {
        let end = Instant::now() + limit;
        while let Some(fd) = self.fd() {
            let left = end.saturating_duration_since(Instant::now());
            match ponsh_sys::wait_readable(&[fd], Some(left)) {
                Ok(ready) if ready[0] => {
                    self.read()?;
                }
                Ok(_) => return Ok(false),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(true)
    }
}

/// Draws the prompts of starship from what starship drew before.
#[derive(Debug, Default)]
pub struct Slotted {
    /// What the layout was read from.
    source: Option<Source>,
    layout: Layout,
    /// What parts were drawn as: by the prompt, the place of the part in it, and what the
    /// drawing depends on.
    known: HashMap<(usize, usize, String), String>,
    /// What the parts were drawn as last.
    latest: [Vec<String>; 2],
    /// What stands before and after the time of day, by the prompt and the place in it.
    clocks: HashMap<(usize, usize), (String, String)>,
    /// What stands before and after the text that the shell works out for a module: by
    /// the prompt, the place in it, and which of the surroundings of the module.
    frames: HashMap<(usize, usize, u8), (String, String)>,
    /// Where starship drew a part otherwise than the shell worked out: by the prompt, the
    /// place in it, and what the drawing is kept under. What the shell works out is not
    /// used there, until it is found in a drawing again.
    strayed: HashSet<(usize, usize, String)>,
}

impl Slotted {
    /// Asks `program`, which is starship, for the prompts that go with `facts`.
    ///
    /// # Errors
    ///
    /// Returns the system's error if the program cannot be started.
    pub fn request(&mut self, program: &OsStr, facts: &Facts<'_>) -> io::Result<Awaited> {
        let asked = self.ask(facts);
        let config = self.layout.config.as_deref();
        let left = crate::request(program, Part::Main, facts, config)?;
        // Without a layout, only starship knows whether there is a prompt at the right.
        let right = if self.layout.is_plain() || !self.layout.parts[1].is_empty() {
            Some(crate::request(program, Part::Right, facts, config)?)
        } else {
            None
        };
        Ok(Awaited {
            pending: [Some(left), right],
            texts: [None, None],
            asked,
        })
    }

    /// Reads the configuration again if it has changed, and works out what the parts of
    /// the prompts for `facts` are kept under.
    fn ask(&mut self, facts: &Facts<'_>) -> Asked {
        let source = Source::of(facts.environment);
        // Without the configuration that marks the parts, starship would draw the prompt
        // of no configuration at all.
        let config = self.layout.config.as_ref();
        let gone = config.is_some_and(|config| !config.exists());
        if gone || self.source.as_ref() != Some(&source) {
            self.layout = source.layout(facts.environment);
            self.source = Some(source);
            self.forget();
        }
        let directory = lookup(facts.environment, "PWD").unwrap_or_default();
        let directory = directory.to_string_lossy();
        let shown_from = self.layout.shown_from;
        let keys = [0, 1].map(|side| {
            let parts = self.layout.parts[side].iter();
            parts
                .map(|kind| kind.key(facts, &directory, shown_from))
                .collect()
        });
        // Where the shell is, is looked at only if a module needs it.
        let mut scene = None;
        let shown = [0, 1].map(|side| {
            let modules = self.layout.modules[side].iter();
            modules
                .map(|module| {
                    let module = module.as_ref()?;
                    let scene = scene.get_or_insert_with(|| Scene::of(facts.environment));
                    module.shown(scene, facts)
                })
                .collect()
        });
        Asked {
            keys,
            shown,
            at: SystemTime::now(),
        }
    }

    fn forget(&mut self) {
        self.known.clear();
        self.latest = Default::default();
        self.clocks.clear();
        self.frames.clear();
        self.strayed.clear();
    }

    /// The prompts as starship is going to draw them, if every part of them was drawn
    /// before under what it depends on now.
    #[must_use]
    pub fn foreseen(&self, awaited: &Awaited) -> Option<Drawn> {
        self.put_together(&awaited.asked, |_, _| None)
    }

    /// The prompts with the parts that cannot be foreseen as they were drawn last. `None`
    /// if the prompts are not drawn in parts.
    #[must_use]
    pub fn guessed(&self, awaited: &Awaited) -> Option<Drawn> {
        let asked = &awaited.asked;
        self.put_together(asked, |side, index| {
            let roughly = self.roughly(asked, side, index);
            roughly.or_else(|| Some(self.latest[side].get(index).cloned().unwrap_or_default()))
        })
    }

    /// Puts the prompts together from what is known of their parts, and from `otherwise`
    /// for the others.
    fn put_together(
        &self,
        asked: &Asked,
        otherwise: impl Fn(usize, usize) -> Option<String>,
    ) -> Option<Drawn> {
        if self.layout.is_plain() {
            return None;
        }
        let now = seconds(SystemTime::now());
        let mut texts = [String::new(), String::new()];
        for (side, text) in texts.iter_mut().enumerate() {
            let kinds = &self.layout.parts[side];
            let keys = &asked.keys[side];
            if keys.len() != kinds.len() {
                return None;
            }
            for (index, (kind, key)) in kinds.iter().zip(keys).enumerate() {
                if let Some(drawn) = self.framed(asked, side, index) {
                    text.push_str(&drawn);
                    continue;
                }
                let known = match kind {
                    Kind::Time => self
                        .time(side, index, now)
                        .or_else(|| self.latest[side].get(index).cloned()),
                    _ => key
                        .as_ref()
                        .and_then(|key| self.known.get(&(side, index, key.clone())))
                        .cloned(),
                };
                text.push_str(&known.or_else(|| otherwise(side, index))?);
            }
        }
        let [left, right] = texts;
        Some(Drawn { left, right })
    }

    /// Where the part at `index` was drawn for `asked`, as a place to stray at.
    fn spot(asked: &Asked, side: usize, index: usize) -> (usize, usize, String) {
        let key = asked.keys[side].get(index).cloned().flatten();
        (side, index, key.unwrap_or_default())
    }

    /// What the shell worked out for the part at `index`, unless starship drew that part
    /// otherwise the last time.
    fn worked_out<'a>(&self, asked: &'a Asked, side: usize, index: usize) -> Option<&'a Shown> {
        let shown = asked.shown[side].get(index)?.as_ref()?;
        (!self.strayed.contains(&Self::spot(asked, side, index))).then_some(shown)
    }

    /// The part of a module whose text the shell has worked out, as starship draws it.
    fn framed(&self, asked: &Asked, side: usize, index: usize) -> Option<String> {
        match self.worked_out(asked, side, index)? {
            Shown::Nothing => Some(String::new()),
            Shown::Text { text, frame } => {
                let (before, after) = self.frames.get(&(side, index, *frame))?;
                Some(format!("{before}{text}{after}"))
            }
        }
    }

    /// The part of a module whose text the shell has worked out, in surroundings that the
    /// module had for a text of another kind: nearer to what starship is going to draw
    /// than what it drew last.
    fn roughly(&self, asked: &Asked, side: usize, index: usize) -> Option<String> {
        let Shown::Text { text, .. } = self.worked_out(asked, side, index)? else {
            return None;
        };
        let (before, after) =
            (0..=u8::MAX).find_map(|frame| self.frames.get(&(side, index, frame)))?;
        Some(format!("{before}{text}{after}"))
    }

    /// Compares what the shell worked out for a part with the `field` that starship drew,
    /// and keeps what stands around the text.
    fn learn(&mut self, asked: &Asked, side: usize, index: usize, field: &str) {
        let Some(shown) = asked.shown[side].get(index).and_then(Option::as_ref) else {
            return;
        };
        let spot = Self::spot(asked, side, index);
        let around = match shown {
            Shown::Nothing => field.is_empty().then_some(None),
            Shown::Text { text, frame } => own::around(field, text).map(|(before, after)| {
                Some(((side, index, *frame), (before.to_owned(), after.to_owned())))
            }),
        };
        match around {
            Some(frame) => {
                self.strayed.remove(&spot);
                self.frames.extend(frame);
            }
            None => {
                self.strayed.insert(spot);
            }
        }
    }

    /// The part that shows the time of day, at `now`.
    fn time(&self, side: usize, index: usize, now: i64) -> Option<String> {
        let (before, after) = self.clocks.get(&(side, index))?;
        let time = ponsh_sys::format_time(self.layout.time_format.as_ref()?, now)?;
        Some(format!("{before}{}{after}", String::from_utf8_lossy(&time)))
    }

    /// Takes the prompts that starship drew, which have all arrived, and keeps what their
    /// parts were drawn as.
    pub fn confirm(&mut self, awaited: Awaited) -> Drawn {
        let Awaited { texts, asked, .. } = awaited;
        self.take(&asked, texts.map(Option::unwrap_or_default))
    }

    /// Keeps what the parts of `texts`, which starship drew for `asked`, were drawn as, and
    /// returns the prompts without the marks between their parts.
    fn take(&mut self, asked: &Asked, texts: [String; 2]) -> Drawn {
        let keys = &asked.keys;
        let now = seconds(SystemTime::now());
        let mut drawn = [String::new(), String::new()];
        for (side, text) in texts.into_iter().enumerate() {
            let kinds = self.layout.parts[side].clone();
            let fields: Vec<&str> = text.split(SEPARATOR).collect();
            if kinds.is_empty() || keys[side].len() != kinds.len() {
                // Asked as it is, or under a layout that is gone.
                drawn[side] = text.replace(SEPARATOR, "");
                continue;
            }
            if fields.len() != kinds.len() {
                // Starship did not mark the parts as it was thought to: from here on its
                // prompts are taken as they are.
                self.layout = Layout::default();
                self.forget();
                drawn[side] = text.replace(SEPARATOR, "");
                continue;
            }
            for (index, ((kind, key), field)) in
                kinds.iter().zip(&keys[side]).zip(&fields).enumerate()
            {
                if let Some(key) = key {
                    self.known
                        .insert((side, index, key.clone()), (*field).to_owned());
                }
                if *kind == Kind::Time {
                    self.learn_time(side, index, field, seconds(asked.at), now);
                }
                self.learn(asked, side, index, field);
            }
            self.latest[side] = fields.iter().map(|field| (*field).to_owned()).collect();
            drawn[side] = fields.concat();
        }
        if self.known.len() > MOST {
            self.known.clear();
        }
        if self.strayed.len() > MOST {
            self.strayed.clear();
        }
        let [left, right] = drawn;
        Drawn { left, right }
    }

    /// Finds the time of day in `field`, which starship drew between `asked` and `now`,
    /// and keeps what stands around it.
    fn learn_time(&mut self, side: usize, index: usize, field: &str, asked: i64, now: i64) {
        let around = self.layout.time_format.as_ref().and_then(|format| {
            (asked - 1..=now + 1).find_map(|second| {
                let time = String::from_utf8(ponsh_sys::format_time(format, second)?).ok()?;
                let (before, after) = own::around(field, &time)?;
                Some((before.to_owned(), after.to_owned()))
            })
        });
        match around {
            Some(around) => self.clocks.insert((side, index), around),
            None => self.clocks.remove(&(side, index)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A home directory with a configuration of starship in it.
    struct Home {
        directory: tempfile::TempDir,
        environment: Vec<(OsString, OsString)>,
    }

    impl Home {
        fn new(config: Option<&str>) -> Home {
            let directory = tempfile::tempdir().expect("a scratch directory");
            let home = Home {
                environment: vec![
                    ("HOME".into(), directory.path().into()),
                    ("PWD".into(), "/work".into()),
                ],
                directory,
            };
            if let Some(config) = config {
                home.configure(config);
            }
            home
        }

        fn configure(&self, config: &str) {
            let path = self.directory.path().join(".config/starship.toml");
            fs::create_dir_all(path.parent().expect("the file is in a directory"))
                .expect("the scratch directory is writable");
            fs::write(path, config).expect("the scratch directory is writable");
        }

        fn enter(&mut self, directory: &str) {
            self.environment[1].1 = directory.into();
        }

        fn go(&mut self, directory: &Path) {
            self.environment[1].1 = directory.into();
        }

        fn facts(&self, status: i32) -> Facts<'_> {
            Facts {
                status,
                pipestatus: &[],
                duration: None,
                jobs: 0,
                columns: 80,
                environment: &self.environment,
            }
        }
    }

    fn drawn(left: &str, right: &str) -> Drawn {
        Drawn {
            left: left.to_owned(),
            right: right.to_owned(),
        }
    }

    /// What starship writes for the parts in `fields`.
    fn marked(fields: &[&str]) -> String {
        fields.join(&SEPARATOR.to_string())
    }

    fn foreseen(slotted: &Slotted, asked: &Asked) -> Option<Drawn> {
        slotted.put_together(asked, |_, _| None)
    }

    const CONFIG: &str = "format = '[top](bold) $directory$git_branch$cmd_duration$character'\nright_format = '$jobs'\n";

    #[test]
    fn a_prompt_is_foreseen_from_the_parts_drawn_before() {
        let mut home = Home::new(Some(CONFIG));
        let mut slotted = Slotted::default();

        let asked = slotted.ask(&home.facts(0));
        assert_eq!(foreseen(&slotted, &asked), None);
        let texts = [
            marked(&["top", " ", "/work ", "main ", "", "> "]),
            marked(&[""]),
        ];
        assert_eq!(slotted.take(&asked, texts), drawn("top /work main > ", ""));

        // The same again is known.
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(
            foreseen(&slotted, &asked),
            Some(drawn("top /work main > ", ""))
        );

        // The mark of a command that failed has not been drawn yet. Until it is, the mark
        // of before is the best guess.
        let asked = slotted.ask(&home.facts(1));
        assert_eq!(foreseen(&slotted, &asked), None);
        let guessed = slotted.put_together(&asked, |side, index| {
            Some(slotted.latest[side].get(index).cloned().unwrap_or_default())
        });
        assert_eq!(guessed, Some(drawn("top /work main > ", "")));
        let texts = [
            marked(&["top", " ", "/work ", "main ", "", "! "]),
            marked(&[""]),
        ];
        assert_eq!(slotted.take(&asked, texts), drawn("top /work main ! ", ""));

        // Another directory has its own parts; the mark is known there too.
        home.enter("/other");
        let asked = slotted.ask(&home.facts(1));
        assert_eq!(foreseen(&slotted, &asked), None);
        let texts = [
            marked(&["top", " ", "/other ", "", "", "! "]),
            marked(&[""]),
        ];
        assert_eq!(slotted.take(&asked, texts), drawn("top /other ! ", ""));
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(foreseen(&slotted, &asked), Some(drawn("top /other > ", "")));
        home.enter("/work");
        let asked = slotted.ask(&home.facts(1));
        assert_eq!(
            foreseen(&slotted, &asked),
            Some(drawn("top /work main ! ", ""))
        );

        // How long a long command ran is not foreseen, and neither is a count of jobs
        // that has not been seen.
        let mut facts = home.facts(0);
        facts.duration = Some(Duration::from_secs(3));
        let asked = slotted.ask(&facts);
        assert_eq!(foreseen(&slotted, &asked), None);
        let mut facts = home.facts(0);
        facts.jobs = 2;
        let asked = slotted.ask(&facts);
        assert_eq!(foreseen(&slotted, &asked), None);
        let texts = [
            marked(&["top", " ", "/work ", "main ", "", "> "]),
            marked(&["2 jobs"]),
        ];
        assert_eq!(
            slotted.take(&asked, texts),
            drawn("top /work main > ", "2 jobs")
        );
        let asked = slotted.ask(&facts);
        assert_eq!(
            foreseen(&slotted, &asked),
            Some(drawn("top /work main > ", "2 jobs"))
        );
    }

    #[test]
    fn the_time_of_day_is_written_by_the_shell() {
        let first = Home::new(Some(
            "format = '$time$character'\n[time]\ndisabled = false\ntime_format = '%Y-%m-%d'\n",
        ));
        let mut slotted = Slotted::default();
        let asked = slotted.ask(&first.facts(0));
        let format = CString::new("%Y-%m-%d").expect("no NUL in it");
        let today = ponsh_sys::format_time(&format, seconds(SystemTime::now()));
        let today = String::from_utf8(today.expect("the time can be written")).expect("digits");
        let texts = [marked(&[&format!("at <{today}> "), "> "]), String::new()];
        slotted.take(&asked, texts);
        let asked = slotted.ask(&first.facts(0));
        assert_eq!(
            foreseen(&slotted, &asked),
            Some(drawn(&format!("at <{today}> > "), ""))
        );
        let long_ago = slotted.time(0, 0, 86400 * 365).expect("the time is known");
        assert!(long_ago.starts_with("at <197"), "{long_ago:?}");

        // The digits of a color are not taken for the time.
        let year = &today[..4];
        let home = Home::new(Some("format = '$time'\n[time]\ntime_format = '%Y'\n"));
        let mut colored = Slotted::default();
        let asked = colored.ask(&home.facts(0));
        let field = format!("\x1b[1;{year}m{year}\x1b[0m");
        colored.take(&asked, [field.clone(), String::new()]);
        assert_eq!(foreseen(&colored, &asked), Some(drawn(&field, "")));
        assert_eq!(
            colored
                .clocks
                .get(&(0, 0))
                .map(|(before, _)| before.as_str()),
            Some(format!("\x1b[1;{year}m").as_str())
        );

        // Settings in a table of one line are not read, so nothing is taken from them.
        let home = Home::new(Some(
            "format = '$time$cmd_duration'\ntime = { time_format = '%R' }\ncmd_duration = { min_time = 500 }\n",
        ));
        let mut opaque = Slotted::default();
        let mut facts = home.facts(0);
        facts.duration = Some(Duration::from_millis(1));
        let asked = opaque.ask(&facts);
        assert_eq!(opaque.layout.time_format, None);
        assert_eq!(asked.keys[0][1], None);

        // A time that is not found is shown as it was drawn last.
        let asked = slotted.ask(&first.facts(0));
        let texts = [marked(&["soon ", "> "]), String::new()];
        slotted.take(&asked, texts);
        assert_eq!(foreseen(&slotted, &asked), Some(drawn("soon > ", "")));
    }

    #[test]
    fn the_shell_works_out_the_text_of_some_modules() {
        let mut home = Home::new(Some(
            "format = '$directory$git_branch$rust$cmd_duration$character'\n[cmd_duration]\nmin_time = 500\n",
        ));
        // Git looks above the directory itself, not above a link to it.
        let base = home
            .directory
            .path()
            .canonicalize()
            .expect("the directory is there");
        home.environment[0].1 = base.clone().into();
        let work = base.join("work");
        let other = base.join("a/b/c/other");
        for directory in [&work, &other] {
            fs::create_dir_all(directory.join(".git")).expect("the scratch directory is writable");
        }
        let checkout = |directory: &Path, branch: &str| {
            fs::write(
                directory.join(".git/HEAD"),
                format!("ref: refs/heads/{branch}\n"),
            )
            .expect("the scratch directory is writable");
        };
        checkout(&work, "main");
        checkout(&other, "topic");
        home.go(&work);
        let mut slotted = Slotted::default();
        let asked = slotted.ask(&home.facts(0));
        let fields = ["in <work> ", "on [main] ", "rust ", "", "> "];
        slotted.take(&asked, [marked(&fields), String::new()]);

        // Another branch is checked out: the shell reads its name, and what else was
        // drawn in this directory stays.
        checkout(&work, "fix/it");
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(
            foreseen(&slotted, &asked),
            Some(drawn("in <work> on [fix/it] rust > ", ""))
        );

        // A command that took its time.
        let mut facts = home.facts(0);
        facts.duration = Some(Duration::from_millis(61_500));
        let asked = slotted.ask(&facts);
        assert_eq!(
            foreseen(&slotted, &asked),
            None,
            "the time has not been drawn yet"
        );
        let fields = ["in <work> ", "on [fix/it] ", "rust ", "took 1m1s ", "> "];
        slotted.take(&asked, [marked(&fields), String::new()]);
        facts.duration = Some(Duration::from_millis(3000));
        let asked = slotted.ask(&facts);
        assert_eq!(
            foreseen(&slotted, &asked),
            Some(drawn("in <work> on [fix/it] rust took 3s > ", ""))
        );

        // A directory that has not been seen: its name and its branch are right at once,
        // and the rest is guessed.
        home.go(&other);
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(foreseen(&slotted, &asked), None);
        let guessed = slotted.put_together(&asked, |side, index| {
            Some(slotted.latest[side].get(index).cloned().unwrap_or_default())
        });
        assert_eq!(guessed, Some(drawn("in <other> on [topic] rust > ", "")));

        // Starship draws something where the shell thought there was nothing: in that
        // directory the shell does not say what the part shows.
        let plain = base.join("plain");
        fs::create_dir_all(&plain).expect("the scratch directory is writable");
        home.go(&plain);
        let asked = slotted.ask(&home.facts(0));
        let fields = ["in <~/plain> ", "on [elsewhere] ", "", "", "> "];
        slotted.take(&asked, [marked(&fields), String::new()]);
        assert_eq!(slotted.strayed.len(), 1);
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(
            foreseen(&slotted, &asked),
            Some(drawn("in <~/plain> on [elsewhere] > ", ""))
        );

        // A text that starship wrote otherwise is not put into its surroundings again.
        home.go(&work);
        let asked = slotted.ask(&home.facts(0));
        let fields = ["in <somewhere else> ", "on [fix/it] ", "rust ", "", "> "];
        slotted.take(&asked, [marked(&fields), String::new()]);
        assert_eq!(slotted.strayed.len(), 2);
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(
            foreseen(&slotted, &asked),
            Some(drawn("in <somewhere else> on [fix/it] rust > ", ""))
        );
        // Elsewhere the surroundings are still good.
        home.go(&other);
        let asked = slotted.ask(&home.facts(0));
        let guessed =
            slotted.put_together(&asked, |side, index| slotted.roughly(&asked, side, index));
        assert_eq!(guessed, None, "the part of rust has not been drawn here");
        assert_eq!(slotted.framed(&asked, 0, 0).as_deref(), Some("in <other> "));
        // And where starship strayed, it is followed again once it agrees.
        home.go(&work);
        let asked = slotted.ask(&home.facts(0));
        let fields = ["in <work> ", "on [fix/it] ", "rust ", "", "> "];
        slotted.take(&asked, [marked(&fields), String::new()]);
        assert_eq!(slotted.strayed.len(), 1);
    }

    #[test]
    fn a_configuration_that_changes_is_read_again() {
        let home = Home::new(Some("format = '$directory$character'\n"));
        let mut slotted = Slotted::default();
        let asked = slotted.ask(&home.facts(0));
        slotted.take(&asked, [marked(&["/work", "> "]), String::new()]);
        let config = slotted
            .layout
            .config
            .clone()
            .expect("a configuration is written");
        let written = fs::read_to_string(&config).expect("the configuration can be read");
        let first = written.lines().next().expect("it has lines");
        assert_eq!(first, r#"format = "$directory\u001f$character""#);
        assert_eq!(written.matches("format =").count(), 2, "{written}");

        home.configure(
            "# another\nformat = '$character'\nright_format = '$time'\n[time]\nutc_time_offset = '+9'\n",
        );
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(asked.keys[0].len(), 1);
        assert_eq!(foreseen(&slotted, &asked), None);
        assert_eq!(
            slotted.layout.time_format, None,
            "the time of another place"
        );
        let written = fs::read_to_string(&config).expect("the configuration can be read");
        assert!(written.contains("utc_time_offset"), "{written}");

        // The configuration with the marks is written again if it is gone.
        fs::remove_file(&config).expect("the file is there");
        slotted.ask(&home.facts(0));
        let again = fs::read_to_string(&config).expect("the configuration is written again");
        assert_eq!(again, written);
        let mode = fs::metadata(&config)
            .expect("the file is there")
            .permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o600
        );
    }

    #[test]
    fn prompts_that_are_not_understood_are_left_to_starship() {
        // No configuration: the prompt is all of the modules, as one part.
        let home = Home::new(None);
        let mut slotted = Slotted::default();
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(asked.keys[0].len(), 1);
        assert_eq!(
            slotted.take(&asked, ["all of it> ".to_owned(), String::new()]),
            drawn("all of it> ", "")
        );
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(foreseen(&slotted, &asked), Some(drawn("all of it> ", "")));

        // A configuration that is not TOML: starship says so itself, and draws.
        let home = Home::new(Some("format = 'open\n"));
        let mut slotted = Slotted::default();
        let asked = slotted.ask(&home.facts(0));
        assert!(slotted.layout.is_plain());
        assert_eq!(slotted.layout.config, None);
        assert_eq!(foreseen(&slotted, &asked), None);
        assert_eq!(
            slotted.take(&asked, ["plain> ".to_owned(), "right".to_owned()]),
            drawn("plain> ", "right")
        );

        // Styles that take their colors from the part before.
        let home = Home::new(Some("format = '[a](bg:red)[b](fg:prev_bg)$character'\n"));
        let mut slotted = Slotted::default();
        slotted.ask(&home.facts(0));
        assert!(slotted.layout.is_plain());

        // A starship that does not mark the parts as asked.
        let home = Home::new(Some("format = '$directory$character'\n"));
        let mut slotted = Slotted::default();
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(
            slotted.take(&asked, ["/work> ".to_owned(), String::new()]),
            drawn("/work> ", "")
        );
        assert!(slotted.layout.is_plain());
        let asked = slotted.ask(&home.facts(0));
        assert_eq!(foreseen(&slotted, &asked), None);
    }
}
