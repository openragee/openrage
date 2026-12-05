//! The names a decompile may use beyond the program's own: a natives list, and lists of programs,
//! types, methods, fields, builtins and the text of hash constants, supplied by the user or
//! shipped beside the executable; none is in the code, so every lookup may come back empty.
//!
//! A names list is text, one `0xHASH name` per line. A tab-separated table whose leading columns
//! are hashes and whose next column is the name reads the same way, under one row of column names.
//! A row whose hashes are the hashes of its name proves itself, and names what that hash function
//! names ([`Proof`]); a row none of whose hashes is one is the user's own label for a program or
//! a type.
//!
//! A list may also be words alone, one a line with no hash, or the vocabulary OpenRage keeps of a
//! GTA VI install. A word states nothing, so it is a candidate: it names what one of its own four
//! hashes is found to be the stated hash of ([`Words`]), and a row with a hash always goes before it.
//!
//! A row may also name a function as `program:offset name`, the program by its hash or its name,
//! and a table under `enum_type_hash64`, `member`, `value` names the members of an enum. A table
//! of texts with an `enum_type_hash64` column states that each row's hash is a value of that enum,
//! whose member the text then names.
//!
//! A later list's name for a builtin stands in place of an earlier list's, and the header says so.
//! A list of native labels, guesses the user marks as such, is read only by [`Names::read_labels`].

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

use super::ir::{Callee, FunctionKey, TypeKey};
use super::listing::{Declarations, Target};
use super::program::{EntryRow, Program};
use or_io::gta5::script::natives::{NativeDb, NativeName};
use or_io::gta6::hash::literal_hash64 as murmur_low;
use or_io::hash::literal_string_hash;

mod likely;
pub mod natives;
pub mod search;
pub mod slots;
pub mod words;

pub use natives::{NativeParameter, NativeSignature, NativeType};
pub use words::Words;

/// The first line of the vocabulary OpenRage keeps of a GTA VI install, as fields.
const VOCABULARY_HEAD: [&str; 4] = ["openrage", "gta6", "names", "1"];

/// The hash function by which a row's hash is the hash of its name, which says what the row names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Proof {
    /// Jenkins' one-at-a-time hash of the name in lower case: a program, and the text of a 32-bit hash constant.
    Folded32,
    /// The same hash of the name as it is spelled: a method.
    Kept32,
    /// The low half of MurmurHash3 x64-128 of the name as it is spelled: a type, and a field.
    Kept64,
    /// The same hash of the name in lower case: a module, and the text of a 64-bit hash constant.
    Folded64,
}

/// What the passes and the printer consult for a name.
#[derive(Clone, Debug, Default)]
pub struct Names {
    /// The user's natives list, keyed by the 64-bit hash a native is called by.
    pub natives: Option<NativeDb>,
    /// Type names by the 64-bit hash a listing spells as `type_` and sixteen hex digits, and builtin type names by `0x80000000` and the index.
    pub types: HashMap<u64, String>,
    /// Program names by 32-bit program hash, and module names by 64-bit module hash.
    pub programs: HashMap<u64, String>,
    /// The label of each names list read, in the order read.
    pub lists: Vec<String>,
    /// Field names by the type that declares the field and the field's byte offset.
    pub fields: HashMap<(TypeKey, u32), String>,
    /// Method names by the type that declares the virtual slot and the slot.
    pub methods: HashMap<(TypeKey, u32), String>,
    /// Function names by program hash and offset.
    pub functions: HashMap<FunctionKey, String>,
    /// The text a 32-bit hash constant is the hash of, from the user's vocabulary.
    pub texts: HashMap<u32, String>,
    /// The text a 64-bit hash constant is the hash of.
    pub texts64: HashMap<u64, String>,
    /// The text a 32-bit hash constant is the hash of by a list of likely readings, `None` where two such lists disagree: read only where the likely readings are written.
    pub likely_texts: HashMap<u32, Option<String>>,
    /// Method names by the hash of the name that a program's method record holds.
    pub method_names: HashMap<u32, String>,
    /// Field names by the hash of the name that a program's field record holds.
    pub field_names: HashMap<u64, String>,
    /// The argument cells of natives that hold name hashes: a native's hash and the index of the cell among its arguments.
    pub hash_slots: BTreeSet<(u64, u32)>,
    /// The 64-bit hash of the native whose handler is at an address of the executable: a compiled program calls by the address alone.
    pub native_hashes: HashMap<u32, u64>,
    /// The runtime's own methods as dotted paths, by builtin type index and method index.
    pub builtins: HashMap<(u32, u32), String>,
    /// For each list of `lists`, the rows that proved their own hashes and the rows taken on trust.
    pub rows: Vec<(usize, usize)>,
    /// The hashes two rows proved different names for: such a hash names nothing.
    pub ambiguous: HashSet<(Proof, u64)>,
    /// The words of the hashless lists read, each a candidate for what its own hashes are found to be.
    // Shared, so that a copy of the names made to try one more list on costs no copy of the words.
    pub words: Arc<Words>,
    /// For each list of `lists`, the words it gave as candidates.
    pub candidates: Vec<usize>,
    /// For each list of `lists`, the rows it gave as likely texts.
    pub likely_rows: Vec<usize>,
    /// Enum member names by the enum's type and the member's value as 64 bits, a negative one with its sign.
    pub enum_members: HashMap<(TypeKey, u64), String>,
    /// The values of enums whose values are hashes, by the enum's type and the hash, that a table of texts states: the text of such a hash names its member.
    pub enum_hashes: HashSet<(TypeKey, u64)>,
    /// The labels lists of guesses give natives, by hash, each with the place of its list in `label_lists`.
    pub labels: HashMap<u64, (usize, NativeName)>,
    /// The label of each list of native labels read, in the order read.
    pub label_lists: Vec<String>,
    /// For each list of `lists`, how many builtin names it gave in place of an earlier list's, by that list's place in `lists`.
    pub replaced: Vec<BTreeMap<usize, usize>>,
    /// The place in `lists` of the list each builtin method's name is from.
    pub(crate) builtin_lists: HashMap<(u32, u32), usize>,
    /// The place in `lists` of the list each builtin type's name is from, by its key in `types`.
    pub(crate) builtin_type_lists: HashMap<u64, usize>,
    /// What the list being read has given in place of earlier lists' names so far.
    pub(crate) replacing: BTreeMap<usize, usize>,
    /// The natives list's signatures, read from it on the first lookup.
    pub(crate) native_signatures: natives::Signatures,
    /// The slots [`slots::derive`] named down their lines.
    pub slots: slots::Slots,
    /// What each program's functions were named by its own decompile, for the calls other programs make of them.
    pub roles: super::passes::names::across::Roles,
}

/// Why a names list was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NamesError {
    #[error("names list `{label}`, line {line}: {what}")]
    Line {
        label: String,
        line: usize,
        what: String,
    },
    #[error("names list `{label}` names nothing: it holds no `0xHASH name` line")]
    Empty { label: String },
    #[error("list of native labels `{label}` labels nothing: it holds no `0xHASH _LABEL` row")]
    NoLabel { label: String },
}

/// The column of a table of texts that says its rows are likely readings.
const LIKELY_COLUMN: &str = "likely";

/// The column of a table of texts that names the enum each row's hash is a value of.
const ENUM_COLUMN: &str = "enum_type_hash64";

/// What the rows of a list are, which its row of column names says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Table {
    /// Hashes, then the name they are the hashes of or the user's label for them.
    Names,
    /// A column named `text`: hashes, then the text they are the hashes of, which names no program, type or member.
    // ⚠ A vocabulary is large, and one name in thousands of a large one has the 32-bit hash of
    // some program or method by accident: under this column a row is the text of a constant only.
    Texts,
    /// A column named `text` and one named `likely`: texts of 32-bit hashes that a hash may meet by accident, read as likely readings only.
    LikelyTexts,
    /// A column named `text` and one named `enum_type_hash64`, at `at`: texts, each the name of the member of that enum whose value is the row's hash.
    EnumTexts { at: usize },
    /// `native_hash64`, `cell`:a native's hash, the index of one of its argument cells, and `Hash`.
    HashSlots,
    /// `owner_type_hash64`, `offset`: a type's hash, a byte offset as `0x` hex, and the name of the field there.
    Fields,
    /// `owner_type_hash64`, `slot`: a type's hash, a virtual slot, and the name of the method there; what a listing, which states no method record, is named by.
    Slots,
    /// `type_index`, `method_index`: a builtin type's index, a method's index, and the method's dotted path.
    Builtins,
    /// `index`, `name`: a builtin type's index and its name.
    BuiltinTypes,
    /// `hash`, `rva`: a native's hash and the address of its handler in the executable the scripts were built for.
    NativeAddresses,
    /// `enum_type_hash64`, `member`: an enum's type, the name of one of its members, and the member's value.
    EnumMembers,
    /// No hash and one word a line: candidates, which name only what their own hashes are found to be.
    Words,
    /// The vocabulary OpenRage keeps of a GTA VI install: under its first line, a kind or `--` and a name a line, read as words.
    Vocabulary,
}

impl Table {
    /// The table a first row of column names opens; `None` where the row is the first of the names.
    fn of(fields: &[&str]) -> Result<Option<Table>, String> {
        let column = |n: usize| fields.get(n).copied().unwrap_or("");
        if fields == VOCABULARY_HEAD.as_slice() {
            return Ok(Some(Table::Vocabulary));
        }
        Ok(Some(match (column(0), column(1)) {
            ("native_hash64", "cell") => Table::HashSlots,
            ("native_hash64", _) => {
                return Err(
                    "a table of native names is a natives list, not a names list".to_owned(),
                )
            }
            ("owner_type_hash64", "offset") => Table::Fields,
            ("owner_type_hash64", "slot") => Table::Slots,
            ("type_index", "method_index") => Table::Builtins,
            ("index", "name") => Table::BuiltinTypes,
            ("hash", "rva") => Table::NativeAddresses,
            ("enum_type_hash64", "member") => Table::EnumMembers,
            (first, _) if hash_of(first).is_some() => return Ok(None),
            (first, _) if function_key(first).is_some() => return Ok(None),
            _ if fields.contains(&"text") && fields.contains(&LIKELY_COLUMN) => Table::LikelyTexts,
            _ if fields.contains(&"text") => match fields.iter().position(|f| *f == ENUM_COLUMN) {
                Some(at) => Table::EnumTexts { at },
                None => Table::Texts,
            },
            _ => Table::Names,
        }))
    }
}

/// How one row was taken, with the count of what it newly named.
enum Taken {
    Nothing,
    Proved(usize),
    Trusted(usize),
    /// A word of a hashless list, with whether it is new.
    Word(bool),
    /// A row of a table of likely texts, with how many hashes it newly named.
    Likely(usize),
}

impl Names {
    pub fn native(&self, hash: u64) -> Option<&NativeName> {
        self.natives.as_ref()?.name(hash)
    }

    pub fn type_name(&self, hash: u64) -> Option<&str> {
        let listed = self.types.get(&hash).map(String::as_str);
        let word = || self.word64(Proof::Kept64, hash).filter(|w| written(w));
        listed.or_else(word)
    }

    /// The name of a type the listing calls `type_` and sixteen hex digits, or `type_` and a builtin's eight.
    pub fn listed_type(&self, listed: &str) -> Option<&str> {
        self.type_name(TypeKey::of_name(listed)?.0)
    }

    // ⚠ A word names a module, by the 64 bits of its file's hash, and never a program by its 32
    // alone: of a large list some word has any one program's hash. `bind_program` asks for both.
    pub fn program(&self, hash: u64) -> Option<&str> {
        let listed = self.programs.get(&hash).map(String::as_str);
        let word = || self.word64(Proof::Folded64, hash).filter(|w| written(w));
        listed.or_else(word)
    }

    /// The name of a module the listing calls `module_0x` and sixteen hex digits.
    pub fn listed_module(&self, listed: &str) -> Option<&str> {
        self.program(hashed(listed.strip_prefix("module_0x")?)?)
    }

    /// The name of the field at byte `offset` that the type `owner` declares.
    pub fn field(&self, owner: TypeKey, offset: u32) -> Option<&str> {
        self.fields.get(&(owner, offset)).map(String::as_str)
    }

    /// Takes off each slot name a table of slots read back as derived where `options` derive none, and each likely one where they write no likely slot name.
    pub fn settled(&mut self, options: &super::Options) {
        let names = options.on(super::Pass::SlotNames);
        let likely = names && options.on(super::Pass::SlotLikely);
        let gone: Vec<(TypeKey, u32)> = (self.slots.places.iter())
            .filter(|(_, grade)| !names || (!likely && grade.likely()))
            .map(|(place, _)| *place)
            .collect();
        for place in gone {
            self.slots.places.remove(&place);
            self.methods.remove(&place);
        }
    }

    /// The name of the method in virtual slot `slot` that the type `owner` declares.
    pub fn method(&self, owner: TypeKey, slot: u32) -> Option<&str> {
        self.methods.get(&(owner, slot)).map(String::as_str)
    }

    pub fn function(&self, function: FunctionKey) -> Option<&str> {
        self.functions.get(&function).map(String::as_str)
    }

    /// The member of the enum `ty` a list names for the value whose low `bytes` bytes `value` is; `None` where `value` holds more, or two members of the two readings of its sign.
    // A list states `-1` or `4294967295` for one value of four bytes, as its enum's sign has it.
    // A member a row of members names goes before the text of a hash.
    pub fn enum_member(&self, ty: TypeKey, value: u64, bytes: u32) -> Option<&str> {
        let none = self.enum_members.is_empty() && self.enum_hashes.is_empty();
        if none || !(1..=8).contains(&bytes) {
            return None;
        }
        let mask = match bytes {
            8 => u64::MAX,
            _ => (1u64 << (bytes * 8)) - 1,
        };
        if value & !mask != 0 {
            return None;
        }
        let negative = value >> (bytes * 8 - 1) != 0;
        let signed = if negative { value | !mask } else { value };
        let zero = self.enum_members.get(&(ty, value));
        let sign = self.enum_members.get(&(ty, signed));
        let listed = match (zero, sign) {
            (Some(a), Some(b)) if a != b => return None,
            (a, b) => a.or(b).map(String::as_str),
        };
        listed.or_else(|| self.enum_text(ty, value, bytes))
    }

    /// The text of the hash `value`, of `bytes` bytes, that a table of texts states is a value of the enum `ty`, as the name of its member; `None` where it is no identifier.
    // ⚠ Only the text a row proves: a hash two texts prove names nothing, and is no longer held.
    fn enum_text(&self, ty: TypeKey, value: u64, bytes: u32) -> Option<&str> {
        if !self.enum_hashes.contains(&(ty, value)) {
            return None;
        }
        let text = match bytes {
            4 => self.texts.get(&u32::try_from(value).ok()?),
            8 => self.texts64.get(&value),
            _ => None,
        };
        text.map(String::as_str).filter(|text| identifier(text))
    }

    /// The label a list of guesses gives the native `hash`, where no natives list names it.
    /// How many natives the names lists give a handler's hash of and no natives list names the list of labels at `list` labels.
    pub fn labelled_by(&self, list: usize) -> usize {
        let hashes: BTreeSet<u64> = self.native_hashes.values().copied().collect();
        let by = |hash: &u64| self.labels.get(hash).is_some_and(|(at, _)| *at == list);
        (hashes.iter())
            .filter(|hash| self.native(**hash).is_none() && by(hash))
            .count()
    }

    pub fn native_label(&self, hash: u64) -> Option<&NativeName> {
        if self.native(hash).is_some() {
            return None;
        }
        self.labels.get(&hash).map(|(_, label)| label)
    }

    /// The one text `hash` is the hash of in the user's vocabulary; `None` for a number too small, or too near -1, to be a name's hash.
    // ⚠ A text is half of the rule. One 32-bit value in 3,800 is the hash of some name of a list
    // of a million, so a constant shows as its text only where the names pass left it the kind
    // `Hash`: in a place the vocabulary is known to cover.
    pub fn text(&self, hash: u32) -> Option<&str> {
        let large = (0x1_0000..0xFFFF_0000).contains(&hash);
        let listed = self.texts.get(&hash).map(String::as_str);
        let unsure = || self.ambiguous.contains(&(Proof::Folded32, u64::from(hash)));
        let word = || self.words.folded32(hash).filter(|_| !unsure());
        listed.or_else(word).filter(|_| large)
    }

    /// [`Names::text`], or else the one text a list of likely readings gives `hash`; for where the likely readings are written.
    pub fn likely_text(&self, hash: u32) -> Option<&str> {
        let unsure = self.ambiguous.contains(&(Proof::Folded32, u64::from(hash)));
        let likely = || likely::text(&self.likely_texts, hash).filter(|_| !unsure);
        self.text(hash).or_else(likely)
    }

    /// The one text the 64-bit constant `hash` is the hash of; `None` for a value that fits 32 bits.
    pub fn text64(&self, hash: u64) -> Option<&str> {
        let wide = !matches!(hash >> 32, 0 | 0xFFFF_FFFF);
        let listed = self.texts64.get(&hash).map(String::as_str);
        listed
            .or_else(|| self.word64(Proof::Folded64, hash))
            .filter(|_| wide)
    }

    /// The name a field's record states the 64-bit hash `name_hash` of, where a list holds it.
    pub fn field_name(&self, name_hash: u64) -> Option<&str> {
        let listed = self.field_names.get(&name_hash).map(String::as_str);
        listed.or_else(|| self.word64(Proof::Kept64, name_hash))
    }

    /// The name a method's record states the 32-bit hash `name_hash` of, where a list holds it.
    // ⚠ From a hashless list only while its words are few: `words::METHOD_WORDS` has the chance.
    pub fn method_name(&self, name_hash: u32) -> Option<&str> {
        let listed = self.method_names.get(&name_hash).map(String::as_str);
        let unsure = || {
            self.ambiguous
                .contains(&(Proof::Kept32, u64::from(name_hash)))
        };
        listed.or_else(|| self.words.method(name_hash).filter(|_| !unsure()))
    }

    /// The word of a hashless list that the 64-bit `hash` is the hash of by `proof`.
    // A key that fits 32 bits is a program's or a builtin type's, which no word names.
    fn word64(&self, proof: Proof, hash: u64) -> Option<&str> {
        if hash >> 32 == 0 || self.ambiguous.contains(&(proof, hash)) {
            return None;
        }
        match proof {
            Proof::Kept64 => self.words.kept64(hash),
            Proof::Folded64 => self.words.folded64(hash),
            Proof::Folded32 | Proof::Kept32 => None,
        }
    }

    /// The hash of the native whose handler is at `rva`, where a supplied list states it.
    pub fn native_at(&self, rva: u32) -> Option<u64> {
        self.native_hashes.get(&rva).copied()
    }

    /// The dotted path of method `method` of the runtime's builtin type `ty`.
    pub fn builtin(&self, ty: u32, method: u32) -> Option<&str> {
        self.builtins.get(&(ty, method)).map(String::as_str)
    }

    /// Names virtual slot `slot` of `owner` as the method record stating it does, by the record's hash of the name; `false` where no list names that hash.
    // A name that is no identifier, `.ctor` among them, is no name a call is written with.
    pub fn bind_method(&mut self, name_hash: u32, owner: TypeKey, slot: u32) -> bool {
        let name = self.method_name(name_hash).filter(|n| identifier(n));
        let Some(name) = name.map(str::to_owned) else {
            return false;
        };
        self.methods.entry((owner, slot)).or_insert(name);
        true
    }

    /// Names the field at byte `offset` of `owner` as the field record stating it does, by the record's hash of the name; `false` where no list names that hash.
    pub fn bind_field(&mut self, name_hash: u64, owner: TypeKey, offset: u32) -> bool {
        let name = self.field_name(name_hash).filter(|n| identifier(n));
        let Some(name) = name.map(str::to_owned) else {
            return false;
        };
        self.fields.entry((owner, offset)).or_insert(name);
        true
    }

    /// Names each function of the program `program` that one of its `entries` states the hash of a name for, as the text a row with a hash proves that hash of; returns how many it newly named.
    // ⚠ A row's text only, never a hashless word: some word of a large list has any 32-bit hash.
    // A name the user gave the function stays. A hash stated at two functions, or a function
    // stated under two hashes, names neither.
    pub fn bind_entries(&mut self, program: u32, entries: &[EntryRow]) -> usize {
        let mut at_of: HashMap<u32, Option<u32>> = HashMap::new();
        let mut hash_at: HashMap<u32, Option<u32>> = HashMap::new();
        for entry in entries.iter().filter(|entry| entry.name != 0) {
            let at = at_of.entry(entry.name).or_insert(Some(entry.at));
            if *at != Some(entry.at) {
                *at = None;
            }
            let hash = hash_at.entry(entry.at).or_insert(Some(entry.name));
            if *hash != Some(entry.name) {
                *hash = None;
            }
        }
        let mut named = 0;
        for (hash, at) in at_of {
            let Some(at) = at.filter(|at| hash_at.get(at) == Some(&Some(hash))) else {
                continue;
            };
            let Some(text) = self.texts.get(&hash) else {
                continue;
            };
            let proved = literal_string_hash(text.to_ascii_lowercase().as_bytes()) == hash;
            if !(proved && identifier(text)) {
                continue;
            }
            if let Entry::Vacant(free) = self.functions.entry(FunctionKey::new(program, at)) {
                free.insert(text.clone());
                named += 1;
            }
        }
        named
    }

    /// Names each field and method record of `program` that a list names by the hash the record holds, and each entry function a list's text proves.
    pub fn bind(&mut self, program: &Program) {
        for ty in &program.types {
            for field in &ty.fields {
                self.bind_field(field.name, TypeKey(ty.name), field.offset);
            }
        }
        for method in &program.methods {
            let owner = program.types.get(method.owner as usize);
            if let (Some(owner), Some(slot)) = (owner, method.slot) {
                self.bind_method(method.name, TypeKey(owner.name), slot);
            }
        }
        self.bind_entries(program.program, &program.entries);
    }

    /// Names the program of 32-bit hash `program` as its file of 64-bit hash `file` is named, where that name's own 32-bit hash is `program`; `false` where no name has both hashes or the program has another name.
    // ⚠ The one way a word names a program: two hashes of one name, which no other name has by chance.
    pub fn bind_program(&mut self, program: u32, file: u64) -> bool {
        if file >> 32 == 0 {
            return false;
        }
        let Some(name) = self.program(file).map(str::to_owned) else {
            return false;
        };
        if literal_string_hash(name.to_ascii_lowercase().as_bytes()) != program {
            return false;
        }
        put(&mut self.programs, u64::from(program), &name).is_ok()
    }

    /// Each list read as a header names it: its label, with the rows that proved their own hashes and the rows taken on trust, or the words a hashless list gave; then each list of native labels, as guesses.
    pub fn sources(&self) -> Vec<String> {
        let rows = self.rows.iter().map(Some).chain(std::iter::repeat(None));
        let listed = self.lists.iter().zip(rows).enumerate();
        let mut said: Vec<String> = listed
            .map(|(n, (label, rows))| match rows {
                _ if self.candidates.get(n).is_some_and(|words| *words > 0) => {
                    let words = self.candidates.get(n).copied().unwrap_or(0);
                    format!(
                        "`{label}` ({words} word(s) with no hash, each a name only of what \
                         its own hashes are found to be)"
                    )
                }
                _ if self.likely_rows.get(n).is_some_and(|rows| *rows > 0) => format!(
                    "`{label}` ({} likely text(s), guesses a hash may meet by chance)",
                    self.likely_rows.get(n).copied().unwrap_or(0)
                ),
                Some((proved, trusted)) => format!(
                    "`{label}` ({proved} row(s) proved by their hash, {trusted} on trust{})",
                    self.in_place(n)
                ),
                None => format!("`{label}`"),
            })
            .collect();
        for (n, label) in self.label_lists.iter().enumerate() {
            let shown = (self.labels.iter())
                .filter(|(hash, (list, _))| *list == n && self.native(**hash).is_none())
                .count();
            said.push(format!(
                "`{label}` (labels (guesses): {shown} native(s) no natives list names, each \
                 written after `_` as a guess at what it does, and no name)"
            ));
        }
        said
    }

    /// What the list at `n` of `lists` gave in place of earlier lists' names, as a header says it after its rows.
    pub(crate) fn in_place(&self, n: usize) -> String {
        let Some(replaced) = self.replaced.get(n).filter(|replaced| !replaced.is_empty()) else {
            return String::new();
        };
        let each: Vec<String> = (replaced.iter())
            .map(|(earlier, count)| {
                let earlier = self.lists.get(*earlier).map_or("", String::as_str);
                format!("{count} builtin name(s) in place of `{earlier}`'s")
            })
            .collect();
        format!("; {}", each.join(", "))
    }

    /// Reads a names list; returns how many hashes, cells and indices it newly named, or how many words new to the names a hashless list gave.
    // ⚠ A proved row names by the function its hash is of the name by, and a short hash and a long
    // one are never the same function. A row taken on trust names a program by a hash of eight
    // digits or fewer, and both a type and a module by a longer one.
    // ⚠ On an error the lines before it stay read; a caller that goes on must start again.
    pub fn read_list(&mut self, label: &str, text: &str) -> Result<usize, NamesError> {
        let refused = |n: usize, what: String| NamesError::Line {
            label: label.to_owned(),
            line: n + 1,
            what,
        };
        let (mut proved, mut trusted, mut named) = (0usize, 0usize, 0usize);
        let (mut words, mut likely) = (0usize, 0usize);
        let mut table = Table::Names;
        let mut first_row = true;
        self.replacing.clear();
        for (n, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            let fields: Vec<&str> = match raw.contains('\t') {
                true => raw.split('\t').map(str::trim).collect(),
                false => raw.split_whitespace().collect(),
            };
            if std::mem::replace(&mut first_row, false) {
                // A list of words has no row of column names: its first row is its first word.
                if lone_word(&fields).is_some() {
                    table = Table::Words;
                } else if let Some(columns) = Table::of(&fields).map_err(|what| refused(n, what))? {
                    table = columns;
                    continue;
                }
            }
            match self.row(table, &fields).map_err(|what| refused(n, what))? {
                Taken::Nothing => {}
                Taken::Proved(new) => {
                    proved += 1;
                    named += new;
                }
                Taken::Trusted(new) => {
                    trusted += 1;
                    named += new;
                }
                Taken::Word(new) => {
                    words += 1;
                    named += usize::from(new);
                }
                Taken::Likely(new) => {
                    likely += 1;
                    named += new;
                }
            }
        }
        if proved + trusted + words + likely == 0 {
            return Err(NamesError::Empty {
                label: label.to_owned(),
            });
        }
        // At the list's own place in `lists`, whatever was pushed there with no entry before.
        self.candidates.resize(self.lists.len(), 0);
        self.candidates.push(words);
        self.likely_rows.resize(self.lists.len(), 0);
        self.likely_rows.push(likely);
        self.replaced.resize(self.lists.len(), BTreeMap::new());
        self.replaced.push(std::mem::take(&mut self.replacing));
        self.lists.push(label.to_owned());
        self.rows.push((proved, trusted));
        Ok(named)
    }

    /// Takes one row of a table.
    fn row(&mut self, table: Table, fields: &[&str]) -> Result<Taken, String> {
        let field = |n: usize| fields.get(n).copied().unwrap_or("");
        let hash = |n: usize| hash_of(field(n)).map(|(hash, _)| hash);
        let index = |n: usize| decimal(field(n));
        let shape = || Err("the row does not start as its column names say".to_owned());
        let again = |name: &str, held: String| format!("`{name}` here was `{held}` before");
        let new = match table {
            Table::Names => match function_key(field(0)) {
                Some(key) => return self.function_row(key, field(1)),
                None => return self.names_row(fields, false),
            },
            Table::Texts => return self.names_row(fields, true),
            Table::LikelyTexts => return likely::row(&mut self.likely_texts, fields),
            Table::EnumTexts { at } => {
                let rest: Vec<&str> = (fields.iter().enumerate())
                    .filter(|(n, _)| *n != at)
                    .map(|(_, field)| *field)
                    .collect();
                let taken = self.names_row(&rest, true)?;
                let of = field(at);
                if of.is_empty() || !matches!(taken, Taken::Proved(_)) {
                    return Ok(taken);
                }
                let ty = TypeKey::of_name(of).or_else(|| hash(at).map(TypeKey));
                let Some(ty) = ty else {
                    return Err(format!("`{of}` is no enum's type"));
                };
                for (value, _) in rest.iter().map_while(|field| hash_of(field)) {
                    self.enum_hashes.insert((ty, value));
                }
                return Ok(taken);
            }
            // ⚠ Any other line is refused, a row of hashes among them: a file that only opens
            // with one word is some other text, and read as words it would name nothing and say so
            // nowhere.
            Table::Words => {
                return match lone_word(fields) {
                    Some(word) => Ok(self.word(word)),
                    None => Err(NOT_A_WORD.to_owned()),
                };
            }
            // A line that is no name is passed over, as the vocabulary's own reader passes it.
            Table::Vocabulary => {
                return Ok(match fields {
                    [kind, name] if *kind == "--" || resource_kind(kind) => self.word(name),
                    _ => Taken::Nothing,
                });
            }
            Table::HashSlots => {
                let (Some(native), Some(cell)) = (hash(0), index(1)) else {
                    return shape();
                };
                if field(2) != "Hash" {
                    return Err(format!("`{}` is no kind of cell a list states", field(2)));
                }
                self.hash_slots.insert((native, cell))
            }
            Table::Fields => {
                let offset = hash(1).and_then(|offset| u32::try_from(offset).ok());
                let (Some(owner), Some(offset), name) = (hash(0), offset, field(2)) else {
                    return shape();
                };
                if name.is_empty() {
                    return Ok(Taken::Nothing);
                }
                if !identifier(name) {
                    return Err(format!("`{name}` is not a name"));
                }
                let key = (TypeKey(owner), offset);
                put(&mut self.fields, key, name).map_err(|held| again(name, held))?
            }
            Table::Slots => {
                let (Some(owner), Some(slot), name) = (hash(0), index(1), field(2)) else {
                    return shape();
                };
                if name.is_empty() {
                    return Ok(Taken::Nothing);
                }
                if !identifier(name) {
                    return Err(format!("`{name}` is not a name"));
                }
                let key = (TypeKey(owner), slot);
                let new = put(&mut self.methods, key, name).map_err(|held| again(name, held))?;
                // ⚠ A name the table says was derived keeps its grade: a likely one stays a likely reading.
                // Another table of slots may hold other words there: a list's word, then.
                let grade = slots::Grade::of_table(field(3)).flatten();
                if let (true, Some(grade)) = (new, grade) {
                    self.slots.places.insert(key, grade);
                }
                new
            }
            Table::Builtins => {
                let (Some(ty), Some(method), path) = (index(0), index(1), field(2)) else {
                    return shape();
                };
                if path.is_empty() {
                    return Ok(Taken::Nothing);
                }
                if !path.chars().all(spelled) {
                    return Err(format!("`{path}` is not a name"));
                }
                let list = self.lists.len();
                let from = &mut self.builtin_lists;
                let (new, earlier) = later(&mut self.builtins, from, (ty, method), path, list)
                    .map_err(|held| again(path, held))?;
                self.in_place_of(earlier);
                new
            }
            Table::NativeAddresses => {
                let rva = hash(1).and_then(|rva| u32::try_from(rva).ok());
                let (Some(native), Some(rva)) = (hash(0), rva) else {
                    return shape();
                };
                match self.native_hashes.insert(rva, native) {
                    Some(held) if held != native => {
                        return Err(format!(
                            "the handler at 0x{rva:08X} is of 0x{native:016X} here and of 0x{held:016X} before"
                        ));
                    }
                    held => held.is_none(),
                }
            }
            Table::EnumMembers => {
                let ty = TypeKey::of_name(field(0)).or_else(|| hash(0).map(TypeKey));
                let (Some(ty), member, Some(value)) = (ty, field(1), number(field(2))) else {
                    return shape();
                };
                if member.is_empty() {
                    return Ok(Taken::Nothing);
                }
                if !identifier(member) {
                    return Err(format!("`{member}` is not a name"));
                }
                // Two members of one value are one constant: the first named is written.
                match self.enum_members.entry((ty, value)) {
                    Entry::Occupied(_) => false,
                    Entry::Vacant(free) => {
                        free.insert(member.to_owned());
                        true
                    }
                }
            }
            Table::BuiltinTypes => {
                // A builtin type's key is its index under the top bit of 32.
                let builtin = index(0).filter(|n| *n < 0x8000_0000);
                let (Some(builtin), name) = (builtin, field(1)) else {
                    return shape();
                };
                if name.is_empty() {
                    return Ok(Taken::Nothing);
                }
                if !name.chars().all(spelled) {
                    return Err(format!("`{name}` is not a name"));
                }
                let key = u64::from(0x8000_0000 | builtin);
                let list = self.lists.len();
                let from = &mut self.builtin_type_lists;
                let (new, earlier) = later(&mut self.types, from, key, name, list)
                    .map_err(|held| again(name, held))?;
                self.in_place_of(earlier);
                new
            }
        };
        Ok(Taken::Trusted(usize::from(new)))
    }

    /// Holds `word` as a candidate.
    fn word(&mut self, word: &str) -> Taken {
        Taken::Word(Arc::make_mut(&mut self.words).add(word))
    }

    /// Counts a name the list being read gave in place of the name of the list at `earlier` of `lists`.
    fn in_place_of(&mut self, earlier: Option<usize>) {
        if let Some(earlier) = earlier {
            let count = self.replacing.entry(earlier).or_insert(0);
            *count = count.saturating_add(1);
        }
    }

    /// Reads a list of native labels the user marks as guesses: `0xHASH _LABEL` a line, or a table whose column names hold `hash` and `label`; returns how many natives it labels that no list of labels did.
    // ⚠ Never read unless the user asks for it. A label must open with `_`, as the community
    // writes a native's name it guessed, so that no call it is written in reads as named. A later
    // list's label stands in place of an earlier one's, and a list refused labels nothing.
    pub fn read_labels(&mut self, label: &str, text: &str) -> Result<usize, NamesError> {
        let refused = |n: usize, what: String| NamesError::Line {
            label: label.to_owned(),
            line: n + 1,
            what,
        };
        let mut columns = (0, 1);
        let mut first_row = true;
        let mut read: HashMap<u64, NativeName> = HashMap::new();
        for (n, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                continue;
            }
            let fields: Vec<&str> = match raw.contains('\t') {
                true => raw.split('\t').map(str::trim).collect(),
                false => raw.split_whitespace().collect(),
            };
            let field = |at: usize| fields.get(at).copied().unwrap_or("");
            if std::mem::replace(&mut first_row, false) && hash_of(field(0)).is_none() {
                let at = |name: &str| fields.iter().position(|field| *field == name);
                let (Some(hash_at), Some(label_at)) = (at("hash"), at("label")) else {
                    let what = "a table of labels names a `hash` and a `label` column".to_owned();
                    return Err(refused(n, what));
                };
                columns = (hash_at, label_at);
                continue;
            }
            let Some((hash, _)) = hash_of(field(columns.0)) else {
                let what = "the row holds no `0x` hash where its hash goes".to_owned();
                return Err(refused(n, what));
            };
            let written = field(columns.1);
            // A row of a native no guess was made of, or one only its hash spells, labels nothing.
            if written.is_empty() || written.starts_with("_0x") {
                continue;
            }
            let (namespace, name) = match written.split_once("::") {
                Some((namespace, name)) => (Some(namespace), name),
                None => (None, written),
            };
            let guess = name.len() > 1 && name.starts_with('_') && identifier(name);
            if !(guess && namespace.is_none_or(identifier)) {
                let what = format!("`{written}` is no label: one name that opens with `_`");
                return Err(refused(n, what));
            }
            let native = NativeName {
                namespace: namespace.map(str::to_owned),
                name: name.to_owned(),
                ..NativeName::default()
            };
            match read.get(&hash) {
                Some(held) if *held != native => {
                    let what =
                        format!("0x{hash:016X} is labelled `{native}` here and `{held}` before");
                    return Err(refused(n, what));
                }
                Some(_) => {}
                None => {
                    read.insert(hash, native);
                }
            }
        }
        if read.is_empty() {
            return Err(NamesError::NoLabel {
                label: label.to_owned(),
            });
        }
        let list = self.label_lists.len();
        let mut new = 0;
        for (hash, native) in read {
            new += usize::from(self.labels.insert(hash, (list, native)).is_none());
        }
        self.label_lists.push(label.to_owned());
        Ok(new)
    }

    /// Takes one row that names the function `key`, on trust: no hash of a function's name is stated anywhere.
    fn function_row(&mut self, key: FunctionKey, name: &str) -> Result<Taken, String> {
        if name.is_empty() {
            return Ok(Taken::Nothing);
        }
        if !identifier(name) {
            return Err(format!("`{name}` is not a name"));
        }
        let new = match self.functions.get(&key) {
            Some(held) if held == name => false,
            Some(held) => {
                let (program, at) = (key.program(), key.at());
                return Err(format!(
                    "the function at 0x{program:08X}:0x{at:X} is named `{name}` here and `{held}` before"
                ));
            }
            None => {
                self.functions.insert(key, name.to_owned());
                true
            }
        };
        Ok(Taken::Trusted(usize::from(new)))
    }

    /// Takes one row of hashes and a name: proved where every hash is a hash of the name, on trust where none is and the row is no text's.
    fn names_row(&mut self, fields: &[&str], text: bool) -> Result<Taken, String> {
        let hashes: Vec<(u64, bool)> = fields.iter().map_while(|f| hash_of(f)).collect();
        if hashes.is_empty() {
            return Err("the line starts with no `0x` hash".to_owned());
        }
        // A table keeps a row for a hash nothing names.
        let name = fields.get(hashes.len()).copied().unwrap_or("");
        if name.is_empty() {
            return Ok(Taken::Nothing);
        }
        let by: Vec<Vec<Proof>> = (hashes.iter())
            .map(|(hash, wide)| proofs(*hash, *wide, name, text))
            .collect();
        let passing = by.iter().filter(|proofs| !proofs.is_empty()).count();
        let mut named = 0;
        if passing == 0 {
            if text {
                return Err(format!("`{name}` is not the text the row's hash is of"));
            }
            if !name.chars().all(spelled) {
                return Err(format!("`{name}` is not a name"));
            }
            for (hash, wide) in hashes {
                let again = |held: String| twice(hash, name, &held);
                let program = put(&mut self.programs, hash, name).map_err(again)?;
                let ty = wide && put(&mut self.types, hash, name).map_err(again)?;
                named += usize::from(program || ty);
            }
            return Ok(Taken::Trusted(named));
        }
        // One of its columns is wrong, and which one no reader can say.
        if passing < hashes.len() {
            return Err(format!(
                "`{name}` has the hash of some of the row's hash columns and not of the others"
            ));
        }
        for ((hash, _), proofs) in hashes.iter().zip(by) {
            let mut new = false;
            for proof in proofs {
                new |= self.prove(proof, *hash, name, text)?;
            }
            named += usize::from(new);
        }
        Ok(Taken::Proved(named))
    }

    /// Takes `name` as what `proof` proves `hash` the hash of, as a text alone where `text`; `false` where that names nothing new.
    // ⚠ Two different names proved for one hash name nothing: the hash is of both, and no list
    // says which the program meant. A list of a million names holds about a hundred such pairs,
    // so this is no error. A label another row gave the hash on trust is one.
    fn prove(&mut self, proof: Proof, hash: u64, name: &str, text: bool) -> Result<bool, String> {
        if self.ambiguous.contains(&(proof, hash)) {
            return Ok(false);
        }
        let low = hash as u32;
        let folded = matches!(proof, Proof::Folded32 | Proof::Folded64);
        let took = match proof {
            Proof::Folded32 => take(&mut self.texts, low, name, folded),
            Proof::Kept32 => take(&mut self.method_names, low, name, folded),
            Proof::Kept64 => take(&mut self.field_names, hash, name, folded),
            Proof::Folded64 => take(&mut self.texts64, hash, name, folded),
        };
        // The names a program, a module and a type print under in code, which a label may hold too.
        let shared = match proof {
            _ if text => None,
            Proof::Folded32 | Proof::Folded64 => Some(&mut self.programs),
            Proof::Kept64 => Some(&mut self.types),
            Proof::Kept32 => None,
        };
        // A type's record hashes its full runtime name, which code writes in C#'s spelling.
        let shown = match (name.chars().all(spelled), proof) {
            (true, _) => Some(name.to_owned()),
            (false, Proof::Kept64) if !text => csharp(name, 0),
            (false, _) => None,
        };
        match took {
            Some(false) => Ok(false),
            Some(true) => {
                if let (Some(shared), Some(shown)) = (shared, shown) {
                    put(shared, hash, &shown).map_err(|held| twice(hash, &shown, &held))?;
                }
                Ok(true)
            }
            None => {
                if let Some(shared) = shared {
                    shared.remove(&hash);
                }
                self.ambiguous.insert((proof, hash));
                Ok(false)
            }
        }
    }

    /// The list naming the most of `hashes` and how many it names, `None` when none names any; a tie goes to the list given first.
    pub fn best_natives<'a>(
        lists: &'a [NativeDb],
        hashes: &BTreeSet<u64>,
    ) -> Option<(&'a NativeDb, usize)> {
        let mut best: Option<(&NativeDb, usize)> = None;
        for db in lists {
            let named = hashes.iter().filter(|h| db.name(**h).is_some()).count();
            if named > best.map_or(0, |(_, most)| most) {
                best = Some((db, named));
            }
        }
        best
    }

    /// The natives of `lists` as one list: [`Names::best_natives`]' list, each hash it leaves unnamed named as the first other list to name it does; `None` where no list names any of `hashes`.
    // ⚠ A list reads no entry whose name is only its hash: such a hash is another list's to name.
    pub fn merged_natives(lists: &[NativeDb], hashes: &BTreeSet<u64>) -> Option<NativeDb> {
        let (best, _) = Names::best_natives(lists, hashes)?;
        let mut merged = best.clone();
        for list in lists.iter().filter(|list| !std::ptr::eq(*list, best)) {
            merged.filled_from(list);
        }
        Some(merged)
    }
}

/// The natives a listing declares by hash, each with whether the listing itself names it.
pub fn declared_natives(declarations: &Declarations) -> BTreeMap<u64, bool> {
    let mut natives = BTreeMap::new();
    for (_, wrapper) in declarations.iter() {
        if let Target::Call(Callee::Native { name, hash, .. }) = &wrapper.target {
            // A name that is only the hash spelled `_0x..` names nothing.
            natives.insert(*hash, !name.starts_with("_0x"));
        }
    }
    natives
}

/// Names `key` in `map`; `false` when it already had this name, and the name it had when it had another.
// A program's hash folds case, so two lists may spell one name in two cases: the first stays.
fn put<K: Eq + Hash>(map: &mut HashMap<K, String>, key: K, name: &str) -> Result<bool, String> {
    match map.get(&key) {
        Some(held) if held.eq_ignore_ascii_case(name) => Ok(false),
        Some(held) => Err(held.clone()),
        None => {
            map.insert(key, name.to_owned());
            Ok(true)
        }
    }
}

/// Names `key` in `map` as the list at `list` of `lists` does, `from` holding which list each name is from: whether it is new, and the earlier list whose other name it stands in place of; the name held where this list already named it otherwise.
// ⚠ Only a name `from` says an earlier list gave: one list is refused two names, and a name no
// row of this kind gave stays the error it was.
fn later<K: Eq + Hash + Copy>(
    map: &mut HashMap<K, String>,
    from: &mut HashMap<K, usize>,
    key: K,
    name: &str,
    list: usize,
) -> Result<(bool, Option<usize>), String> {
    let same = map.get(&key).map(|held| held == name);
    match (same, from.get(&key).copied()) {
        (Some(true), _) => Ok((false, None)),
        (Some(false), Some(earlier)) if earlier != list => {
            map.insert(key, name.to_owned());
            from.insert(key, list);
            Ok((false, Some(earlier)))
        }
        _ => {
            let new = put(map, key, name)?;
            if new {
                from.insert(key, list);
            }
            Ok((new, None))
        }
    }
}

/// Enters `name` under `key` in a map only proved rows fill: whether it is new there, and `None` where another name was, which is taken out.
fn take<K: Eq + Hash>(
    map: &mut HashMap<K, String>,
    key: K,
    name: &str,
    folded: bool,
) -> Option<bool> {
    match map.get(&key) {
        Some(held) if held == name || (folded && held.eq_ignore_ascii_case(name)) => Some(false),
        Some(_) => {
            map.remove(&key);
            None
        }
        None => {
            map.insert(key, name.to_owned());
            Some(true)
        }
    }
}

/// What a hash that two rows label differently is refused with.
fn twice(hash: u64, name: &str, held: &str) -> String {
    format!("0x{hash:X} is named `{name}` here and `{held}` before")
}

/// The functions by which `hash` is the hash of `name`: of the two 32-bit ones for a short hash, of the two 64-bit ones for a long one; of the two that fold case alone where `text`.
fn proofs(hash: u64, wide: bool, name: &str, text: bool) -> Vec<Proof> {
    let lower = name.to_ascii_lowercase();
    let (kept, folded) = (name.as_bytes(), lower.as_bytes());
    let of = |proof: Proof| match proof {
        Proof::Folded32 => u64::from(literal_string_hash(folded)),
        Proof::Kept32 => u64::from(literal_string_hash(kept)),
        Proof::Kept64 => murmur_low(kept),
        Proof::Folded64 => murmur_low(folded),
    };
    let tried = match wide {
        true => [Proof::Folded64, Proof::Kept64],
        false => [Proof::Folded32, Proof::Kept32],
    };
    // The function that folds case is the first of each pair.
    let tried = &tried[..if text { 1 } else { 2 }];
    let passed = tried.iter().copied().filter(|proof| of(*proof) == hash);
    passed.collect()
}

/// Whether `name` may be written in code as it is: a dotted or scoped path.
fn written(name: &str) -> bool {
    name.chars().all(spelled)
}

/// Whether `c` may stand in a name written in code on trust: a dotted or scoped path's characters.
fn spelled(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':')
}

/// The most generic arguments, and the most nested types, one runtime name is spelled with.
const MOST_PARTS: usize = 64;
/// The deepest the arguments of a runtime name nest.
const MOST_DEPTH: u32 = 16;

/// A type's runtime name as C# writes it: a nested type after a `.` in place of `+`, and a generic instance as its type and arguments, the arity marks dropped; `None` for a name of any other mark, or of arguments its types do not take.
// The arguments of an instance of a nested type are those of every generic type it is in, in
// order: `Map`2+Keys<A, B>` is `Map<A, B>.Keys`.
fn csharp(name: &str, depth: u32) -> Option<String> {
    if depth > MOST_DEPTH {
        return None;
    }
    // An array of a type is spelled alike in both.
    if let Some(element) = name.strip_suffix("[]") {
        return Some(format!("{}[]", csharp(element, depth + 1)?));
    }
    let (base, args) = match name.split_once('<') {
        Some((base, rest)) => (base, arguments(rest.strip_suffix('>')?, depth + 1)?),
        None => (name, Vec::new()),
    };
    let mut left = args.into_iter();
    let mut parts = Vec::new();
    for part in base.split('+').take(MOST_PARTS + 1) {
        let (word, arity) = match part.split_once('`') {
            Some((word, arity)) => (word, arity.parse::<usize>().ok().filter(|n| *n > 0)?),
            None => (part, 0),
        };
        if word.is_empty() || !word.chars().all(spelled) {
            return None;
        }
        let taken: Vec<String> = left.by_ref().take(arity).collect();
        if taken.len() != arity {
            return None;
        }
        parts.push(match arity {
            0 => word.to_owned(),
            _ => format!("{word}<{}>", taken.join(", ")),
        });
    }
    (parts.len() <= MOST_PARTS && left.next().is_none()).then(|| parts.join("."))
}

/// The arguments of a runtime name's instance, split at its own commas, each in C#'s spelling.
fn arguments(list: &str, depth: u32) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let (mut open, mut from) = (0u32, 0);
    for (at, c) in list.char_indices() {
        match c {
            '<' => open = open.checked_add(1)?,
            '>' => open = open.checked_sub(1)?,
            ',' if open == 0 => {
                args.push(list[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
        if args.len() > MOST_PARTS {
            return None;
        }
    }
    args.push(list[from..].trim());
    (open == 0).then_some(())?;
    args.into_iter().map(|arg| csharp(arg, depth)).collect()
}

/// Whether `name` is one identifier, which a member is written as.
fn identifier(name: &str) -> bool {
    let starts = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    starts && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// What a line of a list of words that is not one word is refused with.
const NOT_A_WORD: &str = "the line is not one word of letters, digits and `_-+@./:$`, in a list \
                          that opens with one word and no hash";

/// The one field of a row that has one and no more, where it is a word and no hash.
// ⚠ The first row of a file decides that it is a list of words, so a word is narrow: the `{` a
// natives list opens with, kept in the same folder, is none.
fn lone_word<'f>(fields: &[&'f str]) -> Option<&'f str> {
    let mut filled = fields.iter().copied().filter(|field| !field.is_empty());
    let word = filled.next().filter(|word| hash_of(word).is_none())?;
    let letters = |c: char| c.is_alphanumeric() || "_-+@./:$".contains(c);
    (filled.next().is_none() && word.chars().all(letters)).then_some(word)
}

/// The function a `program:offset` field names: the program by its hash of eight digits or fewer, as `program_` and its eight, or by its name, whose lower-cased Jenkins hash a program's hash is; the offset in hex after `0x` or `func_`.
fn function_key(field: &str) -> Option<FunctionKey> {
    let (program, at) = field.rsplit_once(':')?;
    let digits = ["0x", "0X", "func_"]
        .iter()
        .find_map(|mark| at.strip_prefix(*mark))?;
    let hex = (1..=8).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    let at = hex
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()?;
    let stated = program
        .strip_prefix("program_")
        .filter(|digits| digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_hexdigit()));
    let program = match (hash_of(program), stated) {
        // Sixteen digits are a module's hash, which names no program's functions.
        (Some((_, true)), _) => return None,
        (Some((hash, false)), _) => u32::try_from(hash).ok()?,
        (None, Some(digits)) => u32::from_str_radix(digits, 16).ok()?,
        (None, None) if !program.is_empty() && program.chars().all(spelled) => {
            literal_string_hash(program.to_ascii_lowercase().as_bytes())
        }
        (None, None) => return None,
    };
    Some(FunctionKey::new(program, at))
}

/// The 64 bits a value of an enum's row spells: decimal with or without a sign, or `0x` hex.
fn number(field: &str) -> Option<u64> {
    if let Some((bits, _)) = hash_of(field) {
        return Some(bits);
    }
    let signed = field.parse::<i64>().ok().map(|value| value as u64);
    signed.or_else(|| field.parse::<u64>().ok())
}

/// Whether `kind` is the two characters the vocabulary writes a resource's kind as.
fn resource_kind(kind: &str) -> bool {
    kind.len() == 2 && kind.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The hash a `0x` field spells, and whether it has more digits than a 32-bit hash.
fn hash_of(field: &str) -> Option<(u64, bool)> {
    let digits = field
        .strip_prefix("0x")
        .or_else(|| field.strip_prefix("0X"))?;
    let hex = (1..=16).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    let hash = hex
        .then(|| u64::from_str_radix(digits, 16).ok())
        .flatten()?;
    Some((hash, digits.len() > 8))
}

/// The hash sixteen hex digits spell.
fn hashed(digits: &str) -> Option<u64> {
    let hex = digits.len() == 16 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    hex.then(|| u64::from_str_radix(digits, 16).ok()).flatten()
}

/// The index decimal digits spell.
fn decimal(digits: &str) -> Option<u32> {
    let all = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    all.then(|| digits.parse().ok()).flatten()
}

#[cfg(test)]
mod tests;
