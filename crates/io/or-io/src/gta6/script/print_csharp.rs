//! What makes the readable form the C# a person writes: the profile a header names, and the
//! spellings C# needs where a name of the game is no C# name.

use std::collections::{BTreeMap, BTreeSet};

use crate::gta6::script::ir::{
    Callee, Expr, ExprSugar, FunctionKey, Kind, Returns, Scalar, Stmt, StoreKind, TypeKey, Var,
    Width,
};
use crate::gta6::script::names::Names;
use crate::gta6::script::project::FieldFacts;
use crate::gta6::script::tree;
use crate::gta6::script::{Options, Pass, Profile};

use super::{bits, reread, unkinded, Writer};

/// What a header says of the profile the passes on make, with the likely readings it writes, or those it leaves out where they are fewer.
// ⚠ The header's line stays one: every likely pass is named by `script passes`, so all of them on is said as such.
pub(super) fn profile_said(options: &Options) -> String {
    let (on, off): (Vec<Pass>, Vec<Pass>) = (Pass::ALL.into_iter())
        .filter(|pass| pass.likely())
        .partition(|pass| options.on(*pass));
    let named = |passes: &[Pass]| {
        passes
            .iter()
            .map(|pass| pass.name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match options.profile() {
        Profile::Exact => "exact (what the code or a list states)".to_owned(),
        Profile::Source if off.is_empty() => "source (also every likely reading)".to_owned(),
        Profile::Source if off.len() < on.len() => {
            format!("source (also every likely reading but {})", named(&off))
        }
        Profile::Source => format!("source (also likely readings: {})", named(&on)),
    }
}

/// What a header says of a cell put where an integer is taken with no cast, where `implied-casts` is on.
pub(super) const IMPLIED: &str = "a Cell assigned, stored, passed or returned where a variable, a \
                                  field, a parameter or a head of an integer takes it is its low \
                                  bytes as that integer, and a read of a field the text names, as \
                                  wide as the integer it is declared or of no kind, is that \
                                  integer: the cast C# would want is the place's to say";

/// The words C# reserves, which a name takes only after an `@`.
const KEYWORDS: [&str; 77] = [
    "abstract",
    "as",
    "base",
    "bool",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "checked",
    "class",
    "const",
    "continue",
    "decimal",
    "default",
    "delegate",
    "do",
    "double",
    "else",
    "enum",
    "event",
    "explicit",
    "extern",
    "false",
    "finally",
    "fixed",
    "float",
    "for",
    "foreach",
    "goto",
    "if",
    "implicit",
    "in",
    "int",
    "interface",
    "internal",
    "is",
    "lock",
    "long",
    "namespace",
    "new",
    "null",
    "object",
    "operator",
    "out",
    "override",
    "params",
    "private",
    "protected",
    "public",
    "readonly",
    "ref",
    "return",
    "sbyte",
    "sealed",
    "short",
    "sizeof",
    "stackalloc",
    "static",
    "string",
    "struct",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "uint",
    "ulong",
    "unchecked",
    "unsafe",
    "ushort",
    "using",
    "virtual",
    "void",
    "volatile",
    "while",
];

/// A name as C# takes it: one C# reserves after an `@`, any other as it is.
pub(in crate::gta6::script) fn ident(name: &str) -> String {
    match KEYWORDS.contains(&name) {
        true => format!("@{name}"),
        false => name.to_owned(),
    }
}

/// The name a class is declared under: its own where that is one C# name, else the names its shown form is made of joined by `_`, each by its last part unless `qualified`.
// ⚠ C# declares no instantiation of a generic type: `Dictionary<long, Delegate>` is declared
// `Dictionary_Int64_Delegate`, and its uses keep the form they are shown in.
pub(in crate::gta6::script) fn declared_name(shown: &str, qualified: bool) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    if !shown.is_empty() && shown.bytes().all(plain) && !shown.as_bytes()[0].is_ascii_digit() {
        return ident(shown);
    }
    let mut parts: Vec<String> = Vec::new();
    for name in shown.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.')) {
        let segments: Vec<&str> = name.split('.').filter(|part| !part.is_empty()).collect();
        let kept = match qualified {
            true => segments.join("_"),
            false => segments
                .last()
                .map(|last| (*last).to_owned())
                .unwrap_or_default(),
        };
        if !kept.is_empty() {
            parts.push(kept);
        }
    }
    let joined = parts.join("_");
    match joined.as_bytes().first() {
        Some(b) if !b.is_ascii_digit() => joined,
        _ => format!("_{joined}"),
    }
}

/// The bytes of the comment a file opens with: its first lines that are comments.
pub(in crate::gta6::script) fn header_len(text: &str) -> usize {
    let header = text.split_inclusive('\n');
    header
        .take_while(|line| line.starts_with("//"))
        .map(str::len)
        .sum()
}

/// The runtime's types C# names by a keyword.
const PRIMITIVES: [(&str, &str); 15] = [
    ("System.Object", "object"),
    ("System.String", "string"),
    ("System.Boolean", "bool"),
    ("System.Char", "char"),
    ("System.SByte", "sbyte"),
    ("System.Byte", "byte"),
    ("System.Int16", "short"),
    ("System.UInt16", "ushort"),
    ("System.Int32", "int"),
    ("System.UInt32", "uint"),
    ("System.Int64", "long"),
    ("System.UInt64", "ulong"),
    ("System.Single", "float"),
    ("System.Double", "double"),
    ("System.Decimal", "decimal"),
];

/// The namespace each type a list names by a dotted name lies in, by the name's last part: of a generic definition `Dictionary_2` that part is also `Dictionary`, as its instances are written.
fn namespaced(names: &Names) -> BTreeMap<String, BTreeSet<String>> {
    let full: BTreeSet<&str> = names.types.values().map(String::as_str).collect();
    let mut by_short: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for name in &full {
        // ⚠ A part before the last that is a type itself makes a nested type, of no namespace.
        let Some((space, short)) = name.rsplit_once('.') else {
            by_short
                .entry((*name).to_owned())
                .or_default()
                .insert(String::new());
            continue;
        };
        if full.contains(space) {
            continue;
        }
        let mut shorts = vec![short];
        if let Some((open, arity)) = short.rsplit_once('_') {
            if !open.is_empty() && !arity.is_empty() && arity.bytes().all(|b| b.is_ascii_digit()) {
                shorts.push(open);
            }
        }
        for short in shorts {
            by_short
                .entry(short.to_owned())
                .or_default()
                .insert(space.to_owned());
        }
    }
    by_short
}

/// Calls `each` with every dotted name of code in `text`, outside strings and comments, by where it starts and ends.
pub(in crate::gta6::script) fn each_path(text: &str, each: &mut dyn FnMut(usize, usize)) {
    let bytes = text.as_bytes();
    let named = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'@';
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            quote @ (b'"' | b'\'') => {
                i += 1;
                while i < bytes.len() && bytes[i] != quote && bytes[i] != b'\n' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b if named(b) && !b.is_ascii_digit() && (i == 0 || bytes[i - 1] != b'.') => {
                let start = i;
                loop {
                    while i < bytes.len() && named(bytes[i]) {
                        i += 1;
                    }
                    let next = bytes.get(i + 1).copied();
                    match (bytes.get(i), next) {
                        (Some(b'.'), Some(n)) if named(n) && !n.is_ascii_digit() => i += 1,
                        _ => break,
                    }
                }
                each(start, i);
            }
            b if named(b) => {
                while i < bytes.len() && named(bytes[i]) {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
}

/// How a file writes the runtime's types: a type of a namespace it uses by its last part, where no other type a list or the file names has that part, and one C# has a keyword for by the keyword.
pub(in crate::gta6::script) struct Spelling {
    by_short: BTreeMap<String, BTreeSet<String>>,
    declared: BTreeSet<String>,
    spaces: BTreeSet<String>,
}

impl Spelling {
    /// The spelling of a file whose `using` lines name `spaces` and which declares the classes `declared`.
    pub(in crate::gta6::script) fn of(
        names: &Names,
        declared: &BTreeSet<String>,
        spaces: BTreeSet<String>,
    ) -> Spelling {
        Spelling {
            by_short: namespaced(names),
            declared: declared.clone(),
            spaces,
        }
    }

    /// The namespace of the file's `using` lines a type's last part names it in, where it names one alone.
    fn alone(&self, short: &str) -> Option<&str> {
        let spaces = self.by_short.get(short)?;
        let one = spaces.len() == 1 && !self.declared.contains(short);
        let space = spaces.iter().next().filter(|_| one)?;
        self.spaces.contains(space).then_some(space.as_str())
    }

    /// `text` as the file writes it, with the namespaces cut off its paths put in `used`.
    pub(in crate::gta6::script) fn respelled(
        &self,
        text: &str,
        used: &mut BTreeSet<String>,
    ) -> String {
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        each_path(text, &mut |start, end| {
            let path = &text[start..end];
            let primitive = PRIMITIVES.iter().find(|(full, _)| {
                path.strip_prefix(full)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            });
            if let Some((full, keyword)) = primitive {
                out.push_str(&text[from..start]);
                out.push_str(keyword);
                from = start + full.len();
                return;
            }
            // The longest namespace the path starts with whose next part is a type of it.
            let mut cut = None;
            for (at, _) in path.match_indices('.') {
                let (space, rest) = (&path[..at], &path[at + 1..]);
                let short = rest.split('.').next().unwrap_or(rest);
                if self.alone(short) == Some(space) {
                    cut = Some((at, space));
                }
            }
            if let Some((at, space)) = cut {
                out.push_str(&text[from..start]);
                from = start + at + 1;
                used.insert(space.to_owned());
            }
        });
        out.push_str(&text[from..]);
        out
    }
}

/// How the printer writes the empty `System.Guid`, which binds only under `using System`.
const GUID_EMPTY: &str = "Guid.Empty";

/// `body` with each type of a namespace written by its last part, where no other type a list or the file names and no name the code starts a path with has that part; and the namespaces so written, for the `using` lines.
// ⚠ A runtime type C# has a keyword for is written by the keyword wherever its dotted name stands.
// ⚠ A namespace one of whose types' last parts the code already starts a path with is used by
// no `using` line: a reader of the file could not tell that path from one cut short.
pub(in crate::gta6::script) fn shortened(
    body: &str,
    names: &Names,
    declared: &BTreeSet<String>,
) -> (String, Vec<String>) {
    let by_short = namespaced(names);
    let mut heads: BTreeSet<&str> = BTreeSet::new();
    let mut guid = false;
    each_path(body, &mut |start, end| {
        let path = &body[start..end];
        // The printer's own `Guid.Empty` is `System.Guid.Empty` cut short already.
        guid |= path == GUID_EMPTY;
        if path != GUID_EMPTY {
            heads.insert(path.split_once('.').map_or(path, |(head, _)| head));
        }
    });
    let mut usable: BTreeSet<String> = by_short.values().flatten().cloned().collect();
    for head in heads {
        if let Some(spaces) = by_short.get(head).filter(|spaces| spaces.len() == 1) {
            usable.retain(|space| !spaces.contains(space));
        }
    }
    let spelling = Spelling {
        by_short,
        declared: declared.clone(),
        spaces: usable,
    };
    let mut used = BTreeSet::new();
    let out = spelling.respelled(body, &mut used);
    // ⚠ Not where a head of the code keeps `System`'s types from being cut short.
    let listed = spelling
        .by_short
        .values()
        .any(|spaces| spaces.contains("System"));
    if guid && (spelling.spaces.contains("System") || !listed) {
        used.insert("System".to_owned());
    }
    (out, used.into_iter().collect())
}

/// Whether every label of a switch's cases is a number an `int` holds and no sign makes negative: a switch on the low 32 bits then needs no `uint`.
pub(super) fn int_labels(cases: &[tree::Case]) -> bool {
    let mut labels = cases.iter().flat_map(|case| &case.labels).flatten();
    labels.all(|label| (0..=i64::from(i32::MAX)).contains(label))
}

/// The integer a kind is, as the reading of that many bytes: `None` for any other kind.
fn integer(kind: &Kind) -> Option<Scalar> {
    match kind {
        Kind::I8 => Some(Scalar::I8),
        Kind::U8 => Some(Scalar::U8),
        Kind::I16 => Some(Scalar::I16),
        Kind::U16 => Some(Scalar::U16),
        Kind::I32 => Some(Scalar::I32),
        Kind::U32 | Kind::Hash => Some(Scalar::U32),
        Kind::I64 => Some(Scalar::I64),
        Kind::U64 => Some(Scalar::U64),
        _ => None,
    }
}

/// Whether C# turns a value of the integer `from` into the integer `to` with no cast: the same integer, or a wider one that holds every value of it.
pub(super) fn widens(from: Scalar, to: Scalar) -> bool {
    let signed = |s: Scalar| matches!(s, Scalar::I8 | Scalar::I16 | Scalar::I32 | Scalar::I64);
    match from == to {
        true => true,
        false if from.bytes() >= to.bytes() => false,
        // A signed number has no unsigned home, and an unsigned one a signed home of more bytes.
        false => signed(to) || !signed(from),
    }
}

impl Writer<'_> {
    /// Whether the casts a typed place says are left out: true C# with `implied-casts` on.
    pub(super) fn implies(&self) -> bool {
        self.sharp && self.options.on(Pass::ImpliedCasts)
    }

    /// The field of a class the text names where it writes a read or a store of `addr` at `offset`, of whatever width: the base is proved to hold an object of that class, whose own field or whose base's lies there.
    // ⚠ The first bytes of what a variable holds are written `*p`, which names no field: only
    // the receiver's are `this.f_0`.
    fn field_named(&self, addr: &Expr, offset: u32) -> Option<&FieldFacts> {
        if !(self.implies() && self.options.on(Pass::Fields)) {
            return None;
        }
        let base = bits(addr);
        if matches!(base, Expr::ByteOffset { .. } | Expr::AddrOf { .. }) {
            return None;
        }
        let own = self.bound.is_none() && matches!(base, Expr::Var(var) if self.this == Some(*var));
        if offset == 0 && !own {
            return None;
        }
        let Kind::Object(name) = self.kind_of(base) else {
            return None;
        };
        self.project.field(TypeKey::of_name(&name)?, offset)
    }

    /// The field of a class that `addr` and `offset` name in the text, as wide as `bytes`.
    // ⚠ The text names that field whatever proved the access one: `p.f_18` of a `p` declared of a
    // class is read by C# as the class's `f_18`, so the cast of a read as wide as it says nothing.
    pub(super) fn named_field(&self, addr: &Expr, offset: u32, bytes: u32) -> Option<&FieldFacts> {
        self.field_named(addr, offset)
            .filter(|field| field.bytes == bytes)
    }

    /// Whether a read of `ty` at `offset` from `addr` reads a field the text names as what it is declared: its own kind, or the int four bytes of no kind read bare are.
    pub(super) fn reads_as_declared(&self, ty: Scalar, addr: &Expr, offset: u32) -> bool {
        let field = self.named_field(addr, offset, ty.bytes());
        field.is_some_and(|field| field.kind == ty.kind() || unkinded(field, ty))
    }

    /// The kind C# reads the text of `e` as, where the printer knows it: `Kind::Unknown` for a `Cell`, `None` where the text may be of a kind the tree does not say.
    // ⚠ The kinds pass's own reading of a call is what a list of the runtime says: the head of a
    // script function the call names says its own result, and a natives list its native's.
    fn written_kind(&self, e: &Expr) -> Option<Kind> {
        let stated = self.kind_of(e);
        match e {
            Expr::Var(Var::Global { .. }) if stated != Kind::Unknown => Some(stated),
            Expr::Var(Var::Global {
                program,
                offset,
                statics,
            }) => {
                // ⚠ As its program declares it: the kind it states, else the one every access
                // agrees on, which a global whose address is handed on is declared `Cell` for.
                let info = self.project.programs.get(program);
                let listed = info.and_then(|info| match statics {
                    true => info.statics.get(offset),
                    false => info.globals.get(offset),
                });
                let cell = self.project.cell(*program, *offset, *statics);
                let held = cell.and_then(crate::gta6::script::emit::held);
                Some(listed.or(held).cloned().unwrap_or(Kind::Unknown))
            }
            Expr::Var(var) => match self.head.vars.get(var) {
                Some(info) if info.width == Width::Cells => None,
                Some(info) => Some(info.kind.clone()),
                None => Some(Kind::Unknown),
            },
            Expr::Call { .. } if stated != Kind::Unknown => Some(stated),
            // The runtime's own methods of an `int` result.
            Expr::Call {
                callee: Callee::Builtin { path, .. },
                returns: Some(1),
                ..
            } if path == "System.Convert.ToInt32"
                || path.ends_with(".GetHashCode")
                || path.ends_with(".CompareTo") =>
            {
                Some(Kind::I32)
            }
            Expr::Call {
                callee: Callee::Local { at, .. },
                returns: Some(1),
                ..
            } => Some(self.yielded(FunctionKey::new(self.head.program, *at))),
            Expr::Call {
                callee: Callee::Import { program, at, .. },
                returns: Some(1),
                ..
            } => Some(self.yielded(FunctionKey::new(*program, *at))),
            // The head a slot's call is written against is that of the function it resolves to.
            Expr::Call {
                callee: Callee::Virtual { ty, slot, .. },
                returns: Some(1),
                ..
            } => {
                let function = self.project.slot(TypeKey::of_name(ty)?, *slot)?;
                Some(self.yielded(function))
            }
            Expr::Call {
                callee: Callee::Native { hash, .. },
                returns: Some(1),
                ..
            } => {
                let listed = self.names.native(*hash).and_then(|n| n.returns.as_deref());
                // A number of a list's own type names, `Ped` or `Any`, is a cell to C#.
                let cell = |ty: &str| {
                    !(matches!(ty, "float" | "BOOL" | "Hash" | "Vector3") || ty.ends_with('*'))
                };
                match listed {
                    Some("int") => Some(Kind::I32),
                    Some("Hash") => Some(Kind::U32),
                    Some(ty) if !cell(ty) => None,
                    _ => Some(Kind::Unknown),
                }
            }
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: inner,
            } if self.options.on(Pass::Fields) => match &**inner {
                Expr::Load {
                    ty: Scalar::U64,
                    offset,
                    ..
                } if self
                    .project
                    .field(*owner, *offset)
                    .is_some_and(|field| field.bytes == 8 && field.kind == Kind::Unknown) =>
                {
                    Some(Kind::Unknown)
                }
                _ => (stated != Kind::Unknown).then_some(stated),
            },
            Expr::Load {
                ty: Scalar::U64,
                addr,
                offset,
            } if self
                .field_named(addr, *offset)
                .is_some_and(|field| field.bytes == 8 && field.kind == Kind::Unknown) =>
            {
                Some(Kind::Unknown)
            }
            _ => (stated != Kind::Unknown).then_some(stated),
        }
    }

    /// The result the head of the script function `key` is written with: what its signature states, else `Kind::Unknown`, a `Cell`.
    fn yielded(&self, key: FunctionKey) -> Kind {
        match self.project.signatures.get(&key) {
            Some(sig) if sig.returns == 1 => sig.result.clone(),
            _ => Kind::Unknown,
        }
    }

    /// Whether C# turns the text of `e` into the integer `to` unasked as the code does: an integer that widens into it, or a `Cell`, which turns by its low bytes.
    fn turns_into(&self, e: &Expr, to: Scalar) -> bool {
        match self.written_kind(e) {
            Some(kind) => match integer(&kind) {
                Some(from) => widens(from, to),
                None => kind == Kind::Unknown,
            },
            None => false,
        }
    }

    /// `value` as a place of the integer `to` takes it, where the place says the reading a cast would: a constant in the range of `to` bare, and a reading as wide as `to` of a value C# turns into `to` unasked, without its cast.
    // ⚠ A value of no proved kind is a `Cell`, which turns into any integer by its low bytes, as
    // the store or the assignment takes them; a value of a stated kind turns only by widening.
    // With `bare`, a value under no cast of its own is one C# turns into `to` unasked too: the
    // narrowing a store does says no more than the field it fills.
    pub(super) fn implied(&mut self, to: Scalar, value: &Expr, bare: bool) -> Option<String> {
        if !self.implies() || !to.kind().is_integer() || to.bytes() == 8 {
            return None;
        }
        match bits(value) {
            // ⚠ A variable holds the whole cell the reading makes: only a store keeps the low
            // bytes whatever the reading, so elsewhere the reading must be the integer itself.
            Expr::Cast { to: read, e }
                if read.bytes() == to.bytes()
                    && read.kind().is_integer()
                    && (bare || *read == to) =>
            {
                // A constant under the cast is spelled by `stored`, which knows its bits.
                let constant = matches!(bits(e), Expr::Const(_));
                (self.turns_into(e, to) && !constant).then(|| self.value(e))
            }
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e,
            } if self.options.on(Pass::Fields)
                && matches!(
                    &**e,
                    Expr::Load { ty, .. }
                        if ty.bytes() == to.bytes() && ty.kind().is_integer() && (bare || *ty == to)
                ) =>
            {
                let Expr::Load { ty, addr, offset } = &**e else {
                    return None;
                };
                // ⚠ A field the text names is read by C# as what it is declared, of its own width.
                let fits = match self.project.field(*owner, *offset) {
                    None => true,
                    Some(field) if field.bytes == 8 && field.kind == Kind::Unknown => true,
                    Some(field) if field.bytes != ty.bytes() => false,
                    Some(field) => match integer(&field.kind) {
                        Some(from) => widens(from, to),
                        None => field.kind == Kind::Unknown,
                    },
                };
                fits.then(|| {
                    format!(
                        "{}{}",
                        self.field_base(addr),
                        self.field_name(Some(*owner), *offset)
                    )
                })
            }
            Expr::Load { ty, addr, offset }
                if ty.bytes() == to.bytes() && ty.kind().is_integer() && (bare || *ty == to) =>
            {
                // ⚠ A field the text names is read by C# as what it is declared, of its own width.
                let fits = match self.field_named(addr, *offset) {
                    None => true,
                    Some(field) if field.bytes == 8 && field.kind == Kind::Unknown => true,
                    Some(field) if field.bytes != ty.bytes() => false,
                    Some(field) => match integer(&field.kind) {
                        Some(from) => widens(from, to),
                        None => field.kind == Kind::Unknown,
                    },
                };
                fits.then(|| self.place_of(addr, *offset, false, Some(ty.bytes())).0)
            }
            Expr::Const(c) if c.kind.is_integer() || c.kind == Kind::Unknown => {
                let (text, _) = self.constant(&reread(to, c));
                // A bare number C# reads as an `int`, which a place of fewer bytes takes only in its range.
                let digits = text.bytes().all(|b| b.is_ascii_digit() || b == b'-');
                digits.then_some(text)
            }
            other if bare => self.turns_into(other, to).then(|| self.value(other)),
            _ => None,
        }
    }

    /// `value` as a variable of `kind` takes it, where the variable's integer says the reading a cast would.
    pub(super) fn assigned_implied(&mut self, kind: Option<&Kind>, value: &Expr) -> Option<String> {
        let to = integer(kind?)?;
        match bits(value) {
            // A constant is spelled as the variable's own rule spells it.
            Expr::Const(_) => None,
            _ => self.implied(to, value, false),
        }
    }

    /// `value` as a function whose head says it yields an integer returns it, where that integer says the reading a cast would.
    pub(super) fn returned_implied(&mut self, value: &Expr) -> Option<String> {
        let key = FunctionKey::new(self.head.program, self.head.at);
        let sig = self.project.signatures.get(&key)?;
        let headed = self.task.is_none() && self.head.returns == Returns::Cell && sig.returns == 1;
        let result = sig.result.clone();
        headed.then_some(())?;
        self.assigned_implied(Some(&result), value)
    }

    /// `e`, a reading of a field the text names as an integer of the field's width, read as the field's own integer: what a test against zero of it needs no cast for.
    pub(super) fn zero_retyped(&self, e: &Expr) -> Option<Expr> {
        if !self.implies() {
            return None;
        }
        let (load, owner) = match e {
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: inner,
            } => (&**inner, Some(*owner)),
            other => (other, None),
        };
        let Expr::Load { ty, addr, offset } = load else {
            return None;
        };
        let field = match owner {
            Some(owner) => self.project.field(owner, *offset),
            None => self.named_field(addr, *offset, ty.bytes()),
        };
        let field = field.filter(|field| field.bytes == ty.bytes())?;
        let own = integer(&field.kind).filter(|own| own.bytes() == ty.bytes() && own != ty)?;
        let read = Expr::Load {
            ty: own,
            addr: addr.clone(),
            offset: *offset,
        };
        Some(match owner {
            Some(owner) => Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: Box::new(read),
            },
            None => read,
        })
    }

    /// `value` as a store of `to` takes it into a field the text names, as wide as the store and of an integer or of no kind, where the field says the reading a cast would.
    pub(super) fn store_implied(
        &mut self,
        to: Scalar,
        addr: &Expr,
        offset: u32,
        value: &Expr,
    ) -> Option<String> {
        let field = self.named_field(addr, offset, to.bytes())?;
        let target = match &field.kind {
            Kind::Unknown => to,
            kind => integer(kind)?,
        };
        self.implied(target, value, true)
    }

    /// The value a store of `owner`'s field read as one takes, where the field is of an integer or of no kind and as wide as the store: what [`Writer::implied`] writes.
    pub(super) fn field_implied(&mut self, owner: TypeKey, store: &Stmt) -> Option<String> {
        let Stmt::Store {
            kind,
            offset,
            value,
            ..
        } = store
        else {
            return None;
        };
        let to = match kind {
            StoreKind::U8 => Scalar::U8,
            StoreKind::U16 => Scalar::U16,
            StoreKind::I32 => Scalar::I32,
            StoreKind::U64 | StoreKind::Ref => return None,
        };
        let field = self.project.field(owner, *offset)?;
        let target = match (&field.kind, field.bytes == to.bytes()) {
            (_, false) => return None,
            (Kind::Unknown, true) => to,
            (kind, true) => integer(kind)?,
        };
        self.implied(target, value, true)
    }
}

#[cfg(test)]
#[path = "print_csharp_tests.rs"]
mod tests;
