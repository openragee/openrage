//! Which extensions the editor offers and names a document kind for, by
//! resource and target; what a file holds is `or_io::open`'s answer.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{OnceLock, RwLock};

use or_io::container::resource::ResourceType;
use or_io::Generation;

/// Which registration wins when two claim the same format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    Fallback,
    Standard,
    Preferred,
}

/// Rows keyed by `K` in each [`Tier`]; a key's row is its highest tier's.
pub struct Tiered<K, V>(HashMap<Tier, HashMap<K, V>>);

impl<K, V> Default for Tiered<K, V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<K: Eq + Hash, V> Tiered<K, V> {
    /// Replaces `key`'s row in `tier`.
    pub fn insert(&mut self, tier: Tier, key: K, row: V) {
        self.0.entry(tier).or_default().insert(key, row);
    }

    /// Each tier's rows, preferred first.
    pub fn by_precedence(&self) -> impl Iterator<Item = &HashMap<K, V>> + '_ {
        [Tier::Preferred, Tier::Standard, Tier::Fallback]
            .into_iter()
            .filter_map(|tier| self.0.get(&tier))
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.by_precedence().find_map(|rows| rows.get(key))
    }
}

/// A process-wide registry built on first use; in a test build a registration reaches only its own thread.
pub struct Live<R> {
    shared: OnceLock<RwLock<R>>,
    build: fn() -> R,
}

impl<R: 'static> Live<R> {
    pub const fn new(build: fn() -> R) -> Self {
        Self {
            shared: OnceLock::new(),
            build,
        }
    }

    fn shared(&self) -> &RwLock<R> {
        self.shared.get_or_init(|| RwLock::new((self.build)()))
    }

    pub fn read<T>(&self, f: impl FnOnce(&R) -> T) -> T {
        #[cfg(test)]
        let f = match here::read::<R, T, _>(f) {
            Ok(found) => return found,
            Err(f) => f,
        };
        f(&self
            .shared()
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    pub fn write(&self, f: impl FnOnce(&mut R)) {
        #[cfg(test)]
        here::write(self.build, f);
        #[cfg(not(test))]
        f(&mut self
            .shared()
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner));
    }
}

/// ⚠ Tests share one process under the gate, so a registration a test makes
/// goes into its thread's copy of the registry and no other test reads it.
#[cfg(test)]
mod here {
    use std::any::{Any, TypeId};
    use std::cell::RefCell;
    use std::collections::HashMap;

    thread_local! {
        static HERE: RefCell<HashMap<TypeId, Box<dyn Any>>> = RefCell::default();
    }

    pub(super) fn read<R: 'static, T, F: FnOnce(&R) -> T>(f: F) -> Result<T, F> {
        HERE.with_borrow(|here| match here.get(&TypeId::of::<R>()) {
            Some(registry) => Ok(f(registry.downcast_ref::<R>().expect("keyed by its type"))),
            None => Err(f),
        })
    }

    pub(super) fn write<R: 'static>(build: fn() -> R, f: impl FnOnce(&mut R)) {
        HERE.with_borrow_mut(|here| {
            let registry = here
                .entry(TypeId::of::<R>())
                .or_insert_with(|| Box::new(build()));
            f(registry.downcast_mut::<R>().expect("keyed by its type"));
        });
    }
}

/// A resource at one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FormatId {
    pub resource: ResourceType,
    pub target: Generation,
}

impl FormatId {
    pub const fn new(resource: ResourceType, target: Generation) -> Self {
        Self { resource, target }
    }
}

impl std::fmt::Display for FormatId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.resource, self.target.slug())
    }
}

/// A format the editor offers, and the extensions that name it.
#[derive(Debug, Clone)]
pub struct FormatHandler {
    pub id: FormatId,
    pub extensions: &'static [&'static str],
}

#[derive(Default)]
pub struct FormatRegistry {
    tiers: Tiered<FormatId, FormatHandler>,
}

impl FormatRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// One handler per resource and per target it ships.
    pub fn builtin() -> Self {
        let mut registry = Self::new();
        for resource in ResourceType::ALL {
            let extensions = resource.extensions();
            if extensions.is_empty() {
                continue;
            }
            for target in [Generation::Gen8, Generation::Gen9] {
                if target.is_gen9() && !resource.has_gen9_variant() {
                    continue;
                }
                registry.register_at(
                    Tier::Standard,
                    FormatHandler {
                        id: FormatId::new(resource, target),
                        extensions,
                    },
                );
            }
        }
        registry
    }

    pub fn register_at(&mut self, tier: Tier, handler: FormatHandler) {
        self.tiers.insert(tier, handler.id, handler);
    }

    /// Every handler once, the highest tier's for each format, Legacy before Enhanced.
    pub fn handlers(&self) -> Vec<&FormatHandler> {
        let mut out: Vec<&FormatHandler> = Vec::new();
        for handlers in self.tiers.by_precedence() {
            let mut ids: Vec<&FormatId> = handlers.keys().collect();
            ids.sort_by_key(|id| (id.resource as u8, id.target));
            for id in ids {
                if !out.iter().any(|h| h.id == *id) {
                    out.push(&handlers[id]);
                }
            }
        }
        out
    }

    pub fn by_extension(&self, extension: &str) -> Vec<&FormatHandler> {
        let extension = extension.trim_start_matches('.').to_ascii_lowercase();
        self.handlers()
            .into_iter()
            .filter(|h| h.extensions.contains(&extension.as_str()))
            .collect()
    }

    #[cfg(test)]
    pub fn known_extensions(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = self
            .handlers()
            .into_iter()
            .flat_map(|h| h.extensions.iter().copied())
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
}

static LIVE: Live<FormatRegistry> = Live::new(FormatRegistry::builtin);

// A registration seam: only tests call it until a plugin host does.
#[cfg_attr(not(test), allow(dead_code))]
pub fn register_at(tier: Tier, handler: FormatHandler) {
    LIVE.write(|registry| registry.register_at(tier, handler));
}

pub fn handlers() -> Vec<FormatHandler> {
    LIVE.read(|registry| registry.handlers().into_iter().cloned().collect())
}

pub fn by_extension(extension: &str) -> Vec<FormatHandler> {
    LIVE.read(|registry| {
        registry
            .by_extension(extension)
            .into_iter()
            .cloned()
            .collect()
    })
}

#[cfg(test)]
pub fn known_extensions() -> Vec<&'static str> {
    LIVE.read(FormatRegistry::known_extensions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tests_registration_never_reaches_another_test() {
        register_at(
            Tier::Preferred,
            FormatHandler {
                id: FormatId::new(ResourceType::Ydr, Generation::Gen8),
                extensions: &["orscoped"],
            },
        );
        assert!(known_extensions().contains(&"orscoped"));

        let elsewhere = std::thread::spawn(known_extensions)
            .join()
            .expect("the other thread reads the registry");
        assert!(!elsewhere.contains(&"orscoped"));
        for resource in ResourceType::ALL {
            for extension in resource.extensions() {
                assert!(elsewhere.contains(extension), "`.{extension}` is gone");
            }
        }
    }
}
