use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

type NameMap = Arc<HashMap<u32, Arc<str>>>;

fn table() -> &'static RwLock<NameMap> {
    static TABLE: OnceLock<RwLock<NameMap>> = OnceLock::new();
    TABLE.get_or_init(|| RwLock::new(Arc::new(HashMap::new())))
}

pub fn install<I, S>(entries: I)
where
    I: IntoIterator<Item = (u32, S)>,
    S: Into<String>,
{
    let mut map: HashMap<u32, Arc<str>> = HashMap::new();
    for (hash, name) in entries {
        let s: String = name.into();
        map.insert(hash, Arc::from(s.into_boxed_str()));
    }
    let new_table = Arc::new(map);
    *table().write().unwrap_or_else(PoisonError::into_inner) = new_table;
}

pub fn lookup(hash: u32) -> Option<Arc<str>> {
    let snapshot = table()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    snapshot.get(&hash).cloned()
}

pub fn len() -> usize {
    table().read().unwrap_or_else(PoisonError::into_inner).len()
}

pub fn clear() {
    *table().write().unwrap_or_else(PoisonError::into_inner) = Arc::new(HashMap::new());
}
