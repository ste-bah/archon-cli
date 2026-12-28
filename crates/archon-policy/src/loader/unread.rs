//! Which settings of a policy file archon does not read, and the warning that says so.
//!
//! serde skips a key that no field of the loader's types takes, so a setting in the wrong table,
//! or a misspelt one, has no effect. A policy file may be shared between archon versions, and an
//! older one must still read a newer file, so this is a warning and never an error.
//!
//! There is no list of known settings: the file is deserialized a second time, into the same types
//! the loader uses, through a [`Reader`] that notes every key serde asks it to skip. A field added
//! to those types is known here at once, and a map whose keys the user chooses takes every key.

use std::cell::RefCell;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::de::value::{MapDeserializer, SeqDeserializer};
use serde::de::{DeserializeOwned, Deserializer, IntoDeserializer, Visitor};
use toml::Value;

use super::RefusedProgram;

/// The settings of one policy file that archon does not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadSettings {
    pub path: PathBuf,
    /// A table as `[a.b]`, with the table that is read in its place where there is one; a key of
    /// a table that is read as `a.b.key`. Names only, never a value.
    pub settings: Vec<String>,
}

impl fmt::Display for UnreadSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: this version of archon does not read {}; the rest of the file is used",
            self.path.display(),
            self.settings.join(", ")
        )
    }
}

impl UnreadSettings {
    pub(super) fn is_of(&self, path: &Path) -> bool {
        real(&self.path) == real(path)
    }
}

/// One file reached by two paths (a symlink, a relative path) is one file.
pub(super) fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// The settings of the TOML text `raw` that `T` does not read. `raw` has already been read as a
/// `T`: a text that cannot be is the loader's error, and gives nothing here.
pub(super) fn unread_settings<T: DeserializeOwned>(raw: &str) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(file) = toml::from_str::<Value>(raw) {
        for (path, value) in skipped::<T>(file).unwrap_or_default() {
            name::<T>(path, &value, &mut names);
        }
    }
    names
}

type Skipped = Vec<(Vec<String>, Value)>;

/// Every key, with its value, that serde skips while it reads a `T`; `None` when `value` is no `T`.
fn skipped<T: DeserializeOwned>(value: Value) -> Option<Skipped> {
    let skipped = RefCell::new(Vec::new());
    T::deserialize(Reader {
        value,
        path: Vec::new(),
        skipped: &skipped,
    })
    .ok()?;
    Some(skipped.into_inner())
}

/// Names a skipped setting as its user wrote it: the tables that hold keys, not their parents.
fn name<T: DeserializeOwned>(path: Vec<String>, value: &Value, names: &mut Vec<String>) {
    let Value::Table(table) = value else {
        names.push(dotted(&path));
        return;
    };
    if table.is_empty() || table.values().any(|v| !v.is_table()) {
        let written = dotted(&path);
        names.push(if is_read_under_policy::<T>(&path) {
            format!("[{written}] (did you mean [policy.{written}]?)")
        } else {
            format!("[{written}]")
        });
    }
    for (key, inner) in table.iter().filter(|(_, v)| v.is_table()) {
        let mut path = path.clone();
        path.push(key.clone());
        name::<T>(path, inner, names);
    }
}

/// Whether `[policy.<path>]` is a table that `T` reads: an empty one is taken and not skipped.
fn is_read_under_policy<T: DeserializeOwned>(path: &[String]) -> bool {
    let table = |key: &str, inner| Value::Table([(key.to_string(), inner)].into_iter().collect());
    let empty = Value::Table(toml::Table::new());
    let tables = path
        .iter()
        .rev()
        .fold(empty, |inner, key| table(key, inner));
    skipped::<T>(table("policy", tables)).is_some_and(|s| s.is_empty())
}

/// The path as TOML writes it. A quoted key may hold anything, a line end or a terminal escape
/// sequence included, so whatever is not a bare key is quoted and escaped.
fn dotted(path: &[String]) -> String {
    let is_bare = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let key = |key: &String| {
        if !key.is_empty() && key.chars().all(is_bare) {
            key.clone()
        } else {
            format!("\"{}\"", key.escape_debug())
        }
    };
    path.iter().map(key).collect::<Vec<_>>().join(".")
}

/// Deserializes a TOML value and notes what it is asked to skip.
struct Reader<'a> {
    value: Value,
    path: Vec<String>,
    skipped: &'a RefCell<Skipped>,
}

impl<'de> IntoDeserializer<'de, toml::de::Error> for Reader<'_> {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for Reader<'_> {
    type Error = toml::de::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        let Reader {
            value,
            path,
            skipped,
        } = self;
        match value {
            Value::Table(table) => visitor.visit_map(MapDeserializer::new(table.into_iter().map(
                |(key, value)| {
                    let mut path = path.clone();
                    path.push(key.clone());
                    let reader = Reader {
                        value,
                        path,
                        skipped,
                    };
                    (key, reader)
                },
            ))),
            Value::Array(items) => {
                visitor.visit_seq(SeqDeserializer::new(items.into_iter().map(|value| {
                    Reader {
                        value,
                        path: path.clone(),
                        skipped,
                    }
                })))
            }
            scalar => scalar.deserialize_any(visitor),
        }
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        self.skipped.borrow_mut().push((self.path, self.value));
        visitor.visit_unit()
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Self::Error> {
        self.value.deserialize_enum(name, variants, visitor)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf unit
        unit_struct seq tuple tuple_struct map struct identifier
    }
}

/// What this process has warned of. Many commands load the policy several times in one run.
struct Warner {
    warned: Vec<(PathBuf, Vec<String>)>,
    screen_taken: bool,
}

static WARNER: Mutex<Warner> = Mutex::new(Warner::new());

fn warner() -> MutexGuard<'static, Warner> {
    WARNER.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Warner {
    const fn new() -> Self {
        Warner {
            warned: Vec::new(),
            screen_taken: false,
        }
    }

    /// One line per file, to the log and to `out`; a second one only after the file changed.
    fn warn(&mut self, unread: &UnreadSettings, out: &mut dyn Write) {
        self.warn_once(&unread.path, &unread.settings, unread, out);
    }

    /// `said`, the first time it is about these `settings` of the file at `path`.
    fn warn_once(
        &mut self,
        path: &Path,
        settings: &[String],
        said: &dyn fmt::Display,
        out: &mut dyn Write,
    ) {
        let warning = (real(path), settings.to_vec());
        if self.warned.contains(&warning) {
            return;
        }
        self.warned.push(warning);
        tracing::warn!("{said}");
        if !self.screen_taken {
            // A closed standard error must not stop the command, as `eprintln!` would.
            let _ = writeln!(out, "warning: {said}");
        }
    }
}

/// Warns on standard error: standard output belongs to the command (`--json`, a protocol).
pub(super) fn warn(unread: &UnreadSettings) {
    warner().warn(unread, &mut std::io::stderr());
}

/// The same for a program that a policy file names and may not choose.
pub(super) fn warn_of_program(refused: &RefusedProgram) {
    let setting = [refused.key.to_string()];
    let mut out = std::io::stderr();
    warner().warn_once(&refused.path, &setting, refused, &mut out);
}

/// Warns of something about the file or folder at `path`, once in a process and where the other
/// warnings of the policy go: the log and, while no terminal interface has the screen, the standard
/// error.
pub fn warn_once_about(path: &Path, said: &str) {
    warner().warn_once(path, &[], &said, &mut std::io::stderr());
}

/// To be called before a terminal interface takes the screen: warns now of what the policy files
/// of `workspace_dir` hold that archon does not read. From here on such a warning goes to the log
/// only, because a line on standard error would be drawn over the interface.
pub fn warn_before_screen_is_taken(workspace_dir: &Path) {
    // A policy that does not load is reported by whatever needs it.
    let _ = super::load_policy_for_workspace(workspace_dir);
    warner().screen_taken = true;
}

#[cfg(test)]
#[path = "unread_tests.rs"]
mod tests;
