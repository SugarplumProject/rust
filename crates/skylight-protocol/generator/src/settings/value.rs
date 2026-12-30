//! Settings that remember whether something needed them.

use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;

use indexmap::IndexMap;
use serde::de::{Deserialize, Deserializer, Error, MapAccess, Visitor};

/// Finds the settings that nothing needed.
pub(super) trait Unused {
    /// Adds the paths of those in this one, which is at `path`.
    fn find_unused(&self, path: &str, unused: &mut Vec<String>);
}

/// The path of a setting in another one.
pub(super) fn below(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// One setting.
#[derive(Clone, Debug)]
pub(crate) struct Setting<T> {
    value: T,
    is_used: Cell<bool>,
}

impl<T> Setting<T> {
    /// Its value, which something needs now.
    pub(crate) fn get(&self) -> &T {
        self.is_used.set(true);
        &self.value
    }

    /// Its value for something that does not need it yet.
    pub(crate) const fn peek(&self) -> &T {
        &self.value
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Setting<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self {
            value: T::deserialize(deserializer)?,
            is_used: Cell::new(false),
        })
    }
}

impl<T> Unused for Setting<T> {
    fn find_unused(&self, path: &str, unused: &mut Vec<String>) {
        if !self.is_used.get() {
            unused.push(path.to_owned());
        }
    }
}

/// A text that says something. An empty one would be taken for one that is not there.
#[derive(Clone, Debug)]
pub(crate) struct Words(String);

impl Words {
    pub(crate) const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl<'de> Deserialize<'de> for Words {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let words = String::deserialize(deserializer)?;
        if words.is_empty() {
            return Err(D::Error::custom(
                "it is empty: it has to say something, such as the reason for this setting",
            ));
        }
        Ok(Self(words))
    }
}

/// A list of names, each of which something has to need.
#[derive(Clone, Debug, Default)]
pub(crate) struct Names {
    names: Vec<(String, Cell<bool>)>,
    is_there: bool,
}

impl Names {
    pub(crate) fn iter(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(|(name, _)| name.as_str())
    }

    /// Whether the name is in the list. Something needs it there then.
    pub(crate) fn use_name(&self, wanted: &str) -> bool {
        let mut is_there = false;
        for (_, is_used) in self.names.iter().filter(|(name, _)| name == wanted) {
            is_used.set(true);
            is_there = true;
        }
        is_there
    }

    pub(crate) fn contains(&self, wanted: &str) -> bool {
        self.iter().any(|name| name == wanted)
    }
}

impl<'de> Deserialize<'de> for Names {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let names = Vec::<String>::deserialize(deserializer)?.into_iter();
        Ok(Self {
            names: names.map(|name| (name, Cell::new(false))).collect(),
            is_there: true,
        })
    }
}

impl Unused for Names {
    fn find_unused(&self, path: &str, unused: &mut Vec<String>) {
        if self.is_there && self.names.is_empty() {
            unused.push(path.to_owned());
        }
        let names = self.names.iter().filter(|(_, is_used)| !is_used.get());
        unused.extend(names.map(|(name, _)| below(path, name)));
    }
}

/// A table whose keys are names, in the order of the file.
#[derive(Clone, Debug)]
pub(crate) struct Table<T> {
    entries: IndexMap<String, T>,
    is_there: bool,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self {
            entries: IndexMap::new(),
            is_there: false,
        }
    }
}

impl<T> Table<T> {
    pub(crate) fn get(&self, key: &str) -> Option<&T> {
        self.entries.get(key)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&str, &T)> {
        self.entries
            .iter()
            .map(|(key, value)| (key.as_str(), value))
    }
}

impl<T> Table<T> {
    pub(crate) fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }
}

impl Table<Setting<Words>> {
    /// The words for a name, which something needs now.
    pub(crate) fn words(&self, key: &str) -> Option<&str> {
        self.get(key).map(|setting| setting.get().as_str())
    }

    /// The words for a name, for something that does not need them yet.
    pub(crate) fn peek(&self, key: &str) -> Option<&str> {
        self.get(key).map(|setting| setting.peek().as_str())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Table<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = Table<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a table")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = IndexMap::new();
                while let Some((key, value)) = map.next_entry()? {
                    entries.insert(key, value);
                }
                Ok(Table {
                    entries,
                    is_there: true,
                })
            }
        }

        deserializer.deserialize_map(Entries(PhantomData))
    }
}

impl<T: Unused> Unused for Table<T> {
    fn find_unused(&self, path: &str, unused: &mut Vec<String>) {
        if self.is_there && self.entries.is_empty() {
            unused.push(path.to_owned());
        }
        for (key, value) in &self.entries {
            value.find_unused(&below(path, key), unused);
        }
    }
}

impl<T: Unused> Unused for Option<T> {
    fn find_unused(&self, path: &str, unused: &mut Vec<String>) {
        if let Some(value) = self {
            value.find_unused(path, unused);
        }
    }
}

/// Makes a struct with a field for each key that a table can have. A key that has no field is an error.
macro_rules! keys {
    ($($(#[$doc:meta])* $name:ident { $($(#[$field_doc:meta])* $field:ident $($key:literal)?: $type:ty,)+ })+) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, Default, serde::Deserialize)]
        #[serde(deny_unknown_fields, default)]
        pub(crate) struct $name {
            $($(#[$field_doc])* $(#[serde(rename = $key)])? pub(crate) $field: $type,)+
        }

        impl $crate::settings::value::Unused for $name {
            fn find_unused(&self, path: &str, unused: &mut Vec<String>) {
                let before = unused.len();
                let mut is_empty = true;
                $(
                    let key = [$($key,)? stringify!($field)][0];
                    let path_there = $crate::settings::value::below(path, key);
                    $crate::settings::value::Unused::find_unused(&self.$field, &path_there, unused);
                    is_empty &= !$crate::settings::value::IsThere::is_there(&self.$field);
                )+
                // A table without anything is a setting too, and nothing needs it.
                if is_empty && !path.is_empty() && unused.len() == before {
                    unused.push(path.to_owned());
                }
            }
        }
    )+};
}
pub(super) use keys;

/// Whether the file has a setting, even if it is empty.
pub(super) trait IsThere {
    fn is_there(&self) -> bool;
}

impl<T> IsThere for Option<T> {
    fn is_there(&self) -> bool {
        self.is_some()
    }
}

impl IsThere for Names {
    fn is_there(&self) -> bool {
        self.is_there
    }
}

impl<T> IsThere for Table<T> {
    fn is_there(&self) -> bool {
        self.is_there
    }
}
