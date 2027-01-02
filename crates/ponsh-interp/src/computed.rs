//! Variables the shell works out only when they are read.
//!
//! None of them is in the table of variables, and nothing about them is asked of the system
//! or copied until a script names one. A variable of the same name in the table, such as one
//! that a function made local, comes before them.
//!
//! Others, such as `BASHPID` and `LINENO`, are always computed, also if the table has a variable
//! of that name: [`Shell::lookup`] and [`Shell::dynamic_array`] know them. What is here about
//! those is how `declare -p` shows them. `SECONDS` and `RANDOM`, which a script can assign, are in
//! [`crate::live`].

use std::collections::BTreeMap;

use ponsh_expand::arith::{self, ArithError};

use crate::builtins::directory_stack;
use crate::shell::Shell;
use crate::util::{Bytes, int_bytes};
use crate::vars::{Value, Var};

/// A variable of this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Computed {
    /// `BASH_ARGC`: how many arguments the shell was given.
    ArgumentCount,
    /// `BASH_ARGV`: the arguments of the shell, the last one first.
    Arguments,
    /// `BASH_EXECUTION_STRING`: the argument of `-c`.
    CommandText,
    /// `DIRSTACK`: what `dirs` lists.
    Directories,
    /// `GROUPS`: the groups the user is in.
    Groups,
}

impl Computed {
    /// All of them, in the order of their names.
    const ALL: [(&str, Computed); 5] = [
        ("BASH_ARGC", Computed::ArgumentCount),
        ("BASH_ARGV", Computed::Arguments),
        ("BASH_EXECUTION_STRING", Computed::CommandText),
        ("DIRSTACK", Computed::Directories),
        ("GROUPS", Computed::Groups),
    ];

    /// Whether `name` may be one of them. This is asked for every name that is not in the table,
    /// so it looks at no more than the first letter.
    #[inline]
    fn may_be(name: &str) -> bool {
        matches!(name.as_bytes().first(), Some(b'B' | b'D' | b'G'))
    }

    fn named(name: &str) -> Option<Computed> {
        Some(match name {
            "BASH_ARGC" => Computed::ArgumentCount,
            "BASH_ARGV" => Computed::Arguments,
            "BASH_EXECUTION_STRING" => Computed::CommandText,
            "DIRSTACK" => Computed::Directories,
            "GROUPS" => Computed::Groups,
            _ => return None,
        })
    }

    /// Whether it is an array, and not a string.
    pub(crate) fn is_array(self) -> bool {
        self != Computed::CommandText
    }

    /// Whether a function can have a variable of its own with this name.
    pub(crate) fn can_be_local(self) -> bool {
        matches!(self, Computed::CommandText | Computed::Directories)
    }

    /// Whether an assignment to one of its elements has an effect.
    pub(crate) fn takes_elements(self) -> bool {
        self == Computed::Directories
    }

    /// Whether `unset` takes it away.
    fn can_be_unset(self) -> bool {
        !matches!(self, Computed::ArgumentCount | Computed::Arguments)
    }

    /// Whether its value never changes, so that it can become a variable like any other.
    pub(crate) fn is_constant(self) -> bool {
        matches!(self, Computed::CommandText | Computed::Groups)
    }
}

/// What bash says that a variable which is always computed is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nature {
    Plain,
    Integer,
    Readonly,
    Array,
}

impl Nature {
    /// That of the variable `name`, if it is always computed.
    fn of(name: &str) -> Option<Nature> {
        Some(match name {
            "BASH_COMMAND" | "BASH_SUBSHELL" | "EPOCHREALTIME" | "EPOCHSECONDS" | "LINENO"
            | "_" => Nature::Plain,
            "BASHPID" | "HISTCMD" | "RANDOM" | "SECONDS" | "SRANDOM" => Nature::Integer,
            "BASHOPTS" | "SHELLOPTS" => Nature::Readonly,
            "BASH_LINENO" | "BASH_SOURCE" | "FUNCNAME" | "PIPESTATUS" => Nature::Array,
            _ => return None,
        })
    }
}

impl Shell {
    /// The variable `name` with the value it has now, if it is one that is always computed. A
    /// variable of a function, or one that was given a value after `unset`, is none.
    pub(crate) fn always_computed(&self, name: &str) -> Option<Var> {
        let nature = Nature::of(name)?;
        let is_computed = match name {
            "RANDOM" | "SECONDS" => self.vars.is_live(name),
            _ => {
                !self.vars.hides_global(name) && !self.unset_names.iter().any(|unset| unset == name)
            }
        };
        if !is_computed {
            return None;
        }
        // The table has the attributes that a script gave it.
        let mut var = self.vars.get(name).cloned().unwrap_or_default();
        var.integer |= nature == Nature::Integer;
        var.readonly |= nature == Nature::Readonly;
        var.value = if nature == Nature::Array {
            let elements = self.dynamic_array(name).unwrap_or_default();
            Some(Value::Indexed((0..).zip(elements).collect()))
        } else {
            self.lookup(name)
                .map(|text| Value::Scalar(text.into_owned()))
        };
        // Outside functions there are no names, and not even a list of none.
        var.bare = name == "FUNCNAME" && self.call_stack.is_empty();
        Some(var)
    }

    /// Notes that the global variable `name` is unset, if it is one that is always computed.
    pub(crate) fn note_unset(&mut self, name: &str) {
        if Nature::of(name).is_some()
            && !self.vars.hides_global(name)
            && !self.unset_names.iter().any(|unset| unset == name)
        {
            self.unset_names.push(name.to_owned());
        }
    }

    /// The computed variable that `name` stands for now, if it does.
    #[inline]
    pub(crate) fn computed(&self, name: &str) -> Option<Computed> {
        if Computed::may_be(name) {
            self.find_computed(name)
        } else {
            None
        }
    }

    /// Kept apart from [`Shell::computed`], whose callers are to stay as short as they are.
    #[cold]
    #[inline(never)]
    fn find_computed(&self, name: &str) -> Option<Computed> {
        let computed = Computed::named(name)?;
        let there = computed != Computed::CommandText || self.command_text.is_some();
        (there && !self.forgotten.contains(&computed) && self.vars.get(name).is_none())
            .then_some(computed)
    }

    /// The value of `computed` as a string: an array stands for its element zero.
    #[cold]
    #[inline(never)]
    pub(crate) fn computed_scalar(&self, computed: Computed) -> Option<Bytes> {
        self.computed_values(computed).into_iter().next()
    }

    /// The names of the computed variables that start with `prefix`.
    pub(crate) fn computed_names<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a str> {
        Computed::ALL
            .into_iter()
            .map(|(name, _)| name)
            .filter(move |name| name.starts_with(prefix) && self.computed(name).is_some())
    }

    /// The elements of `computed`, or the one value of a string.
    #[inline(never)]
    pub(crate) fn computed_values(&self, computed: Computed) -> Vec<Bytes> {
        match computed {
            Computed::ArgumentCount => match self.first_arguments() {
                Some(arguments) => {
                    vec![int_bytes(
                        i64::try_from(arguments.len()).unwrap_or(i64::MAX),
                    )]
                }
                None => Vec::new(),
            },
            Computed::Arguments => self.first_arguments().unwrap_or_default().to_vec(),
            Computed::CommandText => self.command_text.iter().cloned().collect(),
            Computed::Directories => directory_stack(self),
            Computed::Groups => ponsh_sys::groups()
                .into_iter()
                .map(|group| int_bytes(i64::from(group)))
                .collect(),
        }
    }

    /// The arguments of the shell, the last one first. As in bash, they are the positional
    /// parameters at the time something outside a function first asks; `None` before that.
    fn first_arguments(&self) -> Option<&[Bytes]> {
        if !self.call_stack.is_empty() {
            return self.first_arguments.get().map(Vec::as_slice);
        }
        let arguments = || self.positional.iter().rev().cloned().collect();
        Some(self.first_arguments.get_or_init(arguments))
    }

    /// Runs `expand`, which stands for something that a subshell does: what it asks for is not
    /// yet asked for afterwards.
    pub(crate) fn as_subshell<T>(&mut self, expand: impl FnOnce(&mut Self) -> T) -> T {
        let asked = self.first_arguments.get().is_some();
        let reads = self.live.reads();
        let result = expand(self);
        self.live.restore(reads);
        if !asked {
            self.first_arguments.take();
        }
        result
    }

    /// Carries out the assignment of `value` to `computed` or to its element `subscript`.
    /// Only the directories on the stack can be changed: as in bash, any other assignment is
    /// without effect, and no error.
    pub(crate) fn assign_computed(
        &mut self,
        computed: Computed,
        subscript: Option<&[u8]>,
        mut value: Bytes,
        append: bool,
    ) -> Result<(), ArithError> {
        let (Computed::Directories, Some(subscript)) = (computed, subscript) else {
            return Ok(());
        };
        let index = self.index(subscript)?;
        // The current directory is the first element, and the stack has its top at the end.
        let length = self.dir_stack.len();
        let index = usize::try_from(index)
            .ok()
            .or_else(|| (length + 1).checked_sub(usize::try_from(index.unsigned_abs()).ok()?));
        let place = index
            .filter(|&index| index > 0)
            .and_then(|index| length.checked_sub(index));
        if let Some(directory) = place.and_then(|place| self.dir_stack.get_mut(place)) {
            if append {
                directory.append(&mut value);
            } else {
                *directory = value;
            }
        }
        Ok(())
    }

    /// Carries out the assignment of a list to `computed`, one element after the other.
    pub(crate) fn assign_computed_elements(
        &mut self,
        computed: Computed,
        items: Vec<(Option<Bytes>, Bytes)>,
    ) -> Result<(), ArithError> {
        let mut next: i64 = 0;
        for (key, value) in items {
            let index = match key {
                Some(key) => arith::eval_text(&key, self)?,
                None => next,
            };
            self.assign_computed(computed, Some(&int_bytes(index)), value, false)?;
            next = index.saturating_add(1);
        }
        Ok(())
    }

    /// Puts the value that the variable `name` has now into the table, as the start of a
    /// variable like any other.
    pub(crate) fn settle_computed(&mut self, name: &str, computed: Computed) {
        let mut values = self.computed_values(computed);
        let value = if computed.is_array() {
            Value::Indexed((0..).zip(values).collect::<BTreeMap<_, _>>())
        } else {
            Value::Scalar(values.pop().unwrap_or_default())
        };
        self.vars.entry(name).value = Some(value);
    }

    /// Notes that the variable `name` is unset, so that it is not computed any more. An error
    /// is that it cannot be.
    pub(crate) fn forget_computed(&mut self, name: &str) -> Result<(), ArithError> {
        let Some(computed) = Computed::named(name) else {
            return Ok(());
        };
        if self.computed(name).is_none() && self.vars.in_scope() {
            // It is a variable of a function that goes, and not this one.
            return Ok(());
        }
        if !computed.can_be_unset() {
            return Err(ArithError::new(format!("{name}: cannot unset")));
        }
        self.forgotten.push(computed);
        Ok(())
    }
}
