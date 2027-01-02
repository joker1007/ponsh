//! Variables and their scopes.

use std::cell::Cell;
use std::collections::BTreeMap;

use ponsh_pattern::Charset;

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
    /// Declared as an array and not given a value since. An empty list is a value: it keeps a
    /// variable of the same name outside of the function from programs, and `declare -p` shows
    /// it.
    pub(crate) bare: bool,
    /// Whether the shell works out the value, unless the variable has become an array or a
    /// reference: see `live`.
    pub(crate) live: bool,
    /// Whether it has the value of an assignment in front of the command that runs.
    pub(crate) temporary: Temporary,
    /// Whether an assignment in front of a command that runs other commands made it.
    front: Front,
}

/// Whether an assignment in front of a command that runs other commands made a variable, and
/// for what. Making such a variable local keeps its value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Front {
    #[default]
    No,
    /// For a function. It is in the scope of the call like a local, but is not declared yet:
    /// `unset` takes it out of the scope.
    Call,
    /// For a function, which has declared it.
    LocalOfCall,
    /// For a builtin like `eval`, with so many scopes open. It is not in a scope: the builtin
    /// takes it away when it ends.
    Command(u16),
    /// The same, declared by the function that has called the builtin.
    LocalOfCommand(u16),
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

    /// Whether the shell works out the value: see `live`.
    #[inline]
    pub(crate) fn is_live(&self) -> bool {
        self.live
            && !self.nameref
            && !matches!(self.value, Some(Value::Indexed(_) | Value::Assoc(_)))
    }

    /// The value, if the variable is exported and has one.
    fn for_programs(&self) -> Option<&Value> {
        self.value.as_ref().filter(|_| self.exported && !self.bare)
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

/// A reference of a function that has its own name for a target, as `local -n v=v` makes it.
///
/// It stands for the global variable of that name. So that whatever reads or assigns `v` finds
/// that one, it takes the place of the reference in the table, and the reference is kept here. We
/// say that the global variable covers the reference.
#[derive(Debug)]
struct Covered {
    name: String,
    /// The scope that the reference is local to.
    scope: usize,
    /// The scope that has hidden the global variable.
    place: usize,
    reference: Var,
}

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
    /// The references that the global variable of the same name covers, those of the outermost
    /// scope first. A reference comes back into the middle when what hid it for a command goes.
    covered: Vec<Covered>,
    /// Bumped whenever a variable changes that the shell caches something about.
    watched_changes: u64,
    /// Bumped whenever the environment of a program started now may have changed.
    export_changes: u64,
    /// What the variables of the locale say the characters are, unless one of them may have
    /// changed since that was looked up.
    charset: Cell<Option<Charset>>,
}

/// The variables that name the locale of characters. The first that is not empty counts.
const LOCALE_VARIABLES: [&str; 3] = ["LC_ALL", "LC_CTYPE", "LANG"];

impl Vars {
    /// Notes that the variable `name` may change now, if the shell derives state from it.
    fn touch(&mut self, name: &str) {
        match name {
            "IFS" | "PATH" => self.watched_changes += 1,
            "LC_ALL" | "LC_CTYPE" | "LANG" => self.charset.set(None),
            _ => {}
        }
    }

    /// What the characters of values are in the locale that the variables name.
    ///
    /// Only the name is looked at, not whether the system has the locale: the characters are
    /// bytes in the locales `C` and `POSIX`, and UTF-8 in any other and without one.
    #[inline]
    pub(crate) fn charset(&self) -> Charset {
        self.charset.get().unwrap_or_else(|| self.find_charset())
    }

    #[cold]
    fn find_charset(&self) -> Charset {
        let mut values = LOCALE_VARIABLES
            .iter()
            .filter_map(|name| self.get(name)?.scalar());
        let charset = match values.find(|value| !value.is_empty()) {
            Some(b"C" | b"POSIX") => Charset::Bytes,
            _ => Charset::Utf8,
        };
        self.charset.set(Some(charset));
        charset
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Var> {
        self.table.get(name)
    }

    /// The variable `name`, created empty if it does not exist.
    pub(crate) fn entry(&mut self, name: &str) -> &mut Var {
        self.touch(name);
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
        self.touch(name);
        let removed = self.table.remove(name);
        if removed.as_ref().is_some_and(|var| var.exported) {
            self.export_changes += 1;
        }
        removed.is_some()
    }

    /// Unsets `name` the way the builtin does. A variable that a calling function made
    /// local stops being local to it: the variable it hid is there again, and stays when
    /// that function returns. One that the running function made local stays local. A covered
    /// reference goes, and not what it stands for.
    pub(crate) fn unset(&mut self, name: &str) -> bool {
        self.uncover_reference(name);
        let is_local = self.is_local(name);
        let front = self.front(name);
        let existed = self.remove(name);
        if let Front::Command(_) = front {
            // What it hid comes back when the command ends.
        } else if let Front::LocalOfCommand(_) = front {
            // The same, but it is still declared.
            let var = Var {
                front,
                ..Var::default()
            };
            self.table.insert(name.to_owned(), var);
        } else if is_local {
            // It is still declared, so that a new value does not leave the function.
            self.table.insert(name.to_owned(), Var::default());
        } else {
            let hidden = self.scopes.iter_mut().rev().find_map(|hidden| {
                let at = hidden.iter().rposition(|(hidden, _)| hidden == name)?;
                Some(hidden.remove(at).1)
            });
            if let Some(Some(var)) = hidden {
                self.export_changes += u64::from(var.exported);
                let is_reference = var.nameref;
                self.table.insert(name.to_owned(), var);
                if is_reference {
                    self.cover_reference(name);
                }
            }
        }
        existed
    }

    /// A number that changes when `IFS` or `PATH` may have changed.
    pub(crate) fn watched_changes(&self) -> u64 {
        self.watched_changes
    }

    /// Opens a scope for a function. What the assignments in front of the call have hidden, in
    /// `hidden`, comes back when the scope is left.
    pub(crate) fn push_scope(&mut self, hidden: Hidden) {
        self.mark(&hidden, Front::Call);
        self.scopes.push(hidden);
    }

    /// Tells that a builtin will run commands behind the assignments that have hidden `hidden`.
    pub(crate) fn mark_for_commands(&mut self, hidden: &Hidden) {
        self.mark(hidden, Front::Command(self.depth()));
    }

    /// Makes `name`, to which an assignment in front of a command has just assigned, one that is
    /// there for the command.
    pub(crate) fn mark_temporary(&mut self, name: &str) {
        let var = self.entry(name);
        var.exported = true;
        var.temporary = Temporary::Untouched;
        // It may hide one of a command around this one.
        var.front = Front::No;
        self.export_changes += 1;
    }

    /// Tells that the assignments that have hidden `hidden` stay after their command.
    pub(crate) fn mark_as_lasting(&mut self, hidden: &Hidden) {
        self.mark(hidden, Front::No);
    }

    fn mark(&mut self, hidden: &Hidden, front: Front) {
        for (name, _) in hidden {
            if let Some(var) = self.table.get_mut(name) {
                var.front = front;
            }
        }
    }

    /// How many scopes are open. The limit for nested calls is far below what fits.
    fn depth(&self) -> u16 {
        u16::try_from(self.scopes.len()).unwrap_or(u16::MAX)
    }

    fn front(&self, name: &str) -> Front {
        self.table.get(name).map_or(Front::No, |var| var.front)
    }

    /// Leaves the innermost scope and puts back the variables it hid.
    pub(crate) fn pop_scope(&mut self) {
        while let Some(covered) = self
            .covered
            .pop_if(|covered| covered.scope + 1 == self.scopes.len())
        {
            self.uncover(covered);
        }
        let Some(hidden) = self.scopes.pop() else {
            return;
        };
        debug_assert!(
            self.covered
                .iter()
                .all(|covered| covered.scope < self.scopes.len())
        );
        for (name, var) in hidden.into_iter().rev() {
            self.touch(&name);
            // An assignment in front of the call may have hidden a reference that was covered.
            let reference = var
                .as_ref()
                .is_some_and(|var| var.nameref)
                .then(|| name.clone());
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
            if let Some(name) = reference {
                self.cover_reference(&name);
            }
        }
    }

    /// Puts the global variable `name` in the place of the variable `name` if that is a
    /// reference of a function to this very name. See [`Covered`].
    pub(crate) fn cover_reference(&mut self, name: &str) {
        let refers_to_itself = self
            .get(name)
            .is_some_and(|var| var.nameref && var.scalar() == Some(name.as_bytes()));
        if !refers_to_itself {
            return;
        }
        let (Some(scope), Some(place)) = (self.scope_of(name), self.place_of_global(name)) else {
            return;
        };
        let Some(reference) = self.table.remove(name) else {
            return;
        };
        let covered = Covered {
            name: name.to_owned(),
            scope,
            place,
            reference,
        };
        let at = self.covered.partition_point(|other| other.scope <= scope);
        self.covered.insert(at, covered);
        debug_assert!(self.covered.is_sorted_by_key(|covered| covered.scope));
        if let Some(global) = self.hidden_mut(place, name).and_then(Option::take) {
            self.table.insert(name.to_owned(), global);
        }
        self.touch(name);
        self.export_changes += 1;
    }

    /// Puts the reference `name` back into the table if the global variable covers it, for what is
    /// about the reference itself. Returns whether it was so.
    pub(crate) fn uncover_reference(&mut self, name: &str) -> bool {
        let Some(at) = self.covered_at(name) else {
            return false;
        };
        let covered = self.covered.remove(at);
        self.uncover(covered);
        true
    }

    fn uncover(&mut self, covered: Covered) {
        let Covered {
            name,
            place,
            reference,
            ..
        } = covered;
        let global = self.table.remove(&name);
        if let Some(hidden) = self.hidden_mut(place, &name) {
            *hidden = global;
        }
        self.touch(&name);
        self.table.insert(name, reference);
        self.export_changes += 1;
    }

    /// The variable `name` as it was declared: the reference, if the global variable covers it.
    pub(crate) fn declared(&self, name: &str) -> Option<&Var> {
        match self.covered_at(name) {
            Some(at) => Some(&self.covered[at].reference),
            None => self.get(name),
        }
    }

    /// Whether the global variable `name` covers a reference now.
    #[inline]
    pub(crate) fn is_covered(&self, name: &str) -> bool {
        self.covered_at(name).is_some()
    }

    /// Which of the covered references is the one of `name`, unless a variable of a function that
    /// was called since hides the two.
    #[inline]
    fn covered_at(&self, name: &str) -> Option<usize> {
        if self.covered.is_empty() {
            return None;
        }
        let at = self.last_covered(name)?;
        self.scope_of(name).is_none().then_some(at)
    }

    fn last_covered(&self, name: &str) -> Option<usize> {
        self.covered
            .iter()
            .rposition(|covered| covered.name == name)
    }

    /// The scopes that hide the variable `name`, outermost first. Those up to the one of a covered
    /// reference do not count: what the table had after them was the global variable.
    fn scopes_that_hide(&self, name: &str) -> impl DoubleEndedIterator<Item = usize> {
        let first = self
            .last_covered(name)
            .map_or(0, |at| self.covered[at].scope + 1);
        (first..self.scopes.len())
            .filter(move |&scope| self.scopes[scope].iter().any(|(hidden, _)| hidden == name))
    }

    /// The scope that the variable `name` of the table is local to, or `None` if it is global.
    fn scope_of(&self, name: &str) -> Option<usize> {
        self.scopes_that_hide(name).next_back()
    }

    /// The scope that has hidden the global variable `name`, or `None` if it is in the table.
    fn place_of_global(&self, name: &str) -> Option<usize> {
        self.scopes_that_hide(name).next()
    }

    /// The variable `name` that `scope` hides.
    fn hidden_mut(&mut self, scope: usize, name: &str) -> Option<&mut Option<Var>> {
        let hidden = self.scopes.get_mut(scope)?.iter_mut();
        hidden
            .map(|(hidden, var)| (&*hidden, var))
            .find_map(|(hidden, var)| (hidden == name).then_some(var))
    }

    /// Whether `name` is a variable that functions have made local.
    pub(crate) fn hides_global(&self, name: &str) -> bool {
        self.scope_of(name).is_some()
    }

    /// Returns whether a scope is open, which is to say a function is running.
    pub(crate) fn in_scope(&self) -> bool {
        !self.scopes.is_empty()
    }

    /// Returns whether `name` is already local to the innermost scope.
    pub(crate) fn is_local(&self, name: &str) -> bool {
        self.is_in_scope(name) && self.front(name) != Front::Call
    }

    /// Returns whether the innermost scope has a variable `name`, declared or not.
    fn is_in_scope(&self, name: &str) -> bool {
        self.scopes
            .last()
            .is_some_and(|hidden| hidden.iter().any(|(hidden, _)| hidden == name))
    }

    /// Returns whether `name` is a variable that cannot be assigned.
    pub(crate) fn is_readonly(&self, name: &str) -> bool {
        self.table.get(name).is_some_and(|var| var.readonly)
    }

    /// Whether `name` is a name reference.
    #[inline]
    pub(crate) fn is_reference(&self, name: &str) -> bool {
        self.table.get(name).is_some_and(|var| var.nameref)
    }

    /// Whether `name` is a variable whose value the shell works out: see `live`.
    #[inline]
    pub(crate) fn is_live(&self, name: &str) -> bool {
        // Most names need no look into the table.
        matches!(name, "RANDOM" | "SECONDS") && self.table.get(name).is_some_and(Var::is_live)
    }

    /// Returns whether `name` is a global variable that cannot be assigned. As in bash, no
    /// function can have a variable of its own of that name.
    pub(crate) fn is_readonly_global(&self, name: &str) -> bool {
        self.is_readonly(name) && !self.hides_global(name)
    }

    /// Makes `name` local to the innermost scope: the variable it hides comes back when the
    /// scope is left. The local has no value yet, except where an assignment in front of a
    /// command that is running made `name`: as in bash, that very variable is the local if the
    /// command is this function, or was started by it, and otherwise the local starts with a
    /// copy of the value.
    pub(crate) fn make_local(&mut self, name: &str) {
        if self.scopes.is_empty() {
            return;
        }
        if self.is_in_scope(name) {
            self.declare_front(name);
            return;
        }
        let outer = self.table.remove(name);
        let front = outer.as_ref().map_or(Front::No, |outer| outer.front);
        if let Front::Command(depth) | Front::LocalOfCommand(depth) = front
            && depth == self.depth()
            && let Some(var) = outer
        {
            self.table.insert(name.to_owned(), var);
            self.declare_front(name);
            return;
        }
        self.touch(name);
        let mut local = Var::default();
        if let Some(outer) = &outer {
            self.export_changes += u64::from(outer.exported);
            // What is exported stays exported, as in bash: `local LC_ALL=C` is meant for
            // the programs the function starts.
            local.exported = outer.exported;
            if front != Front::No {
                local.value = outer.scalar().map(|text| Value::Scalar(text.to_vec()));
            }
        }
        self.table.insert(name.to_owned(), local);
        if let Some(hidden) = self.scopes.last_mut() {
            hidden.push((name.to_owned(), outer));
        }
    }

    /// Notes that the function has declared `name`, a variable of its own, if an assignment in
    /// front of a command made that.
    fn declare_front(&mut self, name: &str) {
        if let Some(var) = self.table.get_mut(name) {
            var.front = match var.front {
                Front::Call => Front::LocalOfCall,
                Front::Command(depth) => Front::LocalOfCommand(depth),
                front => front,
            };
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
        let Some(place) = self.place_of_global(name) else {
            return false;
        };
        let shown = self.table.remove(name);
        if let Some(var) = self
            .hidden_mut(place, name)
            .and_then(|hidden| std::mem::replace(hidden, shown))
        {
            self.table.insert(name.to_owned(), var);
        }
        self.touch(name);
        self.export_changes += 1;
        true
    }

    /// Puts `other` in the place of the variable `name`, and that into `other`.
    pub(crate) fn exchange(&mut self, name: &str, other: &mut Option<Var>) {
        self.uncover_reference(name);
        let shown = self.table.remove(name);
        if let Some(var) = std::mem::replace(other, shown) {
            self.table.insert(name.to_owned(), var);
        }
        self.touch(name);
        self.export_changes += 1;
        self.cover_reference(name);
    }

    /// The variables that a program started now gets, with their values. As in bash, a local
    /// that is not exported or has no value does not keep back the one that it hides: of each
    /// name, it is the innermost variable that is exported and has a value.
    pub(crate) fn for_programs(&self) -> Vec<(&str, &Value)> {
        let mut given: Vec<(&str, &Value)> = self
            .table
            .iter()
            .filter_map(|(name, var)| {
                let covered = self.covered_at(name).map(|at| &self.covered[at].reference);
                let value = covered.and_then(Var::for_programs);
                Some((name.as_str(), value.or_else(|| var.for_programs())?))
            })
            .collect();
        let shown = given.len();
        for (name, hidden) in self.scopes.iter().rev().flatten() {
            let Some(value) = hidden.as_ref().and_then(Var::for_programs) else {
                continue;
            };
            let is_given = self.table.get(name).and_then(Var::for_programs).is_some()
                || given[shown..].iter().any(|(given, _)| given == name);
            if !is_given {
                given.push((name, value));
            }
        }
        given
    }

    /// Every variable as it was declared, in no particular order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &Var)> {
        let shown = self.table.iter().filter(|(name, _)| !self.is_covered(name));
        let covered = self.covered.iter().enumerate();
        shown.map(|(name, var)| (name.as_str(), var)).chain(
            covered
                .filter(|&(at, covered)| self.covered_at(&covered.name) == Some(at))
                .map(|(_, covered)| (covered.name.as_str(), &covered.reference)),
        )
    }

    /// The names of the set variables that start with `prefix`, sorted.
    pub(crate) fn names_with_prefix(&self, prefix: &str) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .iter()
            .filter(|(name, var)| name.starts_with(prefix) && var.value.is_some())
            .map(|(name, _)| name)
            .collect();
        names.sort_unstable();
        names
    }
}
