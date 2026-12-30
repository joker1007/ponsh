//! Variables and their scopes.

use std::collections::BTreeMap;

use crate::util::{Bytes, FastMap};

/// What a variable holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
    Scalar(Bytes),
    /// An indexed array. It may have holes.
    Indexed(BTreeMap<i64, Bytes>),
    /// An associative array. Keys are kept sorted, so that listing them is deterministic.
    Assoc(BTreeMap<Bytes, Bytes>),
}

impl Value {
    /// Has an array have `value` as its element zero, or none.
    pub(crate) fn replace_zero(&mut self, value: Option<Bytes>) {
        match (self, value) {
            (Value::Scalar(_), None) => {}
            (Value::Scalar(text), Some(value)) => *text = value,
            (Value::Indexed(elements), Some(value)) => {
                elements.insert(0, value);
            }
            (Value::Indexed(elements), None) => {
                elements.remove(&0);
            }
            (Value::Assoc(elements), Some(value)) => {
                elements.insert(b"0".to_vec(), value);
            }
            (Value::Assoc(elements), None) => {
                elements.remove(b"0".as_slice());
            }
        }
    }
}

/// A variable: its value and its attributes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each field is an independent attribute of declare"
)]
pub(crate) struct Var {
    /// `None` for a variable that was declared and never assigned.
    pub(crate) value: Option<Value>,
    pub(crate) exported: bool,
    pub(crate) readonly: bool,
    /// Assigned values are evaluated as arithmetic.
    pub(crate) integer: bool,
    /// The value names another variable, which this one stands for.
    pub(crate) nameref: bool,
    pub(crate) lower: bool,
    pub(crate) upper: bool,
    /// Declared as an associative array and not given a value since. `declare -p` tells it
    /// from one that was assigned an empty list.
    pub(crate) bare: bool,
    /// Whether it has the value of an assignment in front of the command that runs.
    pub(crate) temporary: Temporary,
}

/// What has become of the value that an assignment in front of a command gave to a variable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Temporary {
    /// There is no such value, or another has taken its place.
    #[default]
    No,
    /// The value is there, and nothing has assigned to the variable since.
    Untouched,
    /// The value is there, as element zero of an array: other elements were assigned.
    AmongWritten,
}

impl Var {
    /// The letters of the attributes, in the order in which bash shows them.
    pub(crate) fn letters(&self) -> Bytes {
        let letters = [
            (matches!(self.value, Some(Value::Indexed(_))), b'a'),
            (matches!(self.value, Some(Value::Assoc(_))), b'A'),
            (self.integer, b'i'),
            (self.nameref, b'n'),
            (self.readonly, b'r'),
            (self.exported, b'x'),
            (self.lower, b'l'),
            (self.upper, b'u'),
        ];
        letters
            .iter()
            .filter(|(set, _)| *set)
            .map(|&(_, letter)| letter)
            .collect()
    }

    /// The value as a string: an array stands for its element zero.
    pub(crate) fn scalar(&self) -> Option<&[u8]> {
        match self.value.as_ref()? {
            Value::Scalar(text) => Some(text),
            Value::Indexed(elements) => elements.get(&0).map(Vec::as_slice),
            Value::Assoc(elements) => elements.get(b"0".as_slice()).map(Vec::as_slice),
        }
    }
}

/// Variables that others took the place of for a while, oldest first. `None` stands for one
/// that did not exist.
pub(crate) type Hidden = Vec<(String, Option<Var>)>;

/// The variables of a shell.
///
/// There is one table. A function call opens a scope, and making a variable local saves the
/// variable it hides in that scope; leaving the scope puts the saved variables back. Lookups
/// never walk a chain, and the functions a function calls see its locals, as bash specifies.
#[derive(Debug, Default)]
pub(crate) struct Vars {
    table: FastMap<String, Var>,
    /// For each open scope, the variables it hides, oldest first.
    scopes: Vec<Hidden>,
    /// Bumped whenever a variable changes that the shell caches something about.
    watched_changes: u64,
    /// Bumped whenever the environment of a program started now may have changed.
    export_changes: u64,
}

/// Variables the shell derives cached state from.
fn is_watched(name: &str) -> bool {
    matches!(name, "IFS" | "PATH")
}

impl Vars {
    pub(crate) fn get(&self, name: &str) -> Option<&Var> {
        self.table.get(name)
    }

    /// The variable `name`, created empty if it does not exist.
    pub(crate) fn entry(&mut self, name: &str) -> &mut Var {
        if is_watched(name) {
            self.watched_changes += 1;
        }
        if !self.table.contains_key(name) {
            self.table.insert(name.to_owned(), Var::default());
        }
        let var = self
            .table
            .get_mut(name)
            .expect("the variable was just inserted");
        // Whoever asks for it may change it. Making it exported is not seen here: that
        // goes through `set_exported`, or is followed by `exports_changed`.
        if var.exported {
            self.export_changes += 1;
        }
        var
    }

    /// Exports `name` to the programs the shell starts, or stops exporting it. The variable
    /// is created empty if it does not exist.
    pub(crate) fn set_exported(&mut self, name: &str, exported: bool) {
        self.entry(name).exported = exported;
        self.export_changes += 1;
    }

    /// Tells that a variable was made exported, or an exported one put in place, by other
    /// means than `set_exported`.
    pub(crate) fn exports_changed(&mut self) {
        self.export_changes += 1;
    }

    /// A number that changes when an exported variable may have changed, come or gone.
    pub(crate) fn export_changes(&self) -> u64 {
        self.export_changes
    }

    /// Removes `name` and returns whether it existed.
    pub(crate) fn remove(&mut self, name: &str) -> bool {
        if is_watched(name) {
            self.watched_changes += 1;
        }
        let removed = self.table.remove(name);
        if removed.as_ref().is_some_and(|var| var.exported) {
            self.export_changes += 1;
        }
        removed.is_some()
    }

    /// Unsets `name` the way the builtin does. A variable that a calling function made
    /// local stops being local to it: the variable it hid is there again, and stays when
    /// that function returns. One that the running function made local stays local.
    pub(crate) fn unset(&mut self, name: &str) -> bool {
        let existed = self.remove(name);
        if self.is_local(name) {
            // It is still declared, so that a new value does not leave the function.
            self.table.insert(name.to_owned(), Var::default());
        } else {
            let hidden = self.scopes.iter_mut().rev().find_map(|hidden| {
                let at = hidden.iter().rposition(|(hidden, _)| hidden == name)?;
                Some(hidden.remove(at).1)
            });
            if let Some(Some(var)) = hidden {
                self.export_changes += u64::from(var.exported);
                self.table.insert(name.to_owned(), var);
            }
        }
        existed
    }

    /// A number that changes when `IFS` or `PATH` may have changed.
    pub(crate) fn watched_changes(&self) -> u64 {
        self.watched_changes
    }

    pub(crate) fn push_scope(&mut self) {
        self.scopes.push(Vec::new());
    }

    /// Leaves the innermost scope and puts back the variables it hid.
    pub(crate) fn pop_scope(&mut self) {
        let Some(hidden) = self.scopes.pop() else {
            return;
        };
        for (name, var) in hidden.into_iter().rev() {
            if is_watched(&name) {
                self.watched_changes += 1;
            }
            let local = match var {
                Some(var) => {
                    self.export_changes += u64::from(var.exported);
                    self.table.insert(name, var)
                }
                None => self.table.remove(&name),
            };
            if local.is_some_and(|local| local.exported) {
                self.export_changes += 1;
            }
        }
    }

    /// Returns whether a scope is open, which is to say a function is running.
    pub(crate) fn in_scope(&self) -> bool {
        !self.scopes.is_empty()
    }

    /// Returns whether `name` is already local to the innermost scope.
    pub(crate) fn is_local(&self, name: &str) -> bool {
        self.scopes
            .last()
            .is_some_and(|hidden| hidden.iter().any(|(hidden, _)| hidden == name))
    }

    /// Returns whether `name` is a variable that cannot be assigned.
    pub(crate) fn is_readonly(&self, name: &str) -> bool {
        self.table.get(name).is_some_and(|var| var.readonly)
    }

    /// Returns whether `name` is a global variable that cannot be assigned. As in bash, no
    /// function can have a variable of its own of that name.
    pub(crate) fn is_readonly_global(&self, name: &str) -> bool {
        self.is_readonly(name)
            && !self
                .scopes
                .iter()
                .flatten()
                .any(|(hidden, _)| hidden == name)
    }

    /// Makes `name` local to the innermost scope: the variable it hides comes back when the
    /// scope is left. The local starts as a copy when `inherit`, and unset otherwise.
    pub(crate) fn make_local(&mut self, name: &str, inherit: bool) {
        if self.is_local(name) || self.scopes.is_empty() {
            return;
        }
        if is_watched(name) {
            self.watched_changes += 1;
        }
        let outer = self.table.remove(name);
        if outer.as_ref().is_some_and(|outer| outer.exported) {
            self.export_changes += 1;
        }
        let local = match &outer {
            Some(outer) if inherit => outer.clone(),
            // What is exported stays exported, as in bash: `local LC_ALL=C` is meant for
            // the programs the function starts.
            Some(outer) => Var {
                exported: outer.exported,
                ..Var::default()
            },
            None => Var::default(),
        };
        self.table.insert(name.to_owned(), local);
        if let Some(hidden) = self.scopes.last_mut() {
            hidden.push((name.to_owned(), outer));
        }
    }

    /// Makes the variable `name`, which an assignment in front of the command put there, local
    /// to the innermost scope. Leaving the scope brings back `outer`, which it hid. As in bash,
    /// the local is exported, and has no other attribute of what it hides. A variable that is
    /// already local stays as it is, with its attributes.
    pub(crate) fn adopt_local(&mut self, name: String, outer: Option<Var>) {
        if self.is_local(&name) {
            return;
        }
        let var = self.entry(&name);
        *var = Var {
            value: var.scalar().map(|text| Value::Scalar(text.to_vec())),
            exported: true,
            ..Var::default()
        };
        self.exports_changed();
        if let Some(hidden) = self.scopes.last_mut() {
            hidden.push((name, outer));
        }
    }

    /// Puts the global variable `name` in the place of the one that functions have made
    /// local, and returns whether there is a local one. A second call puts that back.
    pub(crate) fn swap_global(&mut self, name: &str) -> bool {
        // The first scope that hides the name has the global variable.
        let Some((_, hidden)) = self
            .scopes
            .iter_mut()
            .flatten()
            .find(|(hidden, _)| hidden == name)
        else {
            return false;
        };
        let shown = self.table.remove(name);
        if let Some(var) = std::mem::replace(hidden, shown) {
            self.table.insert(name.to_owned(), var);
        }
        self.watched_changes += u64::from(is_watched(name));
        self.export_changes += 1;
        true
    }

    /// Puts `other` in the place of the variable `name`, and that into `other`.
    pub(crate) fn exchange(&mut self, name: &str, other: &mut Option<Var>) {
        let shown = self.table.remove(name);
        if let Some(var) = std::mem::replace(other, shown) {
            self.table.insert(name.to_owned(), var);
        }
        self.watched_changes += u64::from(is_watched(name));
        self.export_changes += 1;
    }

    /// Every variable, in no particular order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &Var)> {
        self.table.iter().map(|(name, var)| (name.as_str(), var))
    }

    /// The names of the set variables that start with `prefix`, sorted.
    pub(crate) fn names_with_prefix(&self, prefix: &str) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .table
            .iter()
            .filter(|(name, var)| name.starts_with(prefix) && var.value.is_some())
            .map(|(name, _)| name.as_str())
            .collect();
        names.sort_unstable();
        names
    }
}
