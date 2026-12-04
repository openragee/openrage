//! Writing the structured form as text: readable C#-like source, and the listing's own syntax
//! again, so that what was read can be read back.
//!
//! The readable form changes nothing of the tree. It leaves unwritten what the tree already
//! says: a cast of a value of that very kind, a 64-bit reading where every bit counts alike, a
//! zero test of a truth value. Memory prints as `p->f_10`, the field at byte 0x10 of what `p`
//! points at, or `v.f_10` for byte 0x10 of the variable `v` itself, and a variable is declared
//! where it is first assigned. With `fields` on, a variable of one cell can only be gone
//! through and one of several only read in place, so the dot says both by the width the
//! variable is declared with: `p.f_10` through `p`, and `(&p)->f_10` for the frame after it.
//!
//! The readable form is written two ways. With the four first passes alone it is what it always
//! was, byte for byte. With any other pass on it is true C#: a C# parser reads every line, and
//! no operator, cast or literal says to C# anything but what the tree means.
//!
//! ⚠ `(float)x` in the form of old is the listing's `as_f32(x)`: the low bits of `x` read as a
//! float, never a conversion. A conversion is a call, `i32_to_f32(x)`. True C# writes
//! `as_f32(x)` for the first, so that a cast there always converts.

mod bare;
mod constructs;
mod csharp;
pub(super) mod enums;
mod inlined;
mod iterators;
mod lambda;
mod lay;
mod legend;
mod members;
mod natives;
pub(super) use natives::axis;
mod old;
mod property;
#[cfg(test)]
pub(super) use property::declared_accessors;
pub(super) use property::{indexer, indexer_part, IndexerPart};
pub mod prelude;
mod spell;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;

use super::class::{Method, Role};
use super::decode::TYPE_TOKEN;
use super::ir::{
    BinOp, Callee, Const, Expr, ExprSugar, FunctionKey, Head, Kind, Returns, Scalar, Stmt,
    StoreKind, TypeKey, UnOp, Var, VmType, Width,
};
use super::listing::{Import, Listing, Target, Wrapper};
use super::names::{declared_natives, Names};
use super::passes::types::yielded_shape;
use super::passes::{async_await, classes, closures};
use super::project::layouts;
use super::project::signatures::native_key;
use super::project::FieldFacts;
use super::project::{Param, TypeFacts};
use super::tree;
use super::{Context, Level, Options, Pass, Project, Stats};

pub(crate) use bare::own_method;
pub(super) use constructs::{made_in_place, Tally};
pub(super) use csharp::{declared_name, header_len, ident, shortened, Spelling};
pub(crate) use iterators::filled_said;
use lambda::*;
pub(super) use lambda::{
    bare_elsewhere, bound_in_place, bound_in_place_with, in_place_of, kind_types, method_hiding,
    method_hiding_as, method_in, types_of, unimported, Hidden, Lambdas,
};

/// The strength a unary operator and a cast bind at, above every binary operator.
const UNARY: u8 = 12;
/// The strength of a name, a call and an index.
const POSTFIX: u8 = 13;

/// What every header of true C# says of the words no C# has.
const WORDS: [&str; 7] = [
    "Cell is one 64-bit cell of no proved kind, Cells2 two of them",
    "Handle is a value of two cells the code takes from the engine, or copies whole from or into one, and compares, as the runtime compares a Guid",
    "f_10 is the field at byte 0x10",
    "as_f32(x) is the bits of x read as a float",
    "e->f_10++ steps the int at f_10",
    "a local declared without a value starts as zero",
    "0x3F800000 /* 1.0f */ is a number of no proved kind whose bits are those of the float beside it",
];

/// What a header says of a dot and an arrow, where `fields` is on.
const MEMBER: &str = "p.f_10 is the field at byte 0x10 of what p points at where p is a variable of \
                      one cell, and byte 0x10 of the cells of p where p holds several; (&x)->f_10 is \
                      byte 0x10 from where x stands, and e->f_10 byte 0x10 of what any other e \
                      points at";

/// What a header says of a field of four bytes of no proved kind, where `fields` is on.
const UNKINDED: &str = "a field declared Bytes4 is four bytes of no proved kind: read bare it is those \
                        bytes widened by their sign, as an int's are, (uint) widens them with zeroes, \
                        and a value stored to it leaves its low four bytes there";

/// Whether a read as `ty` is the one a field of four bytes of no proved kind is written bare for: its bytes widened by their sign.
// ⚠ The declaration states the width and no kind: nothing here says the bytes are an int's.
pub(super) fn unkinded(field: &FieldFacts, ty: Scalar) -> bool {
    field.kind == Kind::Unknown && field.bytes == 4 && ty == Scalar::I32
}

/// What a header says of a float written for a number of no proved kind, where `floats` is on.
const LIKELY: &str =
    "35.0f where a number of no proved kind is assigned, stored, passed or returned \
                      is the number whose bits are that float's, read as the float it most likely \
                      is: a reading of the bits and no proof";

/// What a header says of a call's result tested against zero, where `tests` is on.
const TESTED: &str =
    "f(x) != 0 and f(x) == 0, of a call whose result has no proved kind, test the \
                      low 32 bits of the result, as the code does there; a test of the whole cell \
                      is written against 0L";

/// What a header says of a number written as the hash of a text, where `hash-values` is on.
const LISTED: &str = "Hash(\"x\") in the place of a number of 32 bits is the number a list's text \
                      hashes to, read as that hash wherever it stands: a reading of the value, \
                      which a number may meet by accident";

/// What a header says of a constant written without the cast C# would ask for, where `signs` is on.
const NARROW: &str = "0x89ABCDEF alone, as an argument of a native or where an int is taken, is \
                      the int of those bits, which C# writes unchecked((int)0x89ABCDEF)";

/// What a header says of the two things `typeof` stands in, where `operators` is on.
const TOKEN: &str = "typeof(T) is the Type and typeof(T).TypeHandle the token of the type alone";

/// What a header says of a `return` in an `async` method, where `await` is on.
const HANDED: &str = "return; in an async method that is not void hands back the task its \
                      state machine holds, which the code returns by a field of the machine; \
                      async Task<T> heads one whose machine gives its task a value of T, \
                      async Task one whose start hands back its builder's task, Task being our \
                      word for a task no list names, and async void one of which the machine \
                      says no more";

/// What a header says of the integer an enum is headed by, where `kinds` is on.
const UNDERLYING: &str = "enum E : int is an enum as wide as its type states, of the signed \
                          integer of that width unless one of its values lies past that range: \
                          no program states the sign";

/// What a header says of the variable a `foreach` over an array may be given, where `foreach` is on.
const ITEM: &str = "item, item_2 and on is the element a foreach reads where the code reads it \
                    from the array in place and keeps it in no variable of its own";

/// What a header says of the names of variables, which no list gives.
const DERIVED: &str = "a variable named otherwise than by its slot (p1, local_2, v_.., stack_..) \
                       has a name derived from the native, the type, the field or the getter its \
                       value comes from or goes to, the method a delegate it holds is bound to, \
                       or the script type a list names that it is proved to hold; it is length \
                       where it holds an array's length, item or the singular of the field a \
                       foreach goes through where it is that loop's element, and i, j or k where \
                       it only counts a loop, loops side by side sharing one; a lambda's variable \
                       that would hide its binder's object is its slot name and the lambda's \
                       offset (local_0_00277D), and a local past the frame's slots holds a field \
                       of a closure that is not written, or of the state machine of the async \
                       method it is in; no list names a variable";

/// What a header says of the names a program's virtual slots take, where `slot-names` is on.
const SLOTS: &str = "a virtual slot of a program's types is named as the slot of a base, an \
                     interface or a generic type it is one method with, or by a runtime method a \
                     vtable holds; a likely reading, off with --no slot-likely, names one by shape \
                     alone, as another slot of its type that holds the same function, as the one \
                     member of its shape no other slot of its interface is, or by its \
                     interface's order";

/// The comment that says what every word the passes on write means, a natives list's types aside.
#[cfg(test)]
fn words(options: &Options) -> String {
    worded(options, false)
}

/// [`words`], with what a natives list's types say where `typed` says the list states any.
#[cfg(test)]
fn worded(options: &Options, typed: bool) -> String {
    lay::comment(
        &format!("words: {}.", said_words(options, typed).join("; ")),
        0,
    )
}

/// Each sentence of what the words of a file mean whose form the passes on write, with what a natives list's types say where `typed` says the list states any.
fn said_words(options: &Options, typed: bool) -> Vec<&'static str> {
    let mut said: Vec<&str> = WORDS.to_vec();
    if options.on(Pass::Fields) {
        said.push(MEMBER);
        said.push(UNKINDED);
    }
    if options.on(Pass::Floats) {
        said.push(LIKELY);
    }
    if options.on(Pass::Tests) {
        said.push(TESTED);
    }
    if options.on(Pass::HashValues) {
        said.push(LISTED);
    }
    if options.on(Pass::NativeTypes) && typed {
        said.push(natives::STATED);
    }
    if options.on(Pass::NativeTypes) {
        said.push(natives::MEMBERS);
    }
    if options.on(Pass::Signs) {
        said.push(NARROW);
    }
    if options.on(Pass::Operators) {
        said.push(TOKEN);
    }
    if options.on(Pass::Await) {
        said.push(HANDED);
    }
    if options.on(Pass::Kinds) {
        said.push(UNDERLYING);
    }
    if options.on(Pass::Foreach) {
        said.push(ITEM);
        said.push(super::passes::sugar_statements::UNDISPOSED);
    }
    if options.on(Pass::Tails) {
        said.push(super::passes::structure::LANDED_SAID);
    }
    if options.any(&[Pass::Names, Pass::RoleNames, Pass::NativeParams]) {
        said.push(DERIVED);
    }
    if options.any(&[Pass::StatedRoles, Pass::AcrossNames]) {
        said.push(super::passes::names::ROLES_SAID);
    }
    if options.on(Pass::ShapeNames) {
        said.push(super::passes::names::SHAPES_SAID);
    }
    if options.on(Pass::Locals) {
        said.push(super::passes::values::locals::KINDS_SAID);
    }
    if options.on(Pass::Inlined) {
        said.push(super::passes::structure::INLINED_SAID);
    }
    if options.on(Pass::ImpliedCasts) {
        said.push(csharp::IMPLIED);
    }
    if options.on(Pass::WidenedInts) && options.on(Pass::Interproc) {
        said.push(super::passes::types::WIDENED_INTS);
    }
    if options.on(Pass::Enums) {
        said.push(enums::SAID);
    }
    if options.on(Pass::Enums) && options.on(Pass::HashValues) {
        said.push(enums::READ_SAID);
    }
    said.extend(filled_said(options));
    if options.on(Pass::NativeTypes) && typed {
        said.push(super::project::signatures::STATED_SAID);
    }
    if options.on(Pass::SlotNames) {
        said.push(SLOTS);
    }
    // Every local true C# declares at the top is given its zero there.
    if options.on(Pass::ZeroInit) && true_csharp(options) {
        said.retain(|said| !said.starts_with("a local declared without"));
    }
    said
}

/// The legend of a text read alone: what the words it uses mean, by the passes on and the names `names` holds; nothing where it uses none of them.
pub(super) fn legend(options: &Options, names: &Names, header: &str, text: &str) -> String {
    let mut said = said_words(options, names.natives_typed());
    // The slots named are counted in the header, not seen in the code.
    if !header.contains(" slots named") {
        said.retain(|said| *said != SLOTS);
    }
    // The places a natives list typed are named in the header, whatever list this run holds.
    said.retain(|said| *said != super::project::signatures::STATED_SAID);
    if header.contains(STATED_BY) || header.contains(STATED_BY_LIST) {
        said.push(super::project::signatures::STATED_SAID);
    }
    // ⚠ A text read alone has no conventions file: it says itself what each list named, and how.
    let lists = match names.lists.is_empty() && names.natives.is_none() {
        true => Vec::new(),
        false => lists_said(names, options),
    };
    legend::legend(&said, text, &lists)
}

/// The conventions file an export writes beside its sources: every sentence the passes on and the names `names` holds ask for, once, what each list named, and the lines of `more`.
pub fn conventions(options: &Options, names: &Names, more: &[String]) -> String {
    let all = said_words(options, names.natives_typed());
    let mut lists = lists_said(names, options);
    lists.extend(more.iter().cloned());
    legend::conventions(options, &all, &lists)
}

/// The header's line that names the conventions file an export writes beside its sources, `file`.
pub fn conventions_line(file: &str) -> String {
    format!("// conventions: `{file}`, beside this file, says what its words mean\n")
}

/// The runtime's method that makes a `Type` of a type's token, by the path a user's list of the runtime's methods gives it: what C# writes `typeof` for.
const TYPE_OF: &str = "System.Type.GetTypeFromHandle";

/// The runtime's comparison of two objects, which compares two boxed values by value.
const OBJECT_EQUALS: &str = "System.Object.Equals";

/// The runtime's conversion of an object to an `int`, which throws where the value is past an `int`'s range.
const CONVERT_TO_INT32: &str = "System.Convert.ToInt32";

/// The flags of a value type that say it is a struct, and that the compiler made it: neither is an enum.
const STRUCT: u32 = 0x04;
const GENERATED: u32 = 0x10_0000;

/// Whether the flags of a value type say an enum: no struct, and nothing the compiler made.
pub(crate) fn enum_flags(facts: &TypeFacts) -> bool {
    facts.flags & (STRUCT | GENERATED) == 0
}

/// The facts of the enum of a script the type named `ty` is, in `project`.
pub(super) fn script_enum<'p>(ty: &str, project: &'p Project) -> Option<&'p TypeFacts> {
    let facts = project.types.get(&TypeKey::of_name(ty)?)?;
    (facts.is_value() && enum_flags(facts)).then_some(facts)
}

/// Whether a value of the type whose keyword is `keyword`, or of the enum `enumeration` states, is equal to another exactly where its bits are: a number of no fraction, a `bool`, a `char`, or an enum of a script.
// ⚠ Never a float: `Equals` holds of two NaNs, which `==` does not.
pub(super) fn bits_equal(keyword: &str, enumeration: Option<&TypeFacts>) -> bool {
    let plain = [
        "bool", "byte", "sbyte", "short", "ushort", "int", "uint", "long", "ulong", "char",
    ];
    plain.contains(&keyword) || enumeration.is_some()
}

/// Whether no value of an enum of a script is past an `int`'s range: one of fewer than four bytes, or of four whose constants hold one below zero, which only a signed one can.
pub(crate) fn enum_fits_int(facts: &TypeFacts) -> bool {
    facts.byte_size <= 2 || (facts.byte_size == 4 && facts.constants.iter().any(|c| *c < 0))
}

/// Whether no value of the type whose keyword is `keyword`, or of the enum `enumeration` states, is past an `int`'s range.
pub(super) fn fits_int(keyword: &str, enumeration: Option<&TypeFacts>) -> bool {
    let small = ["byte", "sbyte", "short", "ushort", "int", "char"];
    small.contains(&keyword) || enumeration.is_some_and(enum_fits_int)
}

/// What a header says of text read from a lifted listing.
pub(super) const LISTING: &str =
    "a lifted listing, the text another decompiler wrote of this script";

/// What a header says of text read from a compiled program.
pub(super) const PROGRAM: &str = "the compiled script's own bytes, of which nothing was run";

/// Writes one function as readable source, naming what `names` has a name for.
pub fn function(out: &mut String, f: &tree::Function, names: &Names) {
    let mut writer = Writer::new(out, false, names, &f.head);
    writer.readable_function(&f.body);
}

/// Writes one function as source, by the passes `cx` has on.
pub fn function_in(out: &mut String, f: &tree::Function, cx: &Context<'_>) {
    let mut writer = Writer::in_context(out, cx, &f.head);
    writer.readable_function(&f.body);
}

/// Writes one function `depth` levels in, as the member its role makes it of the class whose key and name are given; free where none is.
pub fn method(
    out: &mut String,
    method: &Method,
    class: Option<(TypeKey, &str)>,
    depth: usize,
    cx: &Context<'_>,
) {
    method_in(out, method, class, depth, cx, &Lambdas::new());
}

/// The role `method` is written in as a member of its class.
pub(super) fn written_role(method: &Method) -> Role {
    members::written_role(method)
}

/// Where true C# writes a member among those of its class: constructors, the finalizer, properties, then methods.
pub(super) fn member_rank(method: &Method) -> u8 {
    members::rank(method)
}

/// Whether the passes on ask for text a C# parser reads: any pass beyond the four `decompile` always ran.
// ⚠ With those four alone the text is what it always was: `var[2]`, a group in braces,
// `(float)x` for bits read as a float.
pub(super) fn true_csharp(options: &Options) -> bool {
    let mut on = options.passes.iter();
    on.any(|pass| !Pass::BASELINE.contains(&pass))
}

/// `text`, one method of a file whose static members are named in `statics`, with `this.` left out where C# needs it not.
pub(super) fn implied_this(text: &str, statics: &BTreeSet<String>) -> String {
    bare::implied_this(text, statics)
}

/// The names `text`, a whole file, declares a static member of.
pub(super) fn statics_of(text: &str) -> BTreeSet<String> {
    bare::statics(text)
}

/// A line that stands `indent` levels in, broken where it passes the width; the indentation of its first line is the caller's.
pub(super) fn laid(text: &str, indent: usize) -> String {
    lay::lay(text, indent)
}

/// `text`, a file, with each head laid over lines laid again where it now fits.
pub(super) fn heads_relaid(text: &str) -> String {
    lay::heads_relaid(text)
}

/// One comment `indent` levels in, as lines of words no wider than the width, each ended.
pub(super) fn comment(text: &str, indent: usize) -> String {
    lay::comment(text, indent)
}

/// Writes a listing's functions as readable source, under a comment saying what named things in it.
pub struct SourceWriter<'a> {
    cx: Context<'a>,
    out: String,
}

impl<'a> SourceWriter<'a> {
    /// A writer of the form the four first passes always had.
    pub fn new(names: &'a Names) -> Self {
        SourceWriter::in_context(&Context::baseline(names))
    }

    /// A writer of the form the passes `cx` has on ask for.
    pub fn in_context(cx: &Context<'a>) -> Self {
        SourceWriter {
            cx: *cx,
            out: String::new(),
        }
    }

    /// Writes one function under a blank line.
    pub fn function(&mut self, f: &tree::Function) {
        self.out.push('\n');
        function_in(&mut self.out, f, &self.cx);
    }

    /// The source under its header: the program, its imports, the lists that named things and what `stats` counted.
    pub fn finish(self, listing: &Listing<'_>, stats: &Stats) -> String {
        let mut text = match true_csharp(&self.cx.options) {
            true => {
                let imports: Vec<u32> = listing.imports.iter().map(|i| i.program).collect();
                let natives = declared_natives(listing.declarations());
                let read = Read {
                    front: Some(LISTING),
                    natives: &natives,
                    by_address: 0,
                    counted: "declared",
                };
                let mut text = header(listing.program, &imports, &read, &self.cx, stats);
                text.push_str(&legend(&self.cx.options, self.cx.names, &text, &self.out));
                text
            }
            false => listing_header(listing, self.cx.names, stats),
        };
        text.push_str(&self.out);
        text
    }
}

/// What a header says its text was read from.
pub(super) struct Read<'r> {
    /// The front end, in words; `None` where what is written does not say.
    pub front: Option<&'static str>,
    /// The natives by hash, each with whether the program itself names it.
    pub natives: &'r BTreeMap<u64, bool>,
    /// The natives known only by the address of their handler: a compiled program states no hash of one no list reaches.
    pub by_address: usize,
    /// What the natives counted are to the program: `declared` by a listing, `called` by its functions.
    pub counted: &'static str,
}

/// The kinds of thing the user's lists gave a name to, in the words a header lists them by.
fn named_kinds(names: &Names, likely: bool) -> Vec<&'static str> {
    let held = [
        (!names.programs.is_empty(), "programs"),
        (!names.types.is_empty(), "types"),
        (
            !names.fields.is_empty() || !names.field_names.is_empty(),
            "fields",
        ),
        (
            !names.methods.is_empty() || !names.method_names.is_empty(),
            "methods",
        ),
        (!names.functions.is_empty(), "functions"),
        (
            !names.texts.is_empty()
                || !names.texts64.is_empty()
                || (likely && !names.likely_texts.is_empty()),
            "the texts of hashes",
        ),
        (
            !names.hash_slots.is_empty(),
            "the arguments that are hashes",
        ),
        (
            !names.native_hashes.is_empty(),
            "the hashes of native handlers",
        ),
        (!names.builtins.is_empty(), "the runtime's methods"),
        (!names.words.is_empty(), "candidate words"),
    ];
    (held.into_iter())
        .filter(|(any, _)| *any)
        .map(|(_, kind)| kind)
        .collect()
}

/// A label a user supplied, kept to the one line of the comment it stands in.
fn one_line(label: &str) -> String {
    label.replace(['\n', '\r'], " ")
}

/// The comment a file of true C# opens with, at most six lines: the program, the level, the profile and the passes off, the lists by count, the functions, the imports; the legend follows it.
// ⚠ No date, no path and no version of the tool: the same input writes the same bytes.
pub(super) fn header(
    program: u32,
    imports: &[u32],
    read: &Read<'_>,
    cx: &Context<'_>,
    stats: &Stats,
) -> String {
    let names = cx.names;
    let named = |hash: u32| match names.program(u64::from(hash)) {
        Some(name) => format!("0x{hash:08X} ({name})"),
        None => format!("0x{hash:08X}"),
    };
    let mut out = String::new();
    let mut say = |text: String| out.push_str(&lay::comment(&text, 0));
    // ⚠ That nothing of a compiled program was run is the conventions' to say: the line stays one.
    let front = match read.front {
        Some(PROGRAM) => ", read from its compiled bytes".to_owned(),
        Some(LISTING) => ", read from a lifted listing".to_owned(),
        Some(front) => format!(", read from {front}"),
        None => String::new(),
    };
    say(format!(
        "OpenRage: GTA VI script, program {}{front}",
        named(program)
    ));
    let asked = Options::at(cx.options.level).passes;
    let off: Vec<&str> = asked
        .iter()
        .filter(|pass| !cx.options.on(*pass))
        .map(Pass::name)
        .collect();
    let off = match off.is_empty() {
        true => "none".to_owned(),
        false => off.join(", "),
    };
    let level = cx.options.level.name();
    let profile = match cx.options.level == Level::Source {
        true => format!("; profile: {}", csharp::profile_said(&cx.options)),
        false => String::new(),
    };
    say(format!("level: {level}{profile}; passes off: {off}"));

    let total = read.natives.len() + read.by_address;
    let listed = |hash: &u64| names.native(*hash).is_some();
    let by_list = read.natives.keys().filter(|hash| listed(hash)).count();
    let own = read.natives.iter();
    let own = own.filter(|(hash, own)| **own && !listed(hash)).count();
    let by_hash = read.natives.len() - by_list - own;
    // ⚠ A compiled program names no native and states the hash of none: what it calls it calls
    // by the address of a handler, so those two counts are said of it only where they are not zero.
    let compiled = read.front == Some(PROGRAM);
    let mut shown: Vec<String> = Vec::new();
    if names.natives.is_some() {
        shown.push(format!("{by_list} named by a list"));
    }
    if own > 0 || !compiled {
        let verb = if shown.is_empty() { "named " } else { "" };
        shown.push(format!("{own} {verb}by the program itself"));
    }
    if by_hash > 0 || !compiled {
        shown.push(format!("{by_hash} by hash"));
    }
    // ⚠ A label is a guess, never a name: it is counted apart from what a natives list names.
    let guessed = (read.natives.keys())
        .filter(|hash| !listed(hash) && names.native_label(**hash).is_some())
        .count();
    if guessed > 0 {
        shown.push(format!("{guessed} of no name written by a label, a guess"));
    }
    if read.by_address > 0 {
        let by_address = read.by_address;
        shown.push(format!("{by_address} by the address of their handler"));
    }
    let lists = match (names.lists.len(), &names.natives) {
        (0, None) => "lists: none".to_owned(),
        (0, Some(_)) => "lists: 1 of natives".to_owned(),
        (n, None) => format!("lists: {n} of names"),
        (n, Some(_)) => format!("lists: {n} of names, 1 of natives"),
    };
    let natives = match total {
        0 => String::new(),
        _ => format!("; natives: {total} {}: {}", read.counted, shown.join(", ")),
    };
    let line = format!("{lists}{natives}");
    let stated = super::project::signatures::stated_places(cx.project, names, &cx.options, program);
    let by = match names.natives.is_some() {
        true => STATED_BY,
        false => STATED_BY_LIST,
    };
    // ⚠ The places stay on the natives' line, as many as fit, else their count: the conventions
    // say what a place so named is. Emitted unwrapped so a long natives line never pushes the header past six lines.
    let single = match stated {
        Some(places) => {
            let head = format!("{line};{by}: ");
            let more = match places.len() {
                1 => 0,
                n => format!(" and {} more", n - 1).len(),
            };
            let limit = (lay::WIDTH - 3).max(head.len() + 48);
            match head.len() + places[0].len() + more <= limit {
                true => Some(fitted(head, &places, limit)),
                false => {
                    say(format!("{line}; {} place(s){by}", places.len()));
                    None
                }
            }
        }
        None => {
            say(line);
            None
        }
    };
    let slots = names.slots.of(program);
    let slots = match slots.named {
        0 => String::new(),
        named => {
            let likely = slots.standard + slots.shared + slots.left + slots.ordered;
            format!("; {named} slots named, {likely} of them by a likely reading")
        }
    };
    let counts = format!(
        "{} function(s), {} with no body, {} goto(s) left{slots}",
        stats.functions, stats.incomplete, stats.gotos_out
    );
    drop(say);
    if let Some(fitted) = single {
        out.push_str("// ");
        out.push_str(&fitted);
        out.push('\n');
    }
    out.push_str(&lay::comment(&counts, 0));
    if !imports.is_empty() {
        let imports: Vec<String> = imports
            .iter()
            .map(|hash| short_import(*hash, names))
            .collect();
        out.push_str(&imports_line(&imports));
    }
    out
}

/// An import as the header names it: by the user's name for it, else by its hash.
fn short_import(hash: u32, names: &Names) -> String {
    match names.program(u64::from(hash)) {
        Some(name) => name.to_owned(),
        None => format!("0x{hash:08X}"),
    }
}

/// The words after which the natives' line of a header names the places a natives list typed, or counts them.
const STATED_BY: &str = " stated by it";

/// The same words where no natives list is loaded in this run and the project carries stated places.
const STATED_BY_LIST: &str = " stated by a natives list";

/// The header's one line of imports: as many as fit the width, and how many more.
fn imports_line(imports: &[String]) -> String {
    let mut line = fitted(
        format!("// imports ({}): ", imports.len()),
        imports,
        lay::WIDTH,
    );
    line.push('\n');
    line
}

/// `head` and as many of `items` as fit in `room` characters, at least one, and how many more.
fn fitted(head: String, items: &[String], room: usize) -> String {
    let mut taken = 1;
    for n in 2..=items.len() {
        let more = match items.len() - n {
            0 => 0,
            left => format!(" and {left} more").len(),
        };
        if head.len() + items[..n].join(", ").len() + more > room {
            break;
        }
        taken = n;
    }
    let mut line = head + &items[..taken].join(", ");
    if taken < items.len() {
        line.push_str(&format!(" and {} more", items.len() - taken));
    }
    line
}

/// What the lists named, a sentence a list: the names lists with the kinds of thing they named and how many rows of each proved themselves, and the natives list by its label.
fn lists_said(names: &Names, options: &Options) -> Vec<String> {
    let mut said = Vec::new();
    if let Some(db) = &names.natives {
        said.push(format!("natives: named by `{}`", one_line(db.label())));
    }
    let lists: Vec<String> = (names.label_lists.iter())
        .map(|list| format!("`{}`", one_line(list)))
        .collect();
    if !lists.is_empty() {
        said.push(format!(
            "natives of no name: written by a label, a guess, of {}",
            lists.join(", ")
        ));
    }
    if names.lists.is_empty() {
        said.push("names: no names list supplied".to_owned());
        return said;
    }
    // A row that is the hash of its name proves itself; any other is the user's word.
    let labelled = |(n, list): (usize, &String)| match names.rows.get(n) {
        // A list of words states no hash: a word names only what its own hashes are found to be.
        _ if names.candidates.get(n).is_some_and(|words| *words > 0) => format!(
            "`{}` ({} words with no hash, each a name only of what its own hashes are \
             found to be)",
            one_line(list),
            names.candidates.get(n).copied().unwrap_or(0)
        ),
        _ if names.likely_rows.get(n).is_some_and(|rows| *rows > 0) => format!(
            "`{}` ({} likely text(s), guesses a hash may meet by chance, {})",
            one_line(list),
            names.likely_rows.get(n).copied().unwrap_or(0),
            match options.on(Pass::HashValues) {
                true => "written where hash-values is on",
                false => "none written: hash-values is off",
            }
        ),
        Some((proved, trusted)) => format!(
            "`{}` ({proved} proved by hash, {trusted} on trust{})",
            one_line(list),
            names.in_place(n)
        ),
        None => format!("`{}`", one_line(list)),
    };
    let lists: Vec<String> = names.lists.iter().enumerate().map(labelled).collect();
    let kinds = named_kinds(names, options.on(Pass::HashValues));
    let kinds = match kinds.split_last() {
        None => "names".to_owned(),
        Some((one, [])) => (*one).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    };
    said.push(format!("names: {kinds} from {}", lists.join(", ")));
    said
}

/// The comment a decompiled listing opens with in the form of old.
fn listing_header(listing: &Listing<'_>, names: &Names, stats: &Stats) -> String {
    let program = |hash: u32| match names.program(u64::from(hash)) {
        Some(name) => format!("0x{hash:08X} ({name})"),
        None => format!("0x{hash:08X}"),
    };
    let mut out = String::new();
    // ⚠ What was read is another decompiler's text. No compiled script was.
    out.push_str(
        "// Readable source of a lifted listing: read from the text another decompiler wrote of \
         this GTA VI script, not from the compiled script.\n\
         // A name is the listing's or a supplied list's, else an offset or a hash: `f_10` is \
         the field at byte 0x10, `as_f32(x)` the bits of `x` read as a float.\n",
    );
    let _ = writeln!(out, "// program {}", program(listing.program));
    if !listing.imports.is_empty() {
        let imports: Vec<String> = listing.imports.iter().map(|i| program(i.program)).collect();
        let _ = writeln!(out, "// imports: {}", imports.join(", "));
    }

    let natives = declared_natives(listing.declarations());
    let listed = |hash: &u64| names.native(*hash).is_some();
    let by_list = natives.keys().filter(|hash| listed(hash)).count();
    let by_listing = natives
        .iter()
        .filter(|(hash, own)| **own && !listed(hash))
        .count();
    let by_hash = natives.len() - by_list - by_listing;
    let total = natives.len();
    let _ = match &names.natives {
        _ if total == 0 => writeln!(out, "// natives: none declared"),
        Some(db) => writeln!(
            out,
            "// natives: {total} declared: {by_list} named by `{}`, {by_listing} by the listing \
             itself, {by_hash} shown by hash",
            db.label()
        ),
        None => writeln!(
            out,
            "// natives: {total} declared, no natives list names a native: {by_listing} named by \
             the listing itself, {by_hash} shown by hash"
        ),
    };
    let _ = match names.lists.is_empty() {
        true => writeln!(
            out,
            "// names: no names list supplied: a type or a program the listing does not name is \
             shown by its hash"
        ),
        false => {
            let lists: Vec<String> = names.lists.iter().map(|l| format!("`{l}`")).collect();
            writeln!(
                out,
                "// names: types and programs from {}",
                lists.join(", ")
            )
        }
    };
    let _ = writeln!(
        out,
        "// {} function(s), {} of them with no body in the listing; {} goto(s) left, of {} read",
        stats.functions, stats.incomplete, stats.gotos_out, stats.gotos_in
    );
    out
}

/// Writes functions back in the listing's own syntax, with the declarations they call through.
pub struct ListingWriter {
    out: String,
    declared: BTreeMap<String, Wrapper>,
    names: Names,
}

impl ListingWriter {
    /// Starts a listing of the program `program` with its head written.
    pub fn new(program: u32, imports: &[Import]) -> Self {
        let mut out = String::new();
        for import in imports {
            let _ = writeln!(
                out,
                "// import {}: program_0x{:08X}, types [{}, {})",
                import.index, import.program, import.types.start, import.types.end
            );
        }
        let _ = writeln!(out, "[VmProgram(0x{program:08X}U)]");
        let _ = writeln!(out, "public static class Program_{program:08X}");
        out.push_str("{\n");
        ListingWriter {
            out,
            declared: BTreeMap::new(),
            names: Names::default(),
        }
    }

    pub fn function(&mut self, f: &tree::Function) {
        let mut writer = Writer::new(&mut self.out, true, &self.names, &f.head);
        writer.declared = Some(&mut self.declared);
        writer.plain_function(&f.body);
    }

    /// The listing, closed with the declaration classes of everything the functions called.
    pub fn finish(mut self) -> String {
        declarations(&mut self.out, &self.declared);
        self.out.push_str("}\n");
        self.out
    }
}

/// What is still to write of a body: the stack that stands in for the nesting of its blocks.
enum Work<'b> {
    Run(&'b [tree::Stmt], usize),
    Line(usize, &'static str),
    /// A line made for one statement: the head of a `catch`, a case's label.
    Text(usize, String),
    /// The `else` of an `if` whose first arm is written.
    Else(&'b [tree::Stmt], usize),
    Cases(&'b [tree::Case], usize, Labels),
    /// The `while (..);` that closes a `do`.
    Until(&'b Expr, usize),
    /// Simple statements a construct holds, a line each.
    Simples(&'b [Stmt], usize),
    /// The end of what a way out of an inlined call is written for: the label's way out as it was.
    Exit(tree::Label, Option<&'static str>),
    /// The end of what a `return` is written for in the local function of an inlined call: as it was.
    Returned(Option<&'static str>),
}

/// How the labels of one switch are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Labels {
    Decimal,
    /// As the 32 bits they are: `0x8A0B0C0D`.
    Hex,
    /// The same, and a hash the user's vocabulary has the text of as that text.
    Hashes,
    /// Members of the enum a field of it is switched on: `E.Member`, each named by a list.
    Members(TypeKey),
    /// Values of the enum the labels alone give, of a value cast to it: `E.Member`, or `(E)3`.
    Read(TypeKey),
}

/// The C# signedness of a 32-bit store destination when known (`int`, `uint`/`Hash`, or untyped).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StoreTarget {
    Plain,
    SignedI32,
    UnsignedU32,
}

struct Writer<'a> {
    out: &'a mut String,
    /// The listing's own syntax when set, the readable form otherwise.
    plain: bool,
    names: &'a Names,
    head: &'a Head,
    /// The wrappers the plain form called through, by path.
    declared: Option<&'a mut BTreeMap<String, Wrapper>>,
    /// The assignments the readable form declares their target at, by where the tree holds them.
    // ⚠ Asked only whether a statement is in it: nothing is ever written in its order.
    sites: HashSet<*const Stmt>,
    /// How often the body being written assigns and reads each variable, where `in-place` is on.
    tally: Option<Tally>,
    /// What the programs of the install state: the text of a string, the type a field is declared with.
    project: &'a Project,
    /// The passes whose constructs are written as source, and the level.
    options: Options,
    /// Whether the readable form is true C#.
    sharp: bool,
    /// Whether source constructs are written as the form of old always wrote them, whatever pass is on.
    old: bool,
    /// The levels the function stands in: one for each class it is in.
    depth: usize,
    /// The receiver of a method that is not static, written `this`.
    this: Option<Var>,
    /// The one parameter of a setter, written `value`.
    setter: Option<Var>,
    /// The variables an `out` of the statement being written declares.
    outs: Vec<Var>,
    /// The lambdas of the program whose bodies are written where they are bound.
    lambdas: Option<&'a Lambdas<'a>>,
    /// Those of them the function being written binds.
    sited: BTreeSet<u32>,
    /// Names of outer variables captured by any lambda sited inside this function.
    captured: BTreeSet<String>,
    /// What the receiver is written as in the body of a lambda written where it is bound: the variable that holds the object there.
    bound: Option<String>,
    /// The task an `async` method's hidden last `return` hands back: a `return` of it elsewhere is written bare.
    back: Option<Expr>,
    /// What an `async` method hands back, where its machine proves it: the type its head is written with.
    task: Option<String>,
    /// The proved inner kind of `Task<T>` for an `async` method, used for return coercion.
    task_kind: Option<Kind>,
    /// Whether this function is an `async` or iterator method, which C# forbids from containing unsafe pointer syntax (`CS0214`).
    in_async: bool,
    /// The type a natives list names of each local handle of the body being written, where `native-types` is on.
    handles: HashMap<Var, String>,
    /// What a jump to each label is written as: a way out of an inlined call is its `return`.
    exits: HashMap<tree::Label, &'static str>,
    /// What a jump to the label of code that is a local function's body is written as: the return of its call.
    tail_exits: HashMap<tree::Label, String>,
    /// What a `return` is written as in the local function of an inlined call that also returns: the call's truth.
    returned: Option<&'static str>,
    /// The interface this member is written as an explicit interface implementation of.
    explicit_iface: Option<TypeKey>,
}

impl<'a> Writer<'a> {
    /// A writer of the listing's own syntax, or of the readable form as the four first passes always had it.
    // No pass is asked for its name: a source construct is written as that form always wrote it.
    fn new(out: &'a mut String, plain: bool, names: &'a Names, head: &'a Head) -> Self {
        Writer {
            out,
            plain,
            names,
            head,
            declared: None,
            sites: HashSet::new(),
            tally: None,
            project: Project::empty(),
            options: Options::baseline(),
            sharp: false,
            old: true,
            depth: 0,
            this: None,
            setter: None,
            outs: Vec::new(),
            lambdas: None,
            sited: BTreeSet::new(),
            captured: BTreeSet::new(),
            bound: None,
            back: None,
            task: None,
            task_kind: None,
            in_async: false,
            handles: HashMap::new(),
            exits: HashMap::new(),
            tail_exits: HashMap::new(),
            returned: None,
            explicit_iface: None,
        }
    }

    /// A writer of the readable form the passes `cx` has on ask for.
    fn in_context(out: &'a mut String, cx: &Context<'a>, head: &'a Head) -> Self {
        Writer {
            project: cx.project,
            options: cx.options,
            sharp: true_csharp(&cx.options),
            old: false,
            ..Writer::new(out, false, cx.names, head)
        }
    }

    /// Writes one line `indent` levels into the function, broken where true C# passes the width.
    fn line(&mut self, indent: usize, text: &str) {
        let indent = self.depth + indent;
        push_indent(self.out, indent);
        match self.sharp && 4 * indent + text.len() > lay::WIDTH {
            true => self.out.push_str(&lay::lay(text, indent)),
            false => self.out.push_str(text),
        }
        self.out.push('\n');
    }

    fn plain_function(&mut self, body: &[tree::Stmt]) {
        let head = self.head;
        let ty = match head.returns {
            Returns::Void => "void",
            Returns::Cell => "VmValue",
            Returns::Cells => "VmValues",
        };
        let args: Vec<String> = (0..head.params).map(|n| format!("arg{n}")).collect();
        let typed: Vec<String> = args.iter().map(|arg| format!("VmValue {arg}")).collect();
        self.line(1, &format!("[VmFunction(0x{:06X})]", head.at));
        self.line(
            1,
            &format!(
                "public static {ty} {}({}) // 0x{:06X}",
                head.name,
                typed.join(", "),
                head.at
            ),
        );
        self.line(1, "{");
        if let Some(reason) = &head.incomplete {
            let message = quoted(&format!("{}: {reason}", head.name));
            self.line(2, &format!("// INCOMPLETE: {reason}"));
            self.line(
                2,
                &format!("throw new global::System.NotSupportedException({message});"),
            );
        } else {
            self.line(
                2,
                &format!(
                    "VmValue[] parameters = new VmValue[] {{ {} }};",
                    args.join(", ")
                ),
            );
            self.line(
                2,
                &format!("VmValue[] locals = new VmValue[{}];", head.locals),
            );
            for n in 0..head.params {
                self.line(2, &format!("ref VmValue p{n} = ref parameters[{n}];"));
            }
            for n in 0..head.locals {
                self.line(2, &format!("ref VmValue local_{n} = ref locals[{n}];"));
            }
            for (var, info) in head.vars.iter().filter(|(var, _)| var.is_temporary()) {
                let text = match info.width {
                    Width::Cell => format!("VmValue {var} = default;"),
                    Width::Cells => format!("VmValues {var} = null!;"),
                };
                self.line(2, &text);
            }
            self.body(body, 2);
        }
        self.line(1, "}");
        self.out.push('\n');
    }

    fn readable_function(&mut self, body: &[tree::Stmt]) {
        let head = self.head;
        if let Some(reason) = &head.incomplete {
            return self.unread_function(reason);
        }
        let name = self.function_name(head.program, head.at, &head.name);
        self.function_as("", &name, body);
    }

    /// The comment that stands in place of a function its front end gives no body for.
    fn unread_function(&mut self, reason: &str) {
        let head = self.head;
        let text = match self.sharp {
            true => format!("// func_{:06X}: no body ({reason})", head.at),
            false => format!(
                "// {} at 0x{:06X}: the listing holds no body ({reason})",
                head.name, head.at
            ),
        };
        // Under `head-lay` the comment goes on under itself where it passes the width.
        if self.sharp && self.options.on(Pass::HeadLay) {
            let said = text.strip_prefix("// ").unwrap_or(&text);
            for line in lay::comment(said, 0).lines() {
                self.line(0, line);
            }
            return;
        }
        self.line(0, &text);
    }

    /// Writes a function under `modifiers`, each word of them followed by a space, and the name `name`.
    fn function_as(&mut self, modifiers: &str, name: &str, body: &[tree::Stmt]) {
        let params = self.params(body);
        let text = format!("{modifiers}{} {name}({params})", self.returned());
        self.headed(text, name);
        self.line(0, "{");
        self.block(body, 1);
        self.line(0, "}");
    }

    /// Writes a head; one of true C# whose name is not `func_` and its offset says the offset after it.
    fn headed(&mut self, text: String, name: &str) {
        let slot = format!("func_{:06X}", self.head.at);
        match self.sharp && name != slot {
            true => self.line(0, &format!("{text} // {slot}")),
            false => self.line(0, &text),
        }
    }

    /// The type a function hands back, where a type must stand.
    fn returned(&self) -> String {
        let head = self.head;
        if let Some(task) = &self.task {
            return task.clone();
        }
        if !self.sharp {
            let ty = match head.returns {
                Returns::Void => "void",
                Returns::Cell => "var",
                Returns::Cells => "var[]",
            };
            return ty.to_owned();
        }
        // What the calls of the function agree it yields, where the project gathered that.
        let key = FunctionKey::new(head.program, head.at);
        let proved = self.project.signatures.get(&key);
        match (head.returns, proved) {
            (Returns::Void, _) => "void".to_owned(),
            (Returns::Cell, Some(sig)) if sig.returns == 1 && sig.result != Kind::Unknown => {
                if self.in_async && sig.result == Kind::Pointer {
                    "Cell".to_owned()
                } else {
                    self.kind_text(&sig.result)
                }
            }
            (Returns::Cells, Some(sig)) if sig.returns >= 2 => match &sig.result {
                Kind::Unknown => format!("Cells{}", sig.returns),
                kind => self.kind_text(kind),
            },
            (Returns::Cell, _) => "Cell".to_owned(),
            (Returns::Cells, _) => "Cells".to_owned(),
        }
    }

    /// The parameters of a head: in true C# a value of several cells once, and the receiver of a method not at all.
    fn params(&mut self, body: &[tree::Stmt]) -> String {
        self.handles = self.native_handles(body);
        let head = self.head;
        let mut written = Vec::new();
        let mut named: Option<BTreeSet<u32>> = None;
        let mut n = 0;
        while n < head.params {
            let var = Var::Param(n);
            if self.this != Some(var) {
                written.push(format!("{} {}", self.declared_type(var), self.var(var)));
            }
            n += 1;
            let cells = flat_cells(&Expr::Var(var), head).filter(|cells| self.sharp && *cells >= 2);
            let Some(cells) = cells else {
                continue;
            };
            // ⚠ The slots a value of several cells takes are its own and go unsaid; one the body
            // names, or a pass knows something of, is a parameter and is written.
            let named = named.get_or_insert_with(|| named_params(body));
            let end = (n - 1).saturating_add(cells).min(head.params);
            while n < end && !head.vars.contains_key(&Var::Param(n)) && !named.contains(&n) {
                n += 1;
            }
        }
        written.join(", ")
    }

    /// What a `return` hands back, as it is written after the word.
    fn handed_back(&mut self, value: &Expr) -> String {
        let yields = self.yields_kind().cloned();
        let signed_i32 = self.sharp && yields == Some(Kind::I32);
        let unsigned_u32 = self.sharp && matches!(yields, Some(Kind::U32 | Kind::Hash));
        let narrow = match self.yields_narrow() {
            true => self.narrow_for(value, true, signed_i32),
            false => None,
        };
        let narrow = narrow.or_else(|| self.returned_whole(value));
        let narrow = narrow.or_else(|| self.returned_zero(value));
        let narrow = narrow.or_else(|| {
            self.returned_implied(value)
                .filter(|text| !self.load_needs_bytes(value, text))
        });
        let text = match narrow {
            Some(text) => text,
            None if signed_i32 && self.prints_u32(value) => self.cast(Scalar::I32, bits(value)).0,
            None if unsigned_u32 && self.prints_i32(value) => self.cast(Scalar::U32, bits(value)).0,
            None => self.value(value),
        };
        let text = match signed_i32 {
            true => spell::unchecked_int(text),
            false => text,
        };
        if self.sharp {
            if let Some(inner_ty) = self
                .task
                .as_deref()
                .and_then(|task| task.strip_prefix("Task<")?.strip_suffix('>'))
            {
                return self.coerce_value(value, self.task_kind.as_ref(), inner_ty, text);
            }
            if self.task.is_none() && self.head.returns == Returns::Cell {
                let target_ty = self.returned();
                return self.coerce_value(value, yields.as_ref(), &target_ty, text);
            }
        }
        text
    }

    /// Collects the printed names of outer variables captured by any lambda sited inside `body`.
    fn collect_captured(&mut self, body: &[tree::Stmt]) {
        if !(self.sharp && !self.sited.is_empty()) {
            return;
        }
        let Some(lambdas) = self.lambdas else {
            return;
        };
        let mut visited: BTreeSet<u32> = self.sited.clone();
        let mut work: Vec<u32> = self.sited.iter().copied().collect();
        while let Some(at) = work.pop() {
            let Some(lambda) = lambdas.get(&at).copied() else {
                continue;
            };
            for (var, info) in &lambda.head.vars {
                if matches!(var, Var::Param(n) if *n >= lambda.head.params) {
                    if let Some(name) = &info.name {
                        self.captured.insert(name.clone());
                    }
                }
            }
            let program = lambda.head.program;
            tree::each_expr(&lambda.body, &mut |top| {
                top.walk(&mut |node| {
                    if let Expr::FunctionRef { program: p, at } = node {
                        if *p == program {
                            let off = at & 0x00FF_FFFF;
                            if lambdas.contains_key(&off) && visited.insert(off) {
                                work.push(off);
                            }
                        }
                    }
                });
            });
        }
        let program = self.head.program;
        tree::each_sugar(body, &mut |sugar| {
            if let tree::Sugar::Group {
                kind: tree::Group::Delegate,
                parts,
            } = sugar
            {
                if let Some((held, at)) = bound_lambda(parts, program) {
                    if self.sited.contains(&at) {
                        if let Expr::Var(var) = underneath(held) {
                            self.captured.insert(self.var(*var));
                        }
                    }
                }
            }
        });
    }

    /// Whether `var` is captured by a lambda (either we are printing inside a lambda, or a sited lambda in this method captures `var`).
    fn is_captured(&self, var: Var) -> bool {
        self.bound.is_some()
            || (!self.captured.is_empty() && self.captured.contains(&self.var(var)))
    }

    /// Whether `kind` is `System.Object` (directly or through a listed type name).
    fn is_system_object(&self, kind: &Kind) -> bool {
        matches!(
            kind,
            Kind::Object(name)
                if self.names.listed_type(name).unwrap_or(name.as_str()) == "System.Object"
        )
    }

    /// Whether `kind` is a concrete reference type (non-`object` class/delegate, array, or `string`).
    fn is_concrete_ref(&self, kind: &Kind) -> bool {
        match kind {
            Kind::Object(_) => !self.is_system_object(kind),
            Kind::Array(_) | Kind::String => true,
            _ => false,
        }
    }

    /// Whether `value`, whose `kind_of` is `Kind::Unknown`, prints as a C# `Cell`-typed expression
    /// rather than a literal, string, `new` expression, cast, or pointer.
    fn is_cell_expr(&self, value: &Expr, rhs: &str) -> bool {
        if rhs.starts_with('"')
            || rhs.starts_with("new ")
            || rhs.starts_with("typeof(")
            || rhs.starts_with("default")
            || rhs.starts_with("Hash(")
            || rhs.starts_with('&')
            || rhs.starts_with('*')
            || rhs.starts_with(|c: char| c.is_ascii_digit() || c == '-')
            || rhs.contains(" => ")
            || matches!(rhs, "null" | "true" | "false")
        {
            return false;
        }
        let mut e = bits(value);
        while let Expr::Sugar {
            kind: ExprSugar::Method | ExprSugar::Property,
            e: inner,
        } = e
        {
            e = bits(inner);
        }
        match e {
            Expr::Var(var) => {
                !self.handles.contains_key(var) && flat_cells(e, self.head) == Some(1)
            }
            Expr::Cell { .. }
            | Expr::LoadBytes { .. }
            | Expr::BuiltinGlobal(_)
            | Expr::BuiltinFunctionRef { .. }
            | Expr::VirtualFunctionRef { .. } => true,
            Expr::Call { callee, args, .. } => match callee {
                Callee::Local { .. }
                | Callee::Import { .. }
                | Callee::Virtual { .. }
                | Callee::Native { .. } => !rhs.starts_with('('),
                Callee::Intrinsic { name, .. } => {
                    name == "invoke_delegate"
                        || name.starts_with("box<")
                        || name.starts_with("box_at<")
                        || (name == "array_get_value"
                            && !matches!(
                                args.first().map(|a| self.kind_of(bits(a))),
                                Some(Kind::Array(_))
                            ))
                }
                Callee::Builtin { .. } => false,
            },
            _ => false,
        }
    }

    /// Coerces a 1-cell RHS (`object`, `Cell`, `void*`, or concrete reference) to `target_ty` in true C#.
    pub(super) fn coerce_value(
        &self,
        value: &Expr,
        target_kind: Option<&Kind>,
        target_ty: &str,
        rhs: String,
    ) -> String {
        if !self.sharp
            || rhs == "null"
            || rhs == "default"
            || rhs.starts_with("default(")
            || rhs.starts_with("ref ")
            || rhs.starts_with("out ")
            || target_kind.is_some_and(|k| !is_one_cell_kind(k))
            || matches!(target_ty, "void" | "var" | "Cells" | "Vector3" | "Handle")
            || target_ty.starts_with("Cells")
            || target_ty.starts_with("Bytes")
        {
            return rhs;
        }
        let target_prefix = format!("({target_ty})");
        if rhs.starts_with(&target_prefix) {
            return rhs;
        }
        let wrap = |prefix: &str, expr: &str| {
            if expr.contains(' ') || expr.starts_with(['&', '*', '-', '+']) {
                format!("{prefix}({expr})")
            } else {
                format!("{prefix}{expr}")
            }
        };
        let rhs_kind = self.kind_of(bits(value));
        if self.is_system_object(&rhs_kind) {
            if target_ty == "object" {
                return rhs;
            }
            if target_ty == "void*" {
                if self.in_async {
                    return rhs;
                }
                return wrap("(void*)(Cell)", &rhs);
            }
            return wrap(&target_prefix, &rhs);
        }
        if rhs_kind == Kind::Unknown {
            if self.is_cell_expr(value, &rhs)
                && target_kind.is_some_and(|k| self.is_concrete_ref(k))
                && !rhs.ends_with(&format!(" as {target_ty}"))
            {
                return wrap(&format!("({target_ty})(object)"), &rhs);
            }
            return rhs;
        }
        if rhs_kind == Kind::Pointer {
            if target_ty == "object" || target_kind.is_some_and(|k| self.is_system_object(k)) {
                return wrap("(object)(Cell)", &rhs);
            }
            if target_kind.is_some_and(|k| self.is_concrete_ref(k)) {
                return wrap(&format!("({target_ty})(object)(Cell)"), &rhs);
            }
            return rhs;
        }
        if self.is_concrete_ref(&rhs_kind) && target_ty == "void*" && !self.in_async {
            return wrap("(void*)(Cell)(object)", &rhs);
        }
        rhs
    }

    /// The declared item type of a `foreach` loop: `var` in true C# when the item is a `CellsN` aggregate over a concrete typed collection and never cell-indexed inside `body`.
    pub(super) fn foreach_item_type(
        &self,
        target: Var,
        source: &Expr,
        body: &[tree::Stmt],
    ) -> String {
        let aggregate = !self.handles.contains_key(&target)
            && matches!(
                self.head.vars.get(&target).map(|info| &info.kind),
                Some(Kind::Aggregate(_))
            );
        let concrete_source = match self.kind_of(bits(source)) {
            Kind::Object(name) => name != "System.Object",
            Kind::Value { .. } | Kind::Array(_) | Kind::String => true,
            _ => false,
        };
        if self.sharp && aggregate && concrete_source && !var_cell_indexed(body, target) {
            "var".to_owned()
        } else {
            self.declared_type(target)
        }
    }

    /// Whether `addr`, used as the base of an `Expr::ByteOffset` that would print `&expr->f_X`, is a non-pointer expression (such as `box<T>`, `.Current`, a field, or a non-pointer call).
    fn non_pointer_byte_offset_base(&self, mut addr: &Expr) -> bool {
        while let Expr::ByteOffset {
            addr: inner,
            offset,
        } = addr
        {
            if matches!(&**offset, Expr::Const(c) if c.bits <= u64::from(u32::MAX)) {
                addr = inner;
            } else {
                break;
            }
        }
        match bits(addr) {
            Expr::Call {
                callee: Callee::Intrinsic { name, .. },
                ..
            } => name.starts_with("box<") || name.starts_with("box_at<"),
            Expr::Sugar {
                kind: ExprSugar::Property,
                ..
            } => true,
            Expr::Call { callee, .. } => {
                let ptr_intrinsic = matches!(
                    callee,
                    Callee::Intrinsic { name, .. }
                        if matches!(
                            name.as_str(),
                            "stack_alloc_zeroed"
                                | "stack_address"
                                | "byte_offset"
                                | "array_element_address"
                        )
                );
                !ptr_intrinsic && self.kind_of(bits(addr)) != Kind::Pointer
            }
            Expr::Sugar {
                kind: ExprSugar::Method | ExprSugar::Field { .. },
                ..
            }
            | Expr::Load { .. }
            | Expr::Var(Var::Global { .. }) => self.kind_of(bits(addr)) != Kind::Pointer,
            Expr::Cell { .. } => true,
            _ => false,
        }
    }

    /// Whether `addr` (the base of a `place_of` that produced `->`) is a non-pointer expression in
    /// true C# whose `->` would trigger `CS0193`, so `Load` / `Store` should emit `load_bytes` / `store_bytes`.
    pub(super) fn non_pointer_arrow_base(&self, mut addr: &Expr, is_store: bool) -> bool {
        while let Expr::ByteOffset {
            addr: inner,
            offset,
        } = addr
        {
            if matches!(&**offset, Expr::Const(c) if c.bits <= u64::from(u32::MAX)) {
                addr = inner;
            } else {
                break;
            }
        }
        let e = bits(addr);
        let kind = self.kind_of(e);
        match e {
            Expr::Sugar {
                kind: ExprSugar::Field { .. },
                ..
            }
            | Expr::Load { .. } => {
                if is_store {
                    return kind != Kind::Pointer;
                }
                match &kind {
                    Kind::Pointer => false,
                    Kind::Object(name) => {
                        let empty_stub = TypeKey::of_name(name).is_some_and(|key| {
                            !self.project.fields.contains_key(&key)
                                && self.project.types.get(&key).is_some_and(|f| {
                                    f.byte_size == 0
                                        && f.flags == 0
                                        && f.home == 0
                                        && f.base.is_none()
                                        && f.interfaces.is_empty()
                                        && f.slots.is_empty()
                                        && f.generic.is_none()
                                })
                        });
                        !empty_stub
                    }
                    _ => true,
                }
            }
            Expr::Sugar {
                kind: ExprSugar::Property,
                ..
            } => true,
            Expr::Sugar {
                kind: ExprSugar::Method,
                ..
            } => kind != Kind::Pointer,
            Expr::Call {
                callee: Callee::Intrinsic { name, .. },
                ..
            } if name.starts_with("box<") || name.starts_with("box_at<") => true,
            Expr::Call { .. } => reference(&kind),
            Expr::Var(Var::Global { .. }) => kind != Kind::Pointer,
            Expr::Cell { .. } => true,
            _ => false,
        }
    }

    /// Whether `place` produced by `place_of` uses pointer syntax (`->` or `*`) that must be
    /// rewritten to `load_bytes`/`store_bytes` in `async`/iterator methods or on non-pointer bases.
    pub(super) fn needs_bytes_helper(&self, addr: &Expr, place: &str, is_store: bool) -> bool {
        if !self.sharp {
            return false;
        }
        if self.in_async && (place.contains("->") || place.starts_with('*')) {
            return true;
        }
        self.options.on(Pass::Fields)
            && place.contains("->")
            && self.non_pointer_arrow_base(addr, is_store)
    }

    /// Whether an implied spelling `text` of `value` uses pointer syntax that must go through `load_bytes`.
    pub(super) fn load_needs_bytes(&self, value: &Expr, text: &str) -> bool {
        match bits(value) {
            Expr::Load { addr, .. } => self.needs_bytes_helper(addr, text, false),
            Expr::Sugar {
                kind: ExprSugar::Field { .. },
                e,
            } => match bits(e) {
                Expr::Load { addr, .. } => self.needs_bytes_helper(addr, text, false),
                _ => false,
            },
            _ => false,
        }
    }

    /// Writes a body `indent` levels in, under the variables it declares at its top.
    fn block(&mut self, body: &[tree::Stmt], indent: usize) {
        self.collect_captured(body);
        self.tails(body);
        let placement = placement_with(
            body,
            self.old,
            self.sharp.then_some(self.head),
            self.sharp.then_some(self.project),
            self.sharp && self.options.on(Pass::Kinds),
        );
        self.sites = placement.sites;
        let unwritten = self.out_of_sight(body);
        let folds = self.sharp && self.options.on(Pass::InPlace);
        self.tally = folds.then(|| Tally::of(body));
        let mut hoisted: Vec<(String, Vec<String>)> = Vec::new();
        for var in placement.hoisted.difference(&unwritten) {
            let (ty, name) = (self.declared_type(*var), self.var(*var));
            match hoisted.iter_mut().find(|(held, _)| *held == ty) {
                Some((_, names)) => names.push(name),
                None => hoisted.push((ty, vec![name])),
            }
        }
        // ⚠ True C# declares only what its text names: a variable whose every use a construct
        // took in is declared nowhere, so the body is written first and its declarations put over it.
        let mark = self.out.len();
        if self.sharp && self.options.on(Pass::DeclaredUsed) {
            self.body(body, indent);
            let written = self.out.split_off(mark);
            for (_, names) in &mut hoisted {
                names.retain(|name| named_in(&written, name));
            }
            hoisted.retain(|(_, names)| !names.is_empty());
            let set = |name: &str| assigned_first(&written, name);
            self.declared(&hoisted, indent, &set);
            self.out.push_str(&written);
            return;
        }
        self.declared(&hoisted, indent, &|_| false);
        self.body(body, indent);
    }

    /// The lines that declare `hoisted`, each type's names together; `set` says of a name that the text assigns it before anything can read it.
    fn declared(
        &mut self,
        hoisted: &[(String, Vec<String>)],
        indent: usize,
        set: &dyn Fn(&str) -> bool,
    ) {
        // ⚠ C# reads no local before it is assigned on every way there: under `zero-init` each
        // is given the zero it starts as, which the read-back takes for no statement. The zero
        // changes nothing the code does, so leaving it out where the text sets the local first
        // is a choice of how it reads alone.
        let zero = self.sharp && self.options.on(Pass::ZeroInit);
        for (ty, names) in hoisted {
            // The form of old holds eight names a line; true C# fills each line to the width.
            let most = if self.sharp { names.len() } else { 8 };
            for few in names.chunks(most.max(1)) {
                let few: Vec<String> = match zero {
                    true => (few.iter())
                        .map(|name| match set(name) {
                            true => name.clone(),
                            false => format!("{name} = {}", zero_of(ty)),
                        })
                        .collect(),
                    false => few.to_vec(),
                };
                self.line(indent, &format!("{ty} {};", few.join(", ")));
            }
        }
    }

    /// Writes `stmts` and everything nested in them.
    // An explicit stack: a body nests as deep as its listing does, and a chain of `else if` is
    // as deep as it is long.
    fn body(&mut self, stmts: &[tree::Stmt], indent: usize) {
        let mut work = vec![Work::Run(stmts, indent)];
        while let Some(item) = work.pop() {
            match item {
                Work::Line(indent, text) => self.line(indent, text),
                Work::Text(indent, text) => self.line(indent, &text),
                Work::Simples(parts, indent) => self.simples(parts, indent),
                Work::Exit(label, was) => self.exit_was(label, was),
                Work::Returned(was) => self.returned = was,
                Work::Run(stmts, indent) => {
                    if let Some((first, rest)) = stmts.split_first() {
                        // ⚠ Only the form of old pairs the two itself: in true C# a pass says
                        // they are one statement, and without it they print as the two they are.
                        let pair = match self.plain || self.sharp {
                            true => None,
                            false => self.constructed(first, rest.first()),
                        };
                        let pair = pair.or_else(|| self.made_into(first, rest.first(), indent));
                        match pair {
                            Some(text) => {
                                if text.contains('\n') {
                                    push_indent(self.out, self.depth + indent);
                                    self.out.push_str(&text);
                                    self.out.push('\n');
                                } else {
                                    self.line(indent, &text);
                                }
                                work.push(Work::Run(&rest[1..], indent));
                            }
                            None => {
                                work.push(Work::Run(rest, indent));
                                self.stmt(first, indent, &mut work);
                            }
                        }
                    }
                }
                Work::Else(els, indent) => self.otherwise(els, indent, &mut work),
                Work::Cases(cases, indent, labels) => {
                    if let Some((case, rest)) = cases.split_first() {
                        work.push(Work::Cases(rest, indent, labels));
                        for label in &case.labels {
                            match label {
                                Some(value) => {
                                    let text = format!("case {}:", self.label(*value, labels));
                                    self.line(indent + 1, &text);
                                }
                                None => self.line(indent + 1, "default:"),
                            }
                        }
                        if let Some(closer) = self.closer(case, rest, labels) {
                            work.push(Work::Text(indent + 2, closer));
                        }
                        work.push(Work::Run(&case.body, indent + 2));
                    }
                }
                Work::Until(cond, indent) => {
                    let cond = self.cond(cond, 0);
                    self.line(indent, &format!("while ({cond});"));
                }
            }
        }
    }

    /// Opens a block under the line just written; `after` is what follows its closing brace.
    fn open<'b>(
        &mut self,
        block: &'b [tree::Stmt],
        indent: usize,
        after: Option<Work<'b>>,
        work: &mut Vec<Work<'b>>,
    ) {
        self.line(indent, "{");
        work.extend(after);
        work.push(Work::Line(indent, "}"));
        work.push(Work::Run(block, indent + 1));
    }

    fn otherwise<'b>(&mut self, els: &'b [tree::Stmt], indent: usize, work: &mut Vec<Work<'b>>) {
        match els {
            [] => {}
            // ⚠ The readable form only: the listing's own syntax has no `else if`.
            [tree::Stmt::If { cond, then, els }] if !self.plain => {
                self.branch("else if", cond, then, els, indent, work);
            }
            _ => {
                self.line(indent, "else");
                self.open(els, indent, None, work);
            }
        }
    }

    /// Whether true C# writes nothing for `arm`: it is empty, or holds only what the compiler added and the source level leaves out.
    fn unwritten(&self, arm: &[tree::Stmt]) -> bool {
        let hides = self.options.level == Level::Source;
        let hidden = |stmt: &tree::Stmt| match stmt {
            tree::Stmt::Sugar(sugar) => hides && matches!(**sugar, tree::Sugar::Hidden(_)),
            _ => false,
        };
        self.sharp && arm.iter().all(hidden)
    }

    /// Writes an `if` under `word` with its arms: an arm nothing is written for is no `else`, and where it is the first the other stands under the test turned round.
    // The test is made once either way, and the same arm runs.
    fn branch<'b>(
        &mut self,
        word: &str,
        cond: &'b Expr,
        then: &'b [tree::Stmt],
        els: &'b [tree::Stmt],
        indent: usize,
        work: &mut Vec<Work<'b>>,
    ) {
        match (self.unwritten(then), self.unwritten(els)) {
            (true, false) => {
                let (turned, _) = self.truth(cond, true, true);
                self.line(indent, &format!("{word} ({turned})"));
                self.open(els, indent, None, work);
            }
            (_, true) => {
                self.test(word, cond, indent);
                self.open(then, indent, None, work);
            }
            (false, false) => {
                self.test(word, cond, indent);
                self.open(then, indent, Some(Work::Else(els, indent)), work);
            }
        }
    }

    fn stmt<'b>(&mut self, stmt: &'b tree::Stmt, indent: usize, work: &mut Vec<Work<'b>>) {
        match stmt {
            tree::Stmt::Simple(s) => {
                let text = self.statement(s);
                self.line(indent, &format!("{text};"));
            }
            tree::Stmt::If { cond, then, els } => {
                self.branch("if", cond, then, els, indent, work);
            }
            tree::Stmt::While { cond, body } => {
                self.test("while", cond, indent);
                self.open(body, indent, None, work);
            }
            tree::Stmt::DoWhile { body, cond } => {
                self.line(indent, "do");
                self.open(body, indent, Some(Work::Until(cond, indent)), work);
            }
            tree::Stmt::For {
                init,
                cond,
                step,
                body,
            } => {
                let init = init
                    .as_deref()
                    .map(|s| self.statement(s))
                    .unwrap_or_default();
                let cond = cond.as_ref().map(|e| self.cond(e, 0)).unwrap_or_default();
                let step = step.as_deref().map(|s| self.simple(s)).unwrap_or_default();
                self.line(indent, &format!("for ({init}; {cond}; {step})"));
                self.open(body, indent, None, work);
            }
            tree::Stmt::Switch { value, cases } => {
                let labels = self.labels(value, cases);
                let value = match labels {
                    Labels::Decimal if self.plain => self.value(value),
                    Labels::Decimal => self.switched_for(value, cases),
                    // Labels an `int` holds every one of are compared with the `int` itself.
                    Labels::Hex | Labels::Hashes if self.implies() && csharp::int_labels(cases) => {
                        self.switched(value)
                    }
                    Labels::Hex | Labels::Hashes => self.as_uint(bits(value)).0,
                    Labels::Members(_) if !self.options.on(Pass::Enums) => {
                        match enum_field(self.project, value) {
                            Some((_, addr, owner, offset)) => {
                                let base = self.expr(addr, POSTFIX);
                                format!("{base}.{}", self.field_name(Some(owner), offset))
                            }
                            None => self.switched_for(value, cases),
                        }
                    }
                    Labels::Members(_) | Labels::Read(_) => self.enum_subject(value, labels),
                };
                self.line(indent, &format!("switch ({value})"));
                self.line(indent, "{");
                work.push(Work::Line(indent, "}"));
                work.push(Work::Cases(cases, indent, labels));
            }
            tree::Stmt::Break => self.line(indent, "break;"),
            tree::Stmt::Continue => self.line(indent, "continue;"),
            tree::Stmt::Return(_) if self.returned.is_some() => {
                self.line(indent, self.returned.unwrap_or_default());
            }
            tree::Stmt::Return(None) => self.line(indent, "return;"),
            // ⚠ An `async` method hands its task back wherever it leaves: with the last such
            // `return` out of sight, one that showed the task would read as the method's result.
            tree::Stmt::Return(Some(value)) if self.back.as_ref() == Some(value) => {
                self.line(indent, "return;");
            }
            tree::Stmt::Return(Some(value)) => {
                let value = self.handed_back(value);
                self.line(indent, &format!("return {value};"));
            }
            tree::Stmt::Goto(label) => match (self.exits.get(label), self.tail_exits.get(label)) {
                (Some(exit), _) => self.line(indent, exit),
                (None, Some(exit)) => self.line(indent, &exit.clone()),
                (None, None) => self.line(indent, &format!("goto {label};")),
            },
            // A label only `goto case` names is written as its case.
            tree::Stmt::Label(label) if self.tail_exits.contains_key(label) => {}
            tree::Stmt::Label(label) => self.line(indent, &format!("{label}: ;")),
            tree::Stmt::Unreachable if self.plain => self.line(
                indent,
                "throw new global::System.InvalidOperationException(\"Unexpected bytecode fallthrough.\");",
            ),
            tree::Stmt::Unreachable if self.sharp => self.line(
                indent,
                "throw new System.Diagnostics.UnreachableException();",
            ),
            tree::Stmt::Unreachable => self.line(indent, "unreachable;"),
            tree::Stmt::Sugar(sugar) => self.sugar(sugar, indent, work),
        }
    }

    /// The value a switch goes by, under the `int` its labels are compared with it as unless C# reads it as one already.
    // ⚠ Bare, a whole cell would be compared whole: another test than the one the code makes.
    fn switched(&mut self, value: &Expr) -> String {
        self.switched_as(value, Scalar::I32)
    }

    /// [`Writer::switched`], picking `int`, `uint`, or `long` from `cases` in true C# so every case label fits the governing type.
    fn switched_for(&mut self, value: &Expr, cases: &[tree::Case]) -> String {
        if !self.sharp {
            return self.switched_as(value, Scalar::I32);
        }
        let all: Vec<i64> = cases
            .iter()
            .flat_map(|c| &c.labels)
            .flatten()
            .copied()
            .collect();
        self.switched_as(value, switch_scalar(&all))
    }

    /// The value a switch goes by, cast to `target` whenever C# would otherwise see a non-switchable `Cell`, `Bytes4`, `void*`, or wider type.
    fn switched_as(&mut self, value: &Expr, target: Scalar) -> String {
        let value = bits(value);
        if self.sharp && self.prints_non_primitive_switch(value) {
            return format!("({}){}", target.keyword(), self.expr(value, UNARY));
        }
        let widens = target == Scalar::I32
            && matches!(
                self.kind_of(value),
                Kind::I8 | Kind::U8 | Kind::I16 | Kind::U16
            );
        match widens {
            true => self.expr(value, 0),
            false => self.cast(target, value).0,
        }
    }

    /// How the labels of a switch are written: as the 32 bits they are where one of them is no small number.
    // ⚠ Only where the value switched on is 32 bits wide: a whole cell compared with a label
    // widened by its sign is another test than its low half compared with the label's.
    fn labels(&self, value: &Expr, cases: &[tree::Case]) -> Labels {
        let kind = self.kind_of(bits(value));
        let narrow = matches!(kind, Kind::I32 | Kind::U32 | Kind::Hash);
        let labels = || cases.iter().flat_map(|case| &case.labels).flatten();
        let large = labels().any(|label| label.unsigned_abs() > 0x1_0000);
        let fit = labels().all(|label| (-0x8000_0000..0x1_0000_0000i64).contains(label));
        let texts = kind == Kind::Hash && self.options.on(Pass::HashText);
        if let Some(labels) = self.enum_labels(value, cases) {
            return labels;
        }
        // A field of an enum switched on is labelled by its members where a list names every one.
        let on = self.sharp && self.options.on(Pass::Kinds);
        let of = enum_field(self.project, value).filter(|_| on);
        let named = of.map(|(key, ..)| key).filter(|key| {
            let listed = |label: &i64| self.enum_member(*key, *label as u64).is_some();
            let mut labels = labels();
            labels.next().is_some_and(listed) && labels.all(listed)
        });
        if let Some(key) = named {
            return Labels::Members(key);
        }
        match (self.sharp && narrow && large && fit, texts) {
            (false, _) => Labels::Decimal,
            (true, false) => Labels::Hex,
            (true, true) => Labels::Hashes,
        }
    }

    /// One label of a switch.
    fn label(&self, value: i64, labels: Labels) -> String {
        if let Labels::Members(key) | Labels::Read(key) = labels {
            if self.options.on(Pass::Enums) {
                return self.enum_label(key, value);
            }
            let member = self.enum_member(key, value as u64);
            return member.unwrap_or_else(|| value.to_string());
        }
        let listed = Const {
            bits: u64::from(value as u32),
            kind: Kind::U32,
        };
        let text = match labels {
            // ⚠ A likely text only where any number may be written by one.
            Labels::Hashes if self.options.on(Pass::HashValues) => {
                self.names.likely_text(value as u32)
            }
            Labels::Hashes => self.names.text(value as u32),
            Labels::Hex if self.listed(&listed) => self.names.likely_text(value as u32),
            Labels::Decimal | Labels::Hex | Labels::Members(_) | Labels::Read(_) => None,
        };
        match (labels, text) {
            (Labels::Decimal, _) => value.to_string(),
            (_, Some(text)) => format!("Hash({})", spell::string(text)),
            (_, None) => format!("0x{:08X}", value as u32),
        }
    }

    /// `E.Member` for the value of the enum `key` a cell holds, where a list names the member; `None` where none does, or the type is no enum.
    fn enum_member(&self, key: TypeKey, bits: u64) -> Option<String> {
        use crate::project::types;
        let of = types::enumeration(self.project, key)?;
        let low = of.value(bits)?;
        // Only a member the enum's declaration writes, with the value it writes it with.
        let members = types::declared_members(self.project, self.names, key);
        let (.., member) = members.into_iter().find(|(_, held, _)| *held == low)?;
        let name = types::display(self.project, self.names, key);
        Some(format!("{name}.{member}"))
    }

    /// The line that says where a case of true C# goes on to, which may not run into the next unsaid.
    // ⚠ A wrong `true` from `falls` costs a line nothing reaches; a wrong `false` would leave a
    // case C# refuses.
    fn closer(&self, case: &tree::Case, rest: &[tree::Case], labels: Labels) -> Option<String> {
        if !self.sharp || !falls(&case.body) {
            return None;
        }
        match rest.first() {
            None => Some("break;".to_owned()),
            // An empty body is the next case's: its labels stand above that one's.
            Some(_) if case.body.is_empty() => None,
            Some(next) => match next.labels.first()? {
                Some(value) => Some(format!("goto case {};", self.label(*value, labels))),
                None => Some("goto default;".to_owned()),
            },
        }
    }

    /// A source construct: its keyword and its blocks where its pass is on and its parts say what to write, else the statements it stands for.
    // The listing's own syntax has none, so the plain form always writes the statements.
    fn sugar<'b>(&mut self, sugar: &'b tree::Sugar, indent: usize, work: &mut Vec<Work<'b>>) {
        if self.plain {
            return self.lowered(sugar, indent);
        }
        if self.old {
            return self.old_sugar(sugar, indent, work);
        }
        let options = self.options;
        let on = |pass: Pass| options.on(pass);
        match sugar {
            // What the compiler added and no source wrote shows only below the source level.
            tree::Sugar::Hidden(_) if self.options.level == Level::Source => {}
            tree::Sugar::Hidden(stmts) => work.push(Work::Run(stmts, indent)),
            tree::Sugar::Group { kind, parts } => self.group(*kind, parts, indent),
            tree::Sugar::Await { after, .. } if on(Pass::Await) => {
                let Some(read) = async_await::reading(sugar) else {
                    return self.lowered(sugar, indent);
                };
                self.simples(read.shown, indent);
                // `await` binds as a unary operator does: a choice or a comparison it awaits is in parentheses.
                let awaited = self.expr(bits(read.awaited), UNARY);
                match read.taken {
                    // The one statement that asks the awaiter for its result takes what the `await` yields.
                    async_await::Taken::Assigned(target) => {
                        let text = format!("{} = await {awaited};", self.var(target));
                        self.line(indent, &text);
                    }
                    async_await::Taken::Dropped => {
                        self.line(indent, &format!("await {awaited};"));
                    }
                    // ⚠ A store given the result is written as it is, after the await: its value
                    // asks the awaiter, which the store's own text says.
                    async_await::Taken::Stored(_) | async_await::Taken::Nothing => {
                        self.line(indent, &format!("await {awaited};"));
                        self.simples(after, indent);
                    }
                }
            }
            tree::Sugar::Yield { .. } if on(Pass::Iterators) && async_await::breaks(sugar) => {
                self.line(indent, "yield break;");
            }
            tree::Sugar::Yield { value, .. } if on(Pass::Iterators) => match value.as_slice() {
                // The one statement that keeps what is yielded says what that is.
                [Stmt::Assign { value: kept, .. }
                | Stmt::Store { value: kept, .. }
                | Stmt::StoreBytes { value: kept, .. }] => {
                    let yielded = self.value(kept);
                    self.line(indent, &format!("yield return {yielded};"));
                }
                _ => {
                    self.simples(value, indent);
                    self.line(indent, "yield return;");
                }
            },
            tree::Sugar::Foreach { .. } => self.foreach(sugar, indent, work),
            tree::Sugar::Guarded {
                kind: tree::Guard::Using,
                ..
            } if on(Pass::Using) => self.blocked(sugar, indent, work),
            tree::Sugar::Guarded {
                kind: tree::Guard::Lock,
                ..
            } if on(Pass::Lock) => self.blocked(sugar, indent, work),
            tree::Sugar::Try { .. } | tree::Sugar::Throw(_) if on(Pass::Try) => {
                self.blocked(sugar, indent, work);
            }
            tree::Sugar::SwitchOn { arms, default } => {
                if !(on(Pass::SwitchOn) && self.switch_on(arms, default, indent, work)) {
                    self.lowered(sugar, indent);
                }
            }
            tree::Sugar::Event { seed, round, again } => {
                if !(on(Pass::Events) && self.event(seed, round, again, indent)) {
                    self.lowered(sugar, indent);
                }
            }
            tree::Sugar::Cached {
                test, made, kept, ..
            } => {
                if !(on(Pass::Lambdas) && self.cached(test, made, kept, indent)) {
                    self.lowered(sugar, indent);
                }
            }
            tree::Sugar::Inlined { .. } if on(Pass::Inlined) => self.inlined(sugar, indent, work),
            tree::Sugar::InlinedForeach { .. } => self.inlined_foreach(sugar, indent, work),
            tree::Sugar::Tail { .. } if on(Pass::Inlined) => self.tail(sugar, indent, work),
            _ => self.lowered(sugar, indent),
        }
    }

    /// Writes a `using`, a `lock`, a `try` or a `throw` by its keyword; nothing for any other construct.
    fn blocked<'b>(&mut self, sugar: &'b tree::Sugar, indent: usize, work: &mut Vec<Work<'b>>) {
        match sugar {
            tree::Sugar::Guarded {
                kind, enter, body, ..
            } => {
                let (taken, shown) = match enter.split_last() {
                    Some((taken, rest)) => (Some(taken), rest),
                    None => (None, enter.as_slice()),
                };
                self.simples(shown, indent);
                let held = match (kind, taken) {
                    (tree::Guard::Lock, Some(Stmt::Eval(Expr::Call { args, .. })))
                        if !args.is_empty() =>
                    {
                        self.value(&args[0])
                    }
                    (_, Some(taken)) => self.simple(taken),
                    (_, None) => String::new(),
                };
                let word = match kind {
                    tree::Guard::Using => "using",
                    tree::Guard::Lock => "lock",
                };
                self.line(indent, &format!("{word} ({held})"));
                self.open(body, indent, None, work);
            }
            tree::Sugar::Try {
                body,
                catches,
                finally,
            } => {
                self.line(indent, "try");
                // Pushed last to first: the handlers follow the body and `finally` follows them.
                if !finally.is_empty() {
                    work.push(Work::Line(indent, "}"));
                    work.push(Work::Run(finally, indent + 1));
                    work.push(Work::Line(indent, "{"));
                    work.push(Work::Line(indent, "finally"));
                }
                for catch in catches.iter().rev() {
                    work.push(Work::Line(indent, "}"));
                    work.push(Work::Run(&catch.body, indent + 1));
                    work.push(Work::Line(indent, "{"));
                    work.push(Work::Text(indent, self.catch_head(catch)));
                }
                self.open(body, indent, None, work);
            }
            tree::Sugar::Throw(raise) => match &**raise {
                Stmt::Eval(Expr::Call { args, .. }) if args.len() == 1 => {
                    let thrown = self.value(&args[0]);
                    self.line(indent, &format!("throw {thrown};"));
                }
                other => {
                    let text = self.simple(other);
                    self.line(indent, &format!("{text};"));
                    self.line(indent, "throw;");
                }
            },
            _ => {}
        }
    }

    /// Writes the statements a source construct stands for.
    // ⚠ They are a copy, so no assignment among them is one `sites` holds: what a construct
    // written this way assigns must be declared at the top of the function, as `placement` has it.
    fn lowered(&mut self, sugar: &tree::Sugar, indent: usize) {
        let stmts = sugar.clone().desugar();
        self.body(&stmts, indent);
    }

    /// Writes simple statements a source construct holds, a line each.
    fn simples(&mut self, parts: &[Stmt], indent: usize) {
        for part in parts {
            let text = self.statement(part);
            self.line(indent, &format!("{text};"));
        }
    }

    fn catch_head(&self, catch: &tree::Catch) -> String {
        match (catch.ty, catch.var) {
            (Some(ty), Some(var)) => format!("catch ({} {})", self.key_name(ty), self.var(var)),
            (Some(ty), None) => format!("catch ({})", self.key_name(ty)),
            (None, _) => "catch".to_owned(),
        }
    }

    /// The name a type prints under by its key: the user's, else `type_` and the hash.
    fn key_name(&self, key: TypeKey) -> String {
        match self.names.type_name(key.0) {
            Some(name) => name.to_owned(),
            None => key.to_string(),
        }
    }

    /// `e` as the source construct `kind` reads it, where `e` has the shape that construct takes; else `e` as it is.
    fn sugared(&mut self, kind: ExprSugar, e: &Expr) -> (String, u8) {
        if self.old {
            return self.old_sugared(kind, e);
        }
        let pass = match kind {
            ExprSugar::Method => Some(Pass::Receivers),
            ExprSugar::Field { .. } => Some(Pass::Fields),
            ExprSugar::Property => Some(Pass::Properties),
            ExprSugar::Operator => Some(Pass::Operators),
            ExprSugar::Lambda => Some(Pass::Lambdas),
            ExprSugar::Coalesce | ExprSugar::NullConditional | ExprSugar::Is => Some(Pass::NullOps),
            ExprSugar::Concat => Some(Pass::Concat),
            ExprSugar::Out | ExprSugar::Ref => Some(Pass::RefOut),
            ExprSugar::Tuple => Some(Pass::Tuples),
            // No name switches these two: they are written wherever the tree holds one.
            ExprSugar::Convert | ExprSugar::TypeOf => None,
        };
        if pass.is_some_and(|pass| !self.options.on(pass)) {
            return self.spelled(e);
        }
        match (kind, e) {
            (ExprSugar::Method, Expr::Call { callee, args, .. }) => {
                if let Some((receiver, _)) = args.split_first() {
                    let receiver = match bits(receiver) {
                        Expr::AddrOf { var, cell: 0 } if is_value_builtin(callee) => self.var(*var),
                        _ => self.expr(receiver, POSTFIX),
                    };
                    let passed = self.arguments(callee, args, 1);
                    let text = format!("{receiver}.{}({passed})", self.called(callee));
                    return (text, POSTFIX);
                }
            }
            (ExprSugar::Property, Expr::Call { callee, args, .. }) => {
                if let Some(read) = self.property_use(e) {
                    return read;
                }
                let called = self.called(callee);
                let name = match classes::accessor(&called) {
                    Some((_, property)) => property.to_owned(),
                    None => called,
                };
                match args.as_slice() {
                    // A static getter of the runtime's own types, by the type that declares it.
                    [] if matches!(callee, Callee::Builtin { .. }) => {
                        let full = self.callee(callee);
                        if let Some((owner, _)) = full.rsplit_once('.') {
                            return (format!("{owner}.{name}"), POSTFIX);
                        }
                    }
                    [receiver] => {
                        let receiver = self.expr(receiver, POSTFIX);
                        return (format!("{receiver}.{name}"), POSTFIX);
                    }
                    // A setter's use is made only where the call is the whole of its statement.
                    [receiver, value] => {
                        let receiver = self.expr(receiver, POSTFIX);
                        let value = self.value(value);
                        return (format!("{receiver}.{name} = {value}"), 0);
                    }
                    _ => {}
                }
            }
            (ExprSugar::Field { owner }, Expr::Load { ty, addr, offset }) => {
                let place = format!(
                    "{}{}",
                    self.field_base(addr),
                    self.field_name(Some(owner), *offset)
                );
                // ⚠ The field's own type is said where it is declared: a reading of its bytes
                // as anything else is said here, as it is of any place.
                let declared = self.project.field(owner, *offset);
                let own = declared.is_some_and(|field| {
                    field.kind == ty.kind() || (field.kind == Kind::Hash && *ty == Scalar::U32)
                });
                let own = own || declared.is_some_and(|field| unkinded(field, *ty));
                let own = own || self.truth_field(owner, e);
                return match own {
                    true => (place, POSTFIX),
                    false => self.read_as(*ty, place, POSTFIX),
                };
            }
            (ExprSugar::Field { owner }, Expr::LoadBytes { addr, offset, .. }) => {
                let base = self.field_base(addr);
                let name = self.field_name(Some(owner), *offset);
                return (format!("{base}{name}"), POSTFIX);
            }
            (ExprSugar::Field { owner }, Expr::ByteOffset { addr, offset }) => {
                if let Expr::Const(c) = &**offset {
                    if let Ok(off) = u32::try_from(c.bits) {
                        let base = self.field_base(addr);
                        let name = self.field_name(Some(owner), off);
                        let stack_local = matches!(
                            bits(addr),
                            Expr::AddrOf { var, cell: 0 }
                                if !matches!(var, Var::Global { .. }) && !self.is_captured(*var)
                        );
                        if self.sharp && !base.contains("->") && !stack_local {
                            return (format!("addr(ref {base}{name})"), POSTFIX);
                        }
                        return (format!("&{base}{name}"), UNARY);
                    }
                }
            }
            (
                ExprSugar::Operator,
                Expr::Call {
                    callee: Callee::Builtin { path, .. },
                    args,
                    ..
                },
            ) => {
                let op = path.rsplit('.').next().and_then(spell::operator);
                if let (Some(op), [l, r]) = (op, args.as_slice()) {
                    let p = op.precedence();
                    let text = match matches!(op, BinOp::Eq | BinOp::Ne) {
                        // Zero cells are as many as the other side holds.
                        true => format!("{} {} {}", self.side(l), op.symbol(), self.side(r)),
                        false => {
                            format!(
                                "{} {} {}",
                                self.expr(l, p),
                                op.symbol(),
                                self.expr(r, p + 1)
                            )
                        }
                    };
                    return (text, p);
                }
            }
            // ⚠ No delegate type of C# takes a method group of any shape: `del` makes the one a script holds of it.
            (ExprSugar::Lambda, Expr::FunctionRef { program, at }) => {
                let group = self.function_ref(*program, *at);
                return match self.sharp {
                    true => (format!("del({group})"), POSTFIX),
                    false => (group, POSTFIX),
                };
            }
            (ExprSugar::Coalesce, Expr::Select { then, els, .. }) => {
                let lhs = bits(then);
                let rhs = bits(els);
                let left = self.expr(lhs, 2);
                let l_kind = self.kind_of(lhs);
                let right = if self.sharp && reference(&l_kind) {
                    if is_zero(rhs) {
                        "null".to_owned()
                    } else {
                        let ty_text = self.kind_text(&l_kind);
                        let target = (ty_text != "object").then_some(ty_text);
                        match self.kind_of(rhs) {
                            Kind::Pointer => {
                                let (operand, binds) = self.spelled(rhs);
                                let boxed =
                                    format!("(object)(Cell){}", cast_wrap("Cell", operand, binds));
                                match target {
                                    Some(ty) => format!("({ty}){boxed}"),
                                    None => boxed,
                                }
                            }
                            Kind::Unknown => {
                                let (operand, binds) = self.spelled(rhs);
                                let boxed =
                                    format!("(object){}", cast_wrap("object", operand, binds));
                                match target {
                                    Some(ty) => format!("({ty}){boxed}"),
                                    None => boxed,
                                }
                            }
                            _ => self.expr(rhs, 2),
                        }
                    }
                } else {
                    self.expr(rhs, 2)
                };
                return (format!("{left} ?? {right}"), 1);
            }
            (ExprSugar::NullConditional, Expr::Select { then, .. }) => {
                let (mut field, mut owner) = (bits(then), None);
                if let Expr::Sugar {
                    kind: ExprSugar::Field { owner: of },
                    e: inner,
                } = field
                {
                    (field, owner) = (&**inner, Some(*of));
                }
                // ⚠ Only a field read whole: a narrower reading of nothing would not be null.
                if let Expr::Load {
                    ty: Scalar::U64,
                    addr,
                    offset,
                } = field
                {
                    let tested = self.expr(bits(addr), POSTFIX);
                    return (
                        format!("{tested}?.{}", self.field_name(owner, *offset)),
                        POSTFIX,
                    );
                }
            }
            (ExprSugar::Concat, Expr::Call { args, .. }) if !args.is_empty() => {
                let p = BinOp::Add.precedence();
                let parts: Vec<String> = args.iter().map(|arg| self.expr(arg, p + 1)).collect();
                return (parts.join(" + "), p);
            }
            (
                ExprSugar::Convert,
                Expr::Call {
                    callee: Callee::Intrinsic { name, ty, .. },
                    args,
                    ..
                },
            ) => {
                // The type converted to: the intrinsic's own, or the one its name holds in `<>`.
                let generic = name.split_once('<');
                let to = match ty {
                    Some(ty) => Some(ty.name.as_str()),
                    None => generic.and_then(|(_, rest)| rest.strip_suffix('>')),
                };
                if let (Some(to), [value]) = (to, args.as_slice()) {
                    return self.enum_cast(to, value);
                }
            }
            (ExprSugar::Out | ExprSugar::Ref, Expr::AddrOf { var, cell: 0 }) => {
                let word = match kind {
                    ExprSugar::Out => "out",
                    _ => "ref",
                };
                // An `out` whose variable the statement before only made zero declares it.
                let ty = match self.outs.contains(var) {
                    false => String::new(),
                    true => format!("{} ", self.declared_type(*var)),
                };
                return (format!("{word} {ty}{}", self.var(*var)), UNARY);
            }
            (ExprSugar::Tuple, Expr::Cells(items)) => {
                return (format!("({})", self.list(items)), POSTFIX);
            }
            (ExprSugar::Is, test) => {
                if let Some((holds, ty, value)) = crate::passes::sugar_expressions::type_test(test)
                {
                    // As weak as `as`, so that a comparison puts it in parentheses.
                    let text =
                        format!("{} is {}", self.tested_object(value, 9), self.type_name(ty));
                    return match holds {
                        true => (text, 6),
                        false => (format!("!({text})"), UNARY),
                    };
                }
            }
            _ => {}
        }
        self.spelled(e)
    }

    /// A method's own name: the last part of the name its call goes by.
    fn called(&self, callee: &Callee) -> String {
        let name = self.callee(callee);
        name.rsplit('.').next().unwrap_or(&name).to_owned()
    }

    /// The name a reference to the function at `at` of `program` is written under.
    fn function_ref(&self, program: u32, at: u32) -> String {
        // The top byte of a reference's offset holds its flags.
        let at = at & 0x00FF_FFFF;
        let own = self.function_name(program, at, &format!("func_{at:06X}"));
        let unnamed = format!("program_{program:08X}.{own}");
        self.member(program, own, unnamed)
    }

    /// A place read as `ty`: bare for a whole cell, under a cast for an integer, and in true C# as its bits for a float, which a cast would convert.
    fn read_as(&self, ty: Scalar, place: String, binds: u8) -> (String, u8) {
        match ty {
            Scalar::U64 => (place, binds),
            Scalar::F32 | Scalar::F64 if self.sharp => {
                (format!("as_{}({place})", ty.name()), POSTFIX)
            }
            _ => (
                format!("({}){}", ty.keyword(), wrap(place, binds, UNARY)),
                UNARY,
            ),
        }
    }

    /// The two values `e` compares by their type's own `==` or `!=`, and whether it is `==`.
    // The form of old finds the call itself; in true C# the operators pass says which calls are one.
    fn equated<'e>(&self, e: &'e Expr) -> Option<(bool, &'e Expr, &'e Expr)> {
        match e {
            Expr::Call { callee, args, .. } if !self.sharp => self.equality(callee, args),
            Expr::Sugar {
                kind: ExprSugar::Operator,
                e: inner,
            } if !self.old && self.options.on(Pass::Operators) => {
                let Expr::Call {
                    callee: Callee::Builtin { path, .. },
                    args,
                    ..
                } = &**inner
                else {
                    return None;
                };
                match (path.rsplit('.').next(), args.as_slice()) {
                    (Some("op_Equality"), [l, r]) => Some((true, l, r)),
                    (Some("op_Inequality"), [l, r]) => Some((false, l, r)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// A simple statement without its semicolon, declaring its target where this is the place to.
    fn statement(&mut self, s: &Stmt) -> String {
        let text = self.simple(s);
        let declared = match s {
            Stmt::Assign { target, .. } => Some(*target),
            Stmt::ZeroBytes { .. } => self.whole_clear(s),
            _ => None,
        };
        match declared {
            Some(var) if self.sites.contains(&std::ptr::from_ref(s)) => {
                format!("{} {text}", self.declared_type(var))
            }
            _ => text,
        }
    }

    /// The variable `s` clears whole in true C#, where `s` is a `ZeroBytes` matching every byte of that variable.
    fn whole_clear(&self, s: &Stmt) -> Option<Var> {
        self.sharp
            .then(|| {
                whole_clear(
                    s,
                    self.head,
                    Some(self.project),
                    self.options.on(Pass::Kinds),
                )
            })
            .flatten()
    }

    /// `value` on the left of `is` or `as` at minimum precedence `min`: in true C#, wraps `void*` or unproved `Cell` via `object` so C# accepts `is`/`as`.
    fn tested_object(&mut self, value: &Expr, min: u8) -> String {
        if self.sharp {
            let inner = bits(value);
            let cast_ref = matches!(
                inner,
                Expr::Call { callee: Callee::Intrinsic { name, .. }, args, .. }
                    if (name.starts_with("try_cast<") || name.starts_with("cast<")) && args.len() == 1
            );
            if !cast_ref {
                match self.kind_of(inner) {
                    Kind::Pointer => {
                        let (operand, binds) = self.spelled(value);
                        return format!("((object)(Cell){})", cast_wrap("Cell", operand, binds));
                    }
                    Kind::Unknown => {
                        let (operand, binds) = self.spelled(value);
                        return format!("((object){})", cast_wrap("object", operand, binds));
                    }
                    _ => {}
                }
            }
        }
        self.expr(value, min)
    }

    /// The right-hand side of a `Stmt::Store` of `kind` writing `value`, when no field-specific spelling replaced it; keeps `unchecked((int)0x...)` where `signed_i32` says the target field is C# `int`.
    fn store_rhs_for(&mut self, kind: StoreKind, value: &Expr, signed_i32: bool) -> String {
        let target = match signed_i32 {
            true => StoreTarget::SignedI32,
            false => StoreTarget::Plain,
        };
        self.store_rhs_target(kind, value, target)
    }

    /// [`Writer::store_rhs_for`], distinguishing untyped, `int` (`SignedI32`), and `uint`/`Hash` (`UnsignedU32`) 32-bit targets.
    fn store_rhs_target(&mut self, kind: StoreKind, value: &Expr, target: StoreTarget) -> String {
        let narrow = match kind {
            StoreKind::U8 => Some(Scalar::U8),
            StoreKind::U16 => Some(Scalar::U16),
            StoreKind::I32 if target == StoreTarget::UnsignedU32 => Some(Scalar::U32),
            StoreKind::I32 => Some(Scalar::I32),
            StoreKind::U64 | StoreKind::Ref => None,
        };
        match (narrow, kind, bits(value)) {
            (Some(Scalar::I32 | Scalar::U32), ..) if self.kind_of(value) == Kind::Bool => {
                self.expr(value, 0)
            }
            (Some(Scalar::U32), ..) if target == StoreTarget::UnsignedU32 => {
                if let Some(float) = self.likely(value) {
                    return float;
                }
                if let Some(text) = self.narrow_for(value, true, false) {
                    return text;
                }
                if self.prints_i32(value) {
                    return self.cast(Scalar::U32, bits(value)).0;
                }
                self.stored_for(Scalar::U32, value, false)
            }
            (Some(to), ..) => self.stored_for(to, value, target == StoreTarget::SignedI32),
            // Eight bytes of a number: a bare one would read as the four an `int` takes.
            (None, StoreKind::U64, Expr::Const(c)) if c.kind.is_integer() => {
                let text = self.value(value);
                // An `(int)` in front already says how the eight bytes come about.
                // ⚠ The suffix belongs to the number, before a note on what its bits say.
                let cast = text.starts_with('(') || text.starts_with("unchecked(");
                match (cast, text.split_once(" /*")) {
                    (true, _) => text,
                    (false, Some((number, note))) => format!("{number}L /*{note}"),
                    (false, None) => format!("{text}L"),
                }
            }
            (None, ..) => self.widened(value),
        }
    }

    /// What a field read through `addr` is written after, with its mark: a variable's own bytes as the place they are, `(&x)->` where `x` holds one cell and `x.` where it holds several, `a[i].` at an element of an array of values, and `e.` after any other address.
    fn field_base(&mut self, addr: &Expr) -> String {
        if let Some(element) = self.element_at(addr) {
            return format!("{element}.");
        }
        match addr {
            Expr::AddrOf { var, cell: 0 } if self.single(*var) => {
                format!("(&{})->", self.var(*var))
            }
            Expr::AddrOf { var, cell: 0 } => format!("{}.", self.var(*var)),
            _ => format!("{}.", self.expr(addr, POSTFIX)),
        }
    }

    /// Whether a dot after `var` goes through what it holds: true C# with `fields` on, and a variable [`reads_through`] says holds one cell.
    fn single(&self, var: Var) -> bool {
        self.sharp && self.options.on(Pass::Fields) && reads_through(self.head, var)
    }

    /// The script value type `addr` is the address of an element of, where the array is a variable the kinds pass declares an array of values of it: [`element_type`].
    fn element_typed(&self, addr: &Expr) -> Option<TypeKey> {
        element_type(self.head, self.project, addr)
    }

    /// `a[i]` in true C# where `addr` is the address of element `i` of an array of values [`element_type`] types: what stands at that address is the element, in place.
    fn element_at(&mut self, addr: &Expr) -> Option<String> {
        if !self.sharp {
            return None;
        }
        self.element_typed(addr)?;
        let Expr::Call { args, .. } = addr else {
            return None;
        };
        let [array, index] = args.as_slice() else {
            return None;
        };
        Some(self.element(array, index))
    }

    /// Whether an access of `bytes` bytes at the sum of `fields` from `base` is a field of an element of an array of values: [`in_element`].
    fn element_holds(&self, base: &Expr, fields: &[u64], bytes: Option<u32>) -> bool {
        let at = fields
            .iter()
            .try_fold(0u64, |sum, field| sum.checked_add(*field));
        match (at, bytes) {
            (Some(at), Some(bytes)) => in_element(self.head, self.project, base, at, bytes),
            _ => false,
        }
    }

    /// `x = value` for a store [`whole_store`] says true C# writes as the variable assigned; `None` elsewhere.
    // ⚠ The value is the bits the store writes as the kind reads them: a float from a constant's
    // bits or under `as_f32`, never converted, and a truth as the 0 or 1 it is.
    fn assigned_whole(
        &mut self,
        kind: StoreKind,
        addr: &Expr,
        offset: u32,
        value: &Expr,
    ) -> Option<String> {
        let var = whole_store(self.head, &self.options, addr, offset, kind.bytes(), value)?;
        let declared = self.head.vars.get(&var).map(|info| info.kind.clone())?;
        let text = match declared {
            Kind::F32 => match spell::folded(bits(value)) {
                Some(c) => spell::literal(&Const::f32(f32::from_bits(c.bits as u32))),
                None => self.cast(Scalar::F32, value).0,
            },
            Kind::Bool => match spell::folded(bits(value)) {
                Some(c) => ((c.bits & 0xFF) == 1).to_string(),
                None => self.expr(unread(value), 0),
            },
            Kind::I8 | Kind::U8 | Kind::I16 | Kind::U16 => {
                if self.implies() {
                    if let Some(text) = narrow_const_for_kind(&declared, kind.bytes(), value) {
                        return Some(format!("{} = {text}", self.var(var)));
                    }
                }
                let scalar = match declared {
                    Kind::I8 => Scalar::I8,
                    Kind::U8 => Scalar::U8,
                    Kind::I16 => Scalar::I16,
                    _ => Scalar::U16,
                };
                self.stored(scalar, value)
            }
            Kind::U32 | Kind::Hash => {
                self.store_rhs_target(StoreKind::I32, value, StoreTarget::UnsignedU32)
            }
            Kind::I32 => self.stored_for(Scalar::I32, value, true),
            _ => return None,
        };
        Some(format!("{} = {text}", self.var(var)))
    }

    /// Whether a variable is declared a 32-bit integer, which `++` and `--` step as the code does.
    fn is_int(&self, var: Var) -> bool {
        let kind = self.head.vars.get(&var).map(|info| &info.kind);
        matches!(kind, Some(Kind::I32 | Kind::U32))
    }

    /// `value` as a store of a whole cell takes it: widened where its kind is narrower, since a store reads as wide as its value.
    fn widened(&mut self, value: &Expr) -> String {
        let inner = bits(value);
        if let Some(whole) = self.stored_whole(inner) {
            return whole;
        }
        let kind = self.kind_of(inner);
        let narrow = kind_bytes(&kind).is_some_and(|bytes| bytes < 8);
        match (narrow, kind.is_float()) {
            (false, _) => self.expr(inner, 0),
            // ⚠ A cast would convert a float: the store writes its bits.
            (true, true) => format!("as_u64({})", self.expr(inner, 0)),
            (true, false) => format!("(long){}", self.expr(inner, UNARY)),
        }
    }

    /// An operand of an operator that works on whole cells, without the 64-bit reading that says nothing.
    // ⚠ A float keeps a reading of its bits, which C# would otherwise compare or add as a float;
    // `marked` puts `(long)` on a narrower number, which C# would otherwise work on at its width.
    fn whole_operand(&mut self, e: &Expr, marked: bool, min: u8) -> String {
        let inner = bits(e);
        if self.kind_of(inner).is_float() {
            let (text, binds) = self.cast(Scalar::I64, inner);
            return wrap(text, binds, min);
        }
        match marked && !matches!(inner, Expr::Const(_)) {
            true => wrap(format!("(long){}", self.expr(inner, UNARY)), UNARY, min),
            false => self.expr(inner, min),
        }
    }

    /// Whether C# takes `e` for a number narrower than a cell: a constant, or a value of such a kind.
    fn thin(&self, e: &Expr) -> bool {
        let narrow = kind_bytes(&self.kind_of(e)).is_some_and(|bytes| bytes < 8);
        narrow || matches!(e, Expr::Const(_))
    }

    /// An expression evaluated for its effect alone: as it stands where C# takes it for a statement, else given to a discard.
    fn evaluated(&mut self, e: &Expr) -> String {
        let (text, binds) = self.spelled(e);
        let mut inner = e;
        while let Expr::Sugar { e: under, .. } = inner {
            inner = &**under;
        }
        let call = matches!(inner, Expr::Call { .. }) && binds == POSTFIX && text.ends_with(')');
        // ⚠ `typeof(T)` ends like a call and is none: C# takes it for no statement.
        let call = call && !text.starts_with("typeof(");
        match call || matches!(inner, Expr::NewObject(_)) {
            true => text,
            false => format!("_ = {text}"),
        }
    }

    /// A simple statement without its semicolon.
    fn simple(&mut self, stmt: &Stmt) -> String {
        match stmt {
            Stmt::Assign { target, value } => match step_of(*target, value) {
                // ⚠ A step is of 32 bits: on a variable declared otherwise it stays the sum it is.
                Some(step) if !self.plain && self.is_int(*target) => {
                    format!("{}{step}", self.var(*target))
                }
                _ => format!("{} = {}", self.var(*target), self.taken(*target, value)),
            },
            Stmt::AssignMany { targets, values } => {
                let targets: Vec<String> = targets.iter().map(|v| self.var(*v)).collect();
                format!("({}) = ({})", targets.join(", "), self.list(values))
            }
            Stmt::Store {
                kind,
                addr,
                offset,
                value,
            } if self.plain => format!(
                "store_{}({}, 0x{offset:X}, {})",
                kind.name(),
                self.expr(addr, 0),
                self.expr(value, 0)
            ),
            Stmt::Store {
                kind,
                addr,
                offset,
                value,
            } => {
                if let Some(text) = self.assigned_whole(*kind, addr, *offset, value) {
                    return text;
                }
                let narrow = match kind {
                    StoreKind::U8 => Some(Scalar::U8),
                    StoreKind::U16 => Some(Scalar::U16),
                    StoreKind::I32 => Some(Scalar::I32),
                    StoreKind::U64 | StoreKind::Ref => None,
                };
                let wide = Some(kind.bytes());
                let (place, _) = self.place_of(addr, *offset, narrow.is_some(), wide);
                if self.needs_bytes_helper(addr, &place, true) {
                    let rhs = self.store_rhs_target(*kind, value, StoreTarget::Plain);
                    return format!(
                        "store_bytes({}, 0x{offset:X}, {}, {rhs})",
                        self.expr(addr, 0),
                        kind.bytes()
                    );
                }
                // A field the text names says the reading a cast would.
                if let Some(text) = narrow
                    .and_then(|to| self.store_implied(to, addr, *offset, value))
                    .filter(|text| !self.load_needs_bytes(value, text))
                {
                    return format!("{place} = {text}");
                }
                if self.implies()
                    && self.options.on(Pass::Fields)
                    && matches!(kind, StoreKind::U8 | StoreKind::U16)
                {
                    let declared = self
                        .field_owner_of(addr, *offset)
                        .and_then(|owner| self.project.field(owner, *offset))
                        .filter(|field| field.bytes == kind.bytes());
                    if let Some(field) = declared {
                        if let Some(text) = narrow_const_for_kind(&field.kind, kind.bytes(), value)
                        {
                            return format!("{place} = {text}");
                        }
                    }
                }
                let target = if *kind == StoreKind::I32 {
                    self.store_target_32(addr, *offset)
                } else {
                    StoreTarget::Plain
                };
                let rhs = self.store_rhs_target(*kind, value, target);
                let rhs = if self.sharp && matches!(kind, StoreKind::Ref | StoreKind::U64) {
                    let field = self
                        .options
                        .on(Pass::Fields)
                        .then(|| self.field_owner_of(addr, *offset))
                        .flatten()
                        .and_then(|owner| self.project.field(owner, *offset))
                        .filter(|field| field.bytes == 8);
                    let target_ty = field.map(|field| self.kind_text(&field.kind));
                    self.coerce_value(
                        value,
                        field.map(|field| &field.kind),
                        target_ty.as_deref().unwrap_or("Cell"),
                        rhs,
                    )
                } else {
                    rhs
                };
                let place = match kind {
                    StoreKind::Ref | StoreKind::U64 => self.through_typed(place, value),
                    _ => place,
                };
                format!("{place} = {rhs}")
            }
            // Whole cells of a value as wide as the store are the field assigned.
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                value,
            } if !self.plain
                && bytes.is_multiple_of(8)
                && cells_of(value, self.head) == Some(bytes / 8) =>
            {
                let (place, _) = self.place_of(addr, *offset, true, Some(*bytes));
                if self.needs_bytes_helper(addr, &place, true) {
                    return format!(
                        "store_bytes({}, 0x{offset:X}, {bytes}, {})",
                        self.expr(addr, 0),
                        self.expr(value, 0)
                    );
                }
                let place = self.through_typed(place, value);
                // C# types a bare `default` from the place it is assigned to.
                let value = match bits(value) {
                    Expr::ZeroSlots(_) => "default".to_owned(),
                    _ => self.value(value),
                };
                format!("{place} = {value}")
            }
            Stmt::StoreBytes {
                addr,
                offset,
                bytes,
                value,
            } => format!(
                "store_bytes({}, 0x{offset:X}, {bytes}, {})",
                self.expr(addr, 0),
                self.expr(value, 0)
            ),
            Stmt::StoreF32Slots {
                addr,
                offset,
                value,
            } => format!(
                "store_f32_slots({}, 0x{offset:X}, {})",
                self.expr(addr, 0),
                self.expr(value, 0)
            ),
            // ⚠ In true C# only: the readable form is read back, where a clear is no assignment.
            Stmt::ZeroBytes { addr, bytes } => match self.whole_clear(stmt) {
                Some(var) => format!("{} = default", self.var(var)),
                None => format!("zero_bytes({}, {bytes})", self.expr(addr, 0)),
            },
            Stmt::StepI32 { addr, offset, down } if self.plain => {
                let helper = if *down {
                    "decrement_i32"
                } else {
                    "increment_i32"
                };
                format!("{helper}({}, 0x{offset:X})", self.expr(addr, 0))
            }
            Stmt::StepI32 { addr, offset, down } => {
                let step = if *down { "--" } else { "++" };
                let (place, binds) = self.place_of(addr, *offset, true, Some(4));
                if self.needs_bytes_helper(addr, &place, true) {
                    let at = self.expr(addr, 0);
                    let op = if *down { "-" } else { "+" };
                    return format!(
                        "store_bytes({at}, 0x{offset:X}, 4, (int)load_bytes({at}, 0x{offset:X}, 4) {op} 1)"
                    );
                }
                format!("{}{step}", wrap(place, binds, POSTFIX))
            }
            Stmt::Eval(e) => {
                let assigned = match self.plain {
                    true => None,
                    false => self.assignment(e).or_else(|| self.property_set(e)),
                };
                match assigned {
                    Some(text) => text,
                    None if self.sharp => self.evaluated(e),
                    None => self.expr(e, 0),
                }
            }
        }
    }

    /// `value` as `target` takes it: a load of as many cells as the variable holds needs no word on its width.
    fn taken(&mut self, target: Var, value: &Expr) -> String {
        match value {
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } if !self.plain
                && bytes.is_multiple_of(8)
                && flat_cells(&Expr::Var(target), self.head) == Some(bytes / 8) =>
            {
                let (place, _) = self.place_of(addr, *offset, false, Some(*bytes));
                if self.needs_bytes_helper(addr, &place, false) {
                    format!("load_bytes({}, 0x{offset:X}, {bytes})", self.expr(addr, 0))
                } else {
                    place
                }
            }
            Expr::ZeroSlots(cells)
                if !self.plain && flat_cells(&Expr::Var(target), self.head) == Some(*cells) =>
            {
                "default".to_owned()
            }
            _ => {
                if let Some(member) = self.member_taken(target, value) {
                    return member;
                }
                // A variable of 32 bits holds a constant's bits whatever sign widened them.
                let kind = match target {
                    Var::Global {
                        program,
                        offset,
                        statics,
                    } if self.sharp => {
                        let info = self.project.programs.get(&program);
                        let listed = info.and_then(|info| match statics {
                            true => info.statics.get(&offset),
                            false => info.globals.get(&offset),
                        });
                        let cell = self.project.cell(program, offset, statics);
                        let held = cell.and_then(crate::emit::held);
                        listed.or(held).cloned()
                    }
                    _ => self.head.vars.get(&target).map(|info| info.kind.clone()),
                };
                if let Some(text) = self
                    .assigned_implied(kind.as_ref(), value)
                    .filter(|text| !self.load_needs_bytes(value, text))
                {
                    return text;
                }
                let signed_i32 = self.sharp && kind.as_ref() == Some(&Kind::I32);
                let unsigned_u32 =
                    self.sharp && matches!(kind.as_ref(), Some(Kind::U32 | Kind::Hash));
                let narrow = match kind.as_ref().is_some_and(spell::narrow_kind) {
                    true => self.narrow_for(value, true, signed_i32),
                    false => None,
                };
                let text = match narrow {
                    Some(text) => text,
                    None if signed_i32 && self.prints_u32(value) => {
                        self.cast(Scalar::I32, bits(value)).0
                    }
                    None if unsigned_u32 && self.prints_i32(value) => {
                        self.cast(Scalar::U32, bits(value)).0
                    }
                    None => self.value(value),
                };
                let text = match signed_i32 {
                    true => spell::unchecked_int(text),
                    false => text,
                };
                if self.sharp {
                    let target_ty = match target {
                        Var::Global { .. } => match &kind {
                            Some(k) if is_one_cell_kind(k) => Some(self.kind_text(k)),
                            None => Some("Cell".to_owned()),
                            _ => None,
                        },
                        _ => (flat_cells(&Expr::Var(target), self.head) == Some(1)
                            && !self.handles.contains_key(&target))
                        .then(|| self.declared_type(target)),
                    };
                    if let Some(target_ty) = target_ty {
                        return self.coerce_value(value, kind.as_ref(), &target_ty, text);
                    }
                }
                text
            }
        }
    }

    /// For each argument of a call, whether what takes it takes 32 bits: `Some(true)` where the project's signature says so, `Some(false)` for a native, whose handler reads each cell as its own type.
    fn slots(&self, callee: &Callee, args: &[Expr]) -> Vec<Option<bool>> {
        let key = match callee {
            Callee::Native { .. } => return vec![Some(false); args.len()],
            Callee::Local { at, .. } => FunctionKey::new(self.head.program, *at),
            Callee::Import { program, at, .. } => FunctionKey::new(*program, *at),
            // What every function the slot may reach takes, the receiver first.
            Callee::Virtual { ty, slot, .. } => {
                let params = TypeKey::of_name(ty)
                    .and_then(|owner| self.project.slot_parameters(owner, *slot));
                return self.answered(args, params.unwrap_or_default());
            }
            _ => return Vec::new(),
        };
        let Some(signature) = self.project.signatures.get(&key) else {
            return Vec::new();
        };
        self.answered(args, &signature.params)
    }

    /// For each argument, whether the parameter it answers takes 32 bits and no more, up to the first argument that fills other cells than its parameter takes.
    fn answered(&self, args: &[Expr], params: &[Param]) -> Vec<Option<bool>> {
        // ⚠ An argument answers a parameter only while every one before it filled its own cells.
        let mut slots = Vec::with_capacity(args.len());
        for (arg, param) in args.iter().zip(params) {
            if cells_of(arg, self.head) != Some(param.cells) {
                break;
            }
            slots.push(spell::narrow_kind(&param.kind).then_some(true));
        }
        slots
    }

    /// The arguments of a call from the one at `from` on, each as what takes it is given it: a constant alone where 32 bits are taken stands without its cast.
    fn arguments(&mut self, callee: &Callee, args: &[Expr], from: usize) -> String {
        let passed = args.get(from..).unwrap_or_default();
        if !self.sharp {
            return self.list(passed);
        }
        let slots = self.slots(callee, args);
        let takers = self.taken_kinds(callee, args);
        let mut items = Vec::with_capacity(passed.len());
        for (n, arg) in args.iter().enumerate().skip(from) {
            // `TryGetValue(k, out v)`: printer-only `out` keeps `v = 0` intact for the oracle and reads back identically.
            if self.options.on(Pass::RefOut)
                && self.options.on(Pass::Accessors)
                && args.len() == 3
                && n == 2
                && self.called(callee) == "TryGetValue"
            {
                let out_var = match arg {
                    Expr::Sugar {
                        kind: ExprSugar::Ref,
                        e,
                    } => match &**e {
                        Expr::AddrOf { var, cell: 0 } => Some(*var),
                        _ => None,
                    },
                    Expr::AddrOf { var, cell: 0 } => Some(*var),
                    _ => None,
                };
                if let Some(var) = out_var {
                    items.push(format!("out {}", self.var(var)));
                    continue;
                }
            }
            // Script callees never declare `ref`/`out` parameters, so keep `ref`/`out` for natives alone.
            let arg = match arg {
                Expr::Sugar {
                    kind: ExprSugar::Ref | ExprSugar::Out,
                    e,
                } if !matches!(callee, Callee::Native { .. })
                    && matches!(&**e, Expr::AddrOf { cell: 0, .. }) =>
                {
                    &**e
                }
                _ => arg,
            };
            let taker = takers.get(n).and_then(Option::as_ref);
            // What the parameter is said first: a float it takes is no `int` without its cast.
            let given = taker.and_then(|kind| self.given(kind, arg));
            // A multi-cell zero passed to a parameter whose signature states those cells is `default`.
            let given = given.or_else(|| {
                let zero = matches!(bits(arg), Expr::ZeroSlots(cells) if *cells >= 2);
                (zero && self.options.on(Pass::Kinds) && taker.is_some())
                    .then(|| "default".to_owned())
            });
            let given = given.or_else(|| self.native_argument(callee, args, n));
            // An integer the parameter is says the reading a cast to it would.
            let given = given.or_else(|| {
                self.assigned_implied(taker, arg)
                    .filter(|text| !self.load_needs_bytes(arg, text))
            });
            let signed_i32 = taker == Some(&Kind::I32) || self.native_param_is_i32(callee, args, n);
            let unsigned_u32 = matches!(taker, Some(Kind::U32 | Kind::Hash))
                || self.native_param_is_u32(callee, args, n);
            let needs_bool_cast = taker == Some(&Kind::Bool)
                && given.is_none()
                && !matches!(bits(arg), Expr::Binary { op, .. } if op.is_comparison())
                && !self.prints_bool(bits(arg))
                && matches!(
                    self.kind_of(bits(arg)),
                    Kind::I8
                        | Kind::U8
                        | Kind::I16
                        | Kind::U16
                        | Kind::I32
                        | Kind::U32
                        | Kind::I64
                        | Kind::U64
                        | Kind::Hash
                );
            let narrow = match (&given, slots.get(n)) {
                (None, Some(Some(exact))) if !needs_bool_cast => {
                    self.narrow_for(arg, *exact, signed_i32)
                }
                _ => None,
            };
            let was_given = given.is_some();
            let item = match given.or(narrow) {
                Some(item) => item,
                None if needs_bool_cast => {
                    let (operand, binds) = self.spelled(bits(arg));
                    format!("(bool)(Cell){}", cast_wrap("Cell", operand, binds))
                }
                None if signed_i32 && self.prints_u32(arg) => self.cast(Scalar::I32, bits(arg)).0,
                None if unsigned_u32 && self.prints_i32(arg) => self.cast(Scalar::U32, bits(arg)).0,
                None => self.value(arg),
            };
            let item = match signed_i32 {
                true => spell::unchecked_int(item),
                false => item,
            };
            let item = if !was_given
                && !needs_bool_cast
                && !matches!(
                    arg,
                    Expr::Sugar {
                        kind: ExprSugar::Ref | ExprSugar::Out,
                        ..
                    }
                ) {
                match taker {
                    Some(k) if is_one_cell_kind(k) && *k != Kind::Pointer => {
                        let target_ty = self.kind_text(k);
                        self.coerce_value(arg, Some(k), &target_ty, item)
                    }
                    _ => item,
                }
            } else {
                item
            };
            items.push(item);
        }
        items.join(", ")
    }

    /// Whether argument `n` of a listed native call answers a parameter typed `int` (`Kind::I32`).
    fn native_param_is_i32(&self, callee: &Callee, args: &[Expr], n: usize) -> bool {
        self.native_param_matches(callee, args, n, |kind| *kind == Kind::I32)
    }

    /// Whether argument `n` of a listed native call answers a parameter typed `uint` (`Kind::U32 | Kind::Hash`).
    fn native_param_is_u32(&self, callee: &Callee, args: &[Expr], n: usize) -> bool {
        self.native_param_matches(callee, args, n, |kind| {
            matches!(kind, Kind::U32 | Kind::Hash)
        })
    }

    /// Whether argument `n` of a listed native call answers a 1-cell parameter whose kind satisfies `pred`.
    fn native_param_matches(
        &self,
        callee: &Callee,
        args: &[Expr],
        n: usize,
        pred: impl FnOnce(&Kind) -> bool,
    ) -> bool {
        if !self.options.on(Pass::NativeTypes) {
            return false;
        }
        let Callee::Native { hash, .. } = callee else {
            return false;
        };
        let Some(params) = self
            .names
            .native_signature(*hash)
            .and_then(|sig| sig.params.as_ref())
        else {
            return false;
        };
        params.len() == args.len()
            && params
                .iter()
                .zip(args)
                .all(|(p, a)| cells_of(a, self.head) == Some(p.ty.cells))
            && params
                .get(n)
                .is_some_and(|p| p.ty.cells == 1 && pred(&p.ty.kind))
    }

    /// The proved single-cell return kind of this function, if its signature states one.
    fn yields_kind(&self) -> Option<&Kind> {
        let key = FunctionKey::new(self.head.program, self.head.at);
        let proved = self.project.signatures.get(&key)?;
        (self.head.returns == Returns::Cell && proved.returns == 1).then_some(&proved.result)
    }

    /// Whether the function is proved to hand back one value of 32 bits.
    fn yields_narrow(&self) -> bool {
        self.yields_kind().is_some_and(spell::narrow_kind)
    }

    /// A load of whole cells a function returns, as the place alone where its head is written as wide: the type of the head says how many cells, as a variable's does of an assignment.
    fn returned_whole(&mut self, value: &Expr) -> Option<String> {
        let Expr::LoadBytes {
            addr,
            offset,
            bytes,
        } = value
        else {
            return None;
        };
        let key = FunctionKey::new(self.head.program, self.head.at);
        let proved = self.project.signatures.get(&key);
        let cells = proved.map(|sig| sig.returns).filter(|cells| *cells >= 2);
        let headed = self.sharp && self.task.is_none() && self.head.returns == Returns::Cells;
        let whole = bytes.is_multiple_of(8) && cells == Some(bytes / 8);
        (headed && whole).then(|| {
            let (place, _) = self.place_of(addr, *offset, false, Some(*bytes));
            if self.needs_bytes_helper(addr, &place, false) {
                format!("load_bytes({}, 0x{offset:X}, {bytes})", self.expr(addr, 0))
            } else {
                place
            }
        })
    }

    /// Zero cells a function returns, as `default` where its head is written with as many cells as the project proves it returns, or in an `async Task<T>` method.
    fn returned_zero(&self, value: &Expr) -> Option<String> {
        let Expr::ZeroSlots(cells) = bits(value) else {
            return None;
        };
        if !(self.sharp && self.options.on(Pass::Kinds)) {
            return None;
        }
        if self
            .task
            .as_deref()
            .is_some_and(|task| task.starts_with("Task<"))
        {
            return Some("default".to_owned());
        }
        let key = FunctionKey::new(self.head.program, self.head.at);
        let proved = self.project.signatures.get(&key);
        let headed = self.task.is_none() && self.head.returns == Returns::Cells;
        let whole = *cells >= 2 && proved.is_some_and(|sig| sig.returns == *cells);
        (headed && whole).then(|| "default".to_owned())
    }

    /// One side of a type's own equality: zero cells are as many as the other side holds.
    fn side(&mut self, e: &Expr) -> String {
        match e {
            Expr::ZeroSlots(_) => "default".to_owned(),
            e => self.expr(e, 8),
        }
    }

    /// `e` where only its bits count: a value assigned, passed or returned.
    fn value(&mut self, e: &Expr) -> String {
        if let Some(float) = self.likely(e).filter(|_| !self.plain) {
            return float;
        }
        match self.plain {
            true => self.expr(e, 0),
            false => self.expr(bits(e), 0),
        }
    }

    fn list(&mut self, items: &[Expr]) -> String {
        let items: Vec<String> = items.iter().map(|e| self.value(e)).collect();
        items.join(", ")
    }

    fn var(&self, var: Var) -> String {
        if self.plain {
            return var.to_string();
        }
        // The two parameters a class gives a word of its own.
        if self.this == Some(var) {
            return self.bound.clone().unwrap_or_else(|| "this".to_owned());
        }
        if self.setter == Some(var) {
            return "value".to_owned();
        }
        if let Some(name) = self.head.vars.get(&var).and_then(|i| i.name.as_deref()) {
            return name.to_owned();
        }
        match var {
            Var::Global {
                program,
                offset,
                statics,
            } => {
                let space = if statics { "Static" } else { "Global" };
                // In true C# a program's globals are members of its class, as its functions are.
                let unnamed = match self.sharp {
                    true => format!("program_{program:08X}.{space}_{offset:X}"),
                    false => format!("{space}_{program:08X}_{offset:X}"),
                };
                self.member(program, format!("{space}_{offset:X}"), unnamed)
            }
            other => other.to_string(),
        }
    }

    /// What belongs to `program`: `own` in that program itself, under the program's name where the user named it, else `unnamed`.
    fn member(&self, program: u32, own: String, unnamed: String) -> String {
        match self.names.program(u64::from(program)) {
            _ if program == self.head.program => own,
            Some(name) => format!("{name}.{own}"),
            None => unnamed,
        }
    }

    /// The name a type prints under: the user's for a `type_` hash they named, else the listing's.
    fn type_name(&self, listed: &str) -> String {
        // An instance of a generic type a list names is that type and its arguments, as its class head is.
        let instance = TypeKey::of_name(listed).filter(|key| {
            let generic = self
                .project
                .types
                .get(key)
                .is_some_and(|facts| facts.generic.is_some());
            self.sharp && generic && self.names.listed_type(listed).is_none()
        });
        match instance {
            Some(key) => crate::project::types::display(self.project, self.names, key),
            None => type_name(listed, self.names, self.sharp),
        }
    }

    /// The type a variable is declared with where a type must stand: its kind where one is known.
    // ⚠ `var[]` and `var` are no types of C#: true C# says `Cells` and `Cell`, which the header explains.
    fn declared_type(&self, var: Var) -> String {
        if let Some(handle) = self.handles.get(&var) {
            return handle.clone();
        }
        let (cell, cells) = match self.sharp {
            true => ("Cell", "Cells"),
            false => ("var", "var[]"),
        };
        match self.head.vars.get(&var) {
            Some(info) if info.kind == Kind::Unknown && info.width == Width::Cells => {
                cells.to_owned()
            }
            Some(info) if self.sharp && self.in_async && info.kind == Kind::Pointer => {
                cell.to_owned()
            }
            Some(info) => self.kind_text(&info.kind),
            None => cell.to_owned(),
        }
    }

    /// The C#-like name of a kind, for a declaration.
    fn kind_text(&self, kind: &Kind) -> String {
        match kind {
            Kind::Object(name)
                if self.sharp
                    && matches!(
                        name.as_str(),
                        "System.Delegate" | "System.MulticastDelegate"
                    ) =>
            {
                "ScriptDelegate".to_owned()
            }
            Kind::Object(name) | Kind::Value { ty: name, .. } => self.type_name(name),
            Kind::Array(of) => format!("{}[]", self.kind_text(of)),
            _ => kind_text(kind, self.names, self.sharp),
        }
    }

    /// What `e` is, as far as its own shape and the kinds of its variables say.
    /// The kind of the field a whole-cell load of `owner`'s bytes reads, where the layouts prove it an eight-byte reference or pointer.
    fn reference_field(&self, owner: TypeKey, load: &Expr) -> Option<Kind> {
        let offset = match load {
            Expr::Load {
                ty: Scalar::U64,
                offset,
                ..
            }
            | Expr::LoadBytes {
                offset, bytes: 8, ..
            } => *offset,
            _ => return None,
        };
        let field = self.project.field(owner, offset)?;
        let held = reference(&field.kind) || field.kind == Kind::Pointer;
        (self.sharp && field.bytes == 8 && held).then(|| field.kind.clone())
    }

    /// The type that declares the field at `offset` reached through `addr` in true C# with `fields` on; `None` where no typed base is proved or where `offset == 0` is dereferenced as `*addr`.
    pub(super) fn field_owner_of(&self, addr: &Expr, offset: u32) -> Option<TypeKey> {
        let base = bits(addr);
        match base {
            Expr::AddrOf { var, cell: 0 } => {
                let info = self.head.vars.get(var)?;
                let Kind::Value { ty, .. } = &info.kind else {
                    return None;
                };
                if offset == 0 && flat_cells(&Expr::Var(*var), self.head) == Some(1) {
                    return None;
                }
                TypeKey::of_name(ty)
            }
            Expr::AddrOf { .. } => None,
            Expr::ByteOffset {
                addr: inner,
                offset: inner_off,
            } => {
                let Expr::Const(c) = &**inner_off else {
                    return None;
                };
                let off = u32::try_from(c.bits).ok()?;
                let parent = self.field_owner_of(inner, off)?;
                let field = self.project.field(parent, off)?;
                match &field.kind {
                    Kind::Value { ty, .. } => TypeKey::of_name(ty),
                    _ => None,
                }
            }
            _ => {
                let own = self.bound.is_none()
                    && matches!(base, Expr::Var(var) if self.this == Some(*var));
                if offset == 0 && !own {
                    return None;
                }
                match self.kind_of(base) {
                    Kind::Object(name) => TypeKey::of_name(&name),
                    _ => None,
                }
            }
        }
    }

    /// The reference or pointer kind of a plain 64-bit load through a typed base whose field layout proves it an eight-byte reference or pointer.
    fn load_reference_field(&self, addr: &Expr, offset: u32) -> Option<Kind> {
        let owner = self.field_owner_of(addr, offset)?;
        let field = self.project.field(owner, offset)?;
        let held = reference(&field.kind) || field.kind == Kind::Pointer;
        (field.bytes == 8 && held).then(|| field.kind.clone())
    }

    /// The 32-bit target signedness of a store through `addr` at `offset` when its declared field is 4-byte `int` or `uint`/`Hash`.
    fn store_target_32(&self, addr: &Expr, offset: u32) -> StoreTarget {
        if !(self.sharp && self.options.on(Pass::Fields)) {
            return StoreTarget::Plain;
        }
        let Some(field) = self
            .field_owner_of(addr, offset)
            .and_then(|owner| self.project.field(owner, offset))
            .filter(|field| field.bytes == 4)
        else {
            return StoreTarget::Plain;
        };
        match field.kind {
            Kind::I32 => StoreTarget::SignedI32,
            Kind::U32 | Kind::Hash => StoreTarget::UnsignedU32,
            _ => StoreTarget::Plain,
        }
    }

    fn kind_of(&self, e: &Expr) -> Kind {
        match e {
            Expr::Const(c) => c.kind.clone(),
            // A type's own `==` yields a truth, whatever its call is listed to.
            Expr::Sugar { .. } if self.equated(e).is_some() => Kind::Bool,
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: inner,
            } if self.truth_field(*owner, inner) => Kind::Bool,
            // A whole cell of a field the layouts prove a reference is that reference: its zero is `null`.
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: inner,
            } if self.reference_field(*owner, inner).is_some() => {
                self.reference_field(*owner, inner).unwrap_or(Kind::Unknown)
            }
            Expr::Sugar {
                kind: ExprSugar::NullConditional,
                e: inner,
            } => match &**inner {
                Expr::Select { then, .. } => self.kind_of(bits(then)),
                _ => Kind::Unknown,
            },
            Expr::Sugar {
                kind: ExprSugar::Coalesce,
                e: inner,
            } => match &**inner {
                Expr::Select { then, els, .. } => {
                    let k = self.kind_of(bits(then));
                    if k != Kind::Unknown {
                        k
                    } else {
                        self.kind_of(bits(els))
                    }
                }
                _ => Kind::Unknown,
            },
            Expr::Sugar { e: inner, .. } => self.kind_of(inner),
            // A global that the project states, or every access of which agrees, holds a reference or pointer.
            Expr::Var(
                var @ Var::Global {
                    program,
                    offset,
                    statics,
                },
            ) if self.sharp => {
                let info = self.project.programs.get(program);
                let stated = info.and_then(|info| match statics {
                    true => info.statics.get(offset),
                    false => info.globals.get(offset),
                });
                let cell = self.project.cell(*program, *offset, *statics);
                let seen = cell.filter(|cell| cell.bytes == 8).map(|cell| &cell.kind);
                let from_head = self.head.vars.get(var).map(|i| &i.kind);
                match stated.or(seen).or(from_head) {
                    Some(kind) if reference(kind) || *kind == Kind::Pointer => kind.clone(),
                    _ => Kind::Unknown,
                }
            }
            Expr::Var(var) => (self.head.vars.get(var)).map_or(Kind::Unknown, |i| i.kind.clone()),
            Expr::Load {
                ty: Scalar::U64,
                addr,
                offset,
            } if self.sharp && self.options.on(Pass::Fields) => self
                .load_reference_field(addr, *offset)
                .unwrap_or(Kind::U64),
            // The byte of a field the text names is the truth its class declares it.
            Expr::Load { ty, addr, offset } if self.truth_named(*ty, addr, *offset) => Kind::Bool,
            Expr::Cast { to, .. } | Expr::Load { ty: to, .. } => to.kind(),
            Expr::Truth(_) | Expr::Unary { op: UnOp::Not, .. } => Kind::Bool,
            Expr::Binary { op, .. } if op.is_logical() => Kind::Bool,
            Expr::Binary { at, .. } => at.clone(),
            Expr::Vector3(_) => Kind::Vector,
            Expr::Call { callee, args, .. } if self.boxed_equality(callee, args).is_some() => {
                Kind::Bool
            }
            // A native a list states the result of yields that kind to C#.
            Expr::Call {
                callee, returns, ..
            } if self.native_result(callee, *returns).is_some() => self
                .native_result(callee, *returns)
                .unwrap_or(Kind::Unknown),
            // A native every program only ever tests the result of for zero yields a truth to C#.
            Expr::Call { callee, .. } if self.tested_native(callee) => Kind::Bool,
            Expr::Call {
                callee: Callee::Intrinsic { name, .. },
                args,
                ..
            } if self.whole_equality(name, args).is_some() => Kind::Bool,
            Expr::Call {
                callee,
                args,
                returns,
            } => {
                let element = match callee {
                    Callee::Intrinsic { name, .. } if args.len() == 2 => {
                        (name.strip_prefix("array_get_")).and_then(Scalar::from_name)
                    }
                    _ => None,
                };
                match element {
                    Some(Scalar::U64) if self.sharp => match self.kind_of(bits(&args[0])) {
                        Kind::Array(of) if reference(&of) || *of == Kind::Pointer => *of,
                        _ => Kind::U64,
                    },
                    Some(ty) => ty.kind(),
                    None => {
                        let shaped = yielded_shape(self.names, callee, *returns);
                        if shaped != Kind::Unknown || !matches!(*returns, None | Some(1)) {
                            shaped
                        } else {
                            let from_project = match callee {
                                Callee::Local { at, .. } => self
                                    .project
                                    .signatures
                                    .get(&FunctionKey::new(self.head.program, *at))
                                    .filter(|sig| sig.returns == 1)
                                    .map(|sig| &sig.result),
                                Callee::Import { program, at, .. } => self
                                    .project
                                    .signatures
                                    .get(&FunctionKey::new(*program, *at))
                                    .filter(|sig| sig.returns == 1)
                                    .map(|sig| &sig.result),
                                Callee::Virtual { ty, slot, .. } => {
                                    TypeKey::of_name(ty).and_then(|ty| {
                                        self.project.slot_result(ty, *slot).or_else(|| {
                                            let function = self.project.slot(ty, *slot)?;
                                            self.project
                                                .signatures
                                                .get(&function)
                                                .filter(|sig| sig.returns == 1)
                                                .map(|sig| &sig.result)
                                        })
                                    })
                                }
                                _ => None,
                            };
                            match from_project {
                                Some(
                                    k @ (Kind::Object(_)
                                    | Kind::Value { .. }
                                    | Kind::Array(_)
                                    | Kind::String
                                    | Kind::Pointer),
                                ) => k.clone(),
                                _ => Kind::Unknown,
                            }
                        }
                    }
                }
            }
            // C# reads a field written for bytes taken out of a value as the number it is written as.
            Expr::ExtractBytes {
                value,
                offset,
                bytes,
            } => self.extracted_kind(value, *offset, *bytes),
            _ => Kind::Unknown,
        }
    }

    /// Whether `callee` with `argc` arguments is a known .NET bool-returning method (`TryGetValue`, `Contains`, `ContainsKey`, `Remove`, `MoveNext`, `Equals`).
    fn dotnet_bool_call(&self, callee: &Callee, argc: usize, returns: Option<u32>) -> bool {
        self.sharp
            && self.options.on(Pass::TruthOps)
            && self.options.on(Pass::Accessors)
            && matches!(returns, None | Some(1))
            && matches!(
                callee,
                Callee::Virtual { .. }
                    | Callee::Builtin { .. }
                    | Callee::Local { .. }
                    | Callee::Import { .. }
            )
            && matches!(
                (self.called(callee).as_str(), argc),
                ("MoveNext", 1)
                    | ("Contains" | "ContainsKey" | "Remove" | "Equals", 2)
                    | ("TryGetValue", 3)
            )
    }

    /// The inner call expression of `e` (preserving `Expr::Sugar` for method syntax) when `e` is a known .NET bool-returning call, optionally under integer widening casts.
    fn dotnet_bool_expr<'e>(&self, mut e: &'e Expr) -> Option<&'e Expr> {
        while let Expr::Cast { to, e: inner } = e {
            if !to.kind().is_integer() {
                return None;
            }
            e = inner;
        }
        let call = match e {
            Expr::Sugar {
                kind: ExprSugar::Method,
                e: inner,
            } => &**inner,
            other => other,
        };
        match call {
            Expr::Call {
                callee,
                args,
                returns,
            } if self.dotnet_bool_call(callee, args.len(), *returns) => Some(e),
            _ => None,
        }
    }

    /// Whether `e` (unwrapping `ExprSugar::Method` / `ExprSugar::Property`) is a project-typed call (`Callee::Local`, `Callee::Import`, or `Callee::Virtual`) whose declared C# return type is `bool`.
    fn project_bool_call(&self, e: &Expr) -> bool {
        if !self.sharp {
            return false;
        }
        let inner = match e {
            Expr::Sugar {
                kind: ExprSugar::Method | ExprSugar::Property,
                e: inner,
            } => &**inner,
            other => other,
        };
        let Expr::Call {
            callee, returns, ..
        } = inner
        else {
            return false;
        };
        if !matches!(*returns, None | Some(1)) {
            return false;
        }
        let result = match callee {
            Callee::Local { at, .. } => self
                .project
                .signatures
                .get(&FunctionKey::new(self.head.program, *at))
                .filter(|sig| sig.returns == 1)
                .map(|sig| &sig.result),
            Callee::Import { program, at, .. } => self
                .project
                .signatures
                .get(&FunctionKey::new(*program, *at))
                .filter(|sig| sig.returns == 1)
                .map(|sig| &sig.result),
            Callee::Virtual { ty, slot, .. } => TypeKey::of_name(ty).and_then(|ty| {
                self.project.slot_result(ty, *slot).or_else(|| {
                    let function = self.project.slot(ty, *slot)?;
                    self.project
                        .signatures
                        .get(&function)
                        .filter(|sig| sig.returns == 1)
                        .map(|sig| &sig.result)
                })
            }),
            _ => None,
        };
        result == Some(&Kind::Bool)
    }

    fn is_truth(&self, e: &Expr) -> bool {
        self.kind_of(e) == Kind::Bool
            || self.dotnet_bool_expr(e).is_some()
            || self.project_bool_call(e)
    }

    /// [`Self::is_truth`], or under `truth-ops` a bitwise operator of two truths, which C# writes as a `bool` of `bool`s.
    // ⚠ A comparison is 1 or 0, so `(a == 0 | b == 0) != 0` is `a == 0 | b == 0`: C# compares
    // no `bool` with an `int`.
    fn truthy(&self, e: &Expr) -> bool {
        let written = |e: &Expr| match unread(e) {
            Expr::Binary { op, .. } if op.is_comparison() => true,
            e => self.truthy(e),
        };
        match unread(e) {
            Expr::Binary {
                op: BinOp::And | BinOp::Or | BinOp::Xor,
                l,
                r,
                ..
            } if self.sharp && self.options.on(Pass::TruthOps) => written(l) && written(r),
            e => self.is_truth(e),
        }
    }

    /// Whether `load` reads the one byte of a field of `owner` the project proves a `bool`, as the byte it is.
    fn truth_field(&self, owner: TypeKey, load: &Expr) -> bool {
        let Expr::Load {
            ty: Scalar::U8,
            offset,
            ..
        } = load
        else {
            return false;
        };
        let field = self.project.field(owner, *offset);
        field.is_some_and(|field| field.kind == Kind::Bool && field.bytes == 1)
    }

    /// Whether a read of `ty` at `offset` from `addr` reads the byte of a field the text names that its class declares a `bool`.
    fn truth_named(&self, ty: Scalar, addr: &Expr, offset: u32) -> bool {
        let field = self.named_field(addr, offset, 1);
        ty == Scalar::U8 && field.is_some_and(|field| field.kind == Kind::Bool)
    }

    /// `e` as the condition of an `if` or a loop, in parentheses where it binds less tightly than `min`.
    fn cond(&mut self, e: &Expr, min: u8) -> String {
        if self.plain {
            return self.expr(e, min);
        }
        let (text, binds) = self.truth(e, false, true);
        wrap(text, binds, min)
    }

    /// The text of `e`, in parentheses where it binds less tightly than `min`.
    fn expr(&mut self, e: &Expr, min: u8) -> String {
        if self.plain {
            return self.plain_expr(e, min);
        }
        let (text, binds) = self.spelled(e);
        wrap(text, binds, min)
    }

    /// The readable text of `e` and the strength it binds at.
    fn spelled(&mut self, e: &Expr) -> (String, u8) {
        let text = match e {
            Expr::Const(c) => return self.constant(c),
            Expr::Sugar { kind, e: inner } => return self.sugared(*kind, inner),
            Expr::Var(var) => self.var(*var),
            Expr::GuidEmpty => "Guid.Empty".to_owned(),
            Expr::Cell { base, index } => format!("{}[{index}]", self.expr(base, POSTFIX)),
            // ⚠ A group in braces is no expression of C#: true C# writes a tuple, and one
            // cell gathered alone is that cell.
            Expr::Cells(items) if self.sharp => match items.as_slice() {
                [one] => return self.spelled(bits(one)),
                _ => format!("({})", self.list(items)),
            },
            Expr::Cells(items) => format!("{{ {} }}", self.list(items)),
            Expr::Cast { to, e } => return self.cast(*to, e),
            Expr::Truth(inner) => return self.truth(inner, false, false),
            Expr::Unary {
                op: UnOp::Not,
                e: inner,
            } => return self.truth(inner, true, false),
            Expr::Unary { op, e } => {
                return (format!("{}{}", op.symbol(), self.expr(e, POSTFIX)), UNARY)
            }
            Expr::Binary { op, .. } if op.is_logical() => return self.truth(e, false, false),
            Expr::Binary { op, at, l, r } => return self.binary(*op, at, l, r),
            Expr::Select { cond, then, els } => {
                let arm = |this: &mut Self, chosen: &Expr, other: &Expr| {
                    if this.sharp && this.options.on(Pass::Kinds) {
                        if let Expr::ZeroSlots(cells) = bits(chosen) {
                            let typed = *cells >= 2
                                && !matches!(bits(other), Expr::ZeroSlots(_))
                                && cells_of(other, this.head) == Some(*cells);
                            if typed {
                                return "default".to_owned();
                            }
                        }
                    }
                    this.expr(bits(chosen), 2)
                };
                let cond_text = self.cond(cond, 2);
                let then_text = arm(self, then, els);
                let els_text = arm(self, els, then);
                return (format!("{cond_text} ? {then_text} : {els_text}"), 1);
            }
            Expr::Call { callee, args, .. } => return self.readable_call(callee, args),
            Expr::Load { ty, addr, offset } => {
                let (place, binds) = self.place_of(addr, *offset, false, Some(ty.bytes()));
                if self.needs_bytes_helper(addr, &place, false) {
                    let loaded = format!(
                        "load_bytes({}, 0x{offset:X}, {})",
                        self.expr(addr, 0),
                        ty.bytes()
                    );
                    return self.read_as(*ty, loaded, POSTFIX);
                }
                let declared = self.reads_as_declared(*ty, addr, *offset);
                if declared || self.truth_named(*ty, addr, *offset) {
                    return (place, binds);
                }
                return self.read_as(*ty, place, binds);
            }
            // Whole cells are a field as wide as the cast says, as `(int)p->f_10` is four bytes.
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } if bytes.is_multiple_of(8) => {
                let (place, binds) = self.place_of(addr, *offset, false, Some(*bytes));
                let (place, binds) = if self.needs_bytes_helper(addr, &place, false) {
                    (
                        format!("load_bytes({}, 0x{offset:X}, {bytes})", self.expr(addr, 0)),
                        POSTFIX,
                    )
                } else {
                    (place, binds)
                };
                let cells = self.kind_text(&Kind::Aggregate(bytes / 8));
                let text = format!("({cells}){}", cast_wrap(&cells, place, binds));
                return (text, UNARY);
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } => format!("load_bytes({}, 0x{offset:X}, {bytes})", self.expr(addr, 0)),
            // Bytes taken out of a value are its field, read as the unsigned number they make up.
            Expr::ExtractBytes {
                value,
                offset,
                bytes,
            } => {
                if let Some(field) = self.extracted(value, *offset, *bytes) {
                    return field;
                }
                format!("extract_bytes({}, {offset}, {bytes})", self.expr(value, 0))
            }
            Expr::ByteOffset { addr, offset } => match &**offset {
                Expr::Const(c) if c.bits == 0 => return self.spelled(addr),
                Expr::Const(c) if c.bits <= u64::from(u32::MAX) => {
                    if self.sharp && self.in_async {
                        return (
                            format!(
                                "byte_offset_cell({}, {})",
                                self.expr(addr, 0),
                                self.expr(offset, 0)
                            ),
                            POSTFIX,
                        );
                    }
                    let (place, _) = self.place(addr, c.bits as u32, false);
                    if self.sharp && place.contains("->") && self.non_pointer_byte_offset_base(addr)
                    {
                        return (
                            format!(
                                "byte_offset({}, {})",
                                self.expr(addr, 0),
                                self.expr(offset, 0)
                            ),
                            POSTFIX,
                        );
                    }
                    if self.sharp
                        && self.options.on(Pass::Fields)
                        && self.unfixed_field(addr, &place)
                    {
                        return (format!("addr(ref {place})"), POSTFIX);
                    }
                    return (format!("&{place}"), UNARY);
                }
                _ if self.sharp && self.in_async => format!(
                    "byte_offset_cell({}, {})",
                    self.expr(addr, 0),
                    self.expr(offset, 0)
                ),
                _ => format!(
                    "byte_offset({}, {})",
                    self.expr(addr, 0),
                    self.expr(offset, 0)
                ),
            },
            Expr::AddrOf { var, cell: 0 }
                if self.sharp
                    && (self.in_async
                        || matches!(var, Var::Global { .. })
                        || self.is_captured(*var)
                        || reference(&self.kind_of(&Expr::Var(*var)))) =>
            {
                return (format!("addr(ref {})", self.var(*var)), POSTFIX);
            }
            Expr::AddrOf { var, cell: 0 } => return (format!("&{}", self.var(*var)), UNARY),
            Expr::AddrOf { var, cell } => {
                return (format!("&{}[{cell}]", self.var(*var)), UNARY);
            }
            // Zero cells, and how many: a bare `default` stands only where what takes it says.
            Expr::ZeroSlots(cells) => {
                format!("default({})", self.kind_text(&Kind::Aggregate(*cells)))
            }
            Expr::Vector3(parts) => format!("new Vector3({})", self.list(&parts[..])),
            Expr::NewObject(ty) => format!("new {}()", self.type_name(&ty.name)),
            Expr::NewArray { ty, len, .. } => {
                let len = self
                    .implied(Scalar::I32, len, false)
                    .filter(|text| !self.load_needs_bytes(len, text))
                    .unwrap_or_else(|| self.value(len));
                format!("new {}[{len}]", self.type_name(&ty.name))
            }
            Expr::FunctionRef { program, at } => {
                return (format!("&{}", self.function_ref(*program, *at)), UNARY);
            }
            Expr::BuiltinFunctionRef { ty, method } => format!("BuiltinFunction({ty}, {method})"),
            Expr::VirtualFunctionRef { receiver, ty, slot } => format!(
                "VirtualFunction({}, {}, {slot})",
                self.value(receiver),
                self.type_name(&ty.name)
            ),
            Expr::StringConstant { program, offset } => {
                // The text itself where the project read the program's strings, in true C# alone.
                let read = self.project.programs.get(program).filter(|_| self.sharp);
                match read.and_then(|info| info.strings.get(offset)) {
                    Some(text) => spell::string(text),
                    None => self.member(
                        *program,
                        format!("String_{offset:X}"),
                        format!("String_{program:08X}_{offset:X}"),
                    ),
                }
            }
            Expr::BuiltinGlobal(n) => format!("BuiltinGlobal({n})"),
        };
        (text, POSTFIX)
    }

    /// `as_T(e)`: `e` itself where it already is a `T`, the constant it reads for a constant, else a C# cast.
    fn cast(&mut self, to: Scalar, e: &Expr) -> (String, u8) {
        // A reading of no fewer bits under this one changes nothing this one sees.
        let mut inner = e;
        while let Expr::Cast { to: under, e } = inner {
            if under.bytes() < to.bytes() {
                break;
            }
            inner = &**e;
        }
        if let Expr::Const(c) = inner {
            return self.constant(&reread(to, c));
        }
        if to == Scalar::F32 {
            if let Some(component) = self.vector_component(inner) {
                return component;
            }
        }
        // A narrower integer under this one that C# widens to it unasked is the value alone.
        if self.implies() && to.kind().is_integer() {
            let under = match inner {
                Expr::Cast { to: under, .. } if under.kind().is_integer() => Some(*under),
                _ if matches!(to, Scalar::I32 | Scalar::U32) => match self.kind_of(inner) {
                    Kind::I8 => Some(Scalar::I8),
                    Kind::U8 => Some(Scalar::U8),
                    Kind::I16 => Some(Scalar::I16),
                    Kind::U16 => Some(Scalar::U16),
                    _ => None,
                },
                _ => None,
            };
            if let Some(under) = under {
                if under.bytes() < to.bytes() && csharp::widens(under, to) {
                    return self.spelled(inner);
                }
            }
        }
        // A field read as an integer of its own width says that width by the cast alone.
        if let Expr::ExtractBytes {
            value,
            offset,
            bytes,
        } = inner
        {
            let own = to.kind().is_integer() && to.bytes() == *bytes && *bytes < 8;
            let place = match own {
                true => self.extracted_place(value, *offset, *bytes),
                false => None,
            };
            if let Some(place) = place {
                return (format!("({}){place}", to.keyword()), UNARY);
            }
        }
        let kind = self.kind_of(inner);
        // Zero or one is zero or one under any integer reading, and a hash is its 32 bits.
        // ⚠ In true C# a `bool` cannot be used or cast as an integer, and a `Hash` is `uint`,
        // so `(int)h` stays while `(uint)h` says nothing.
        let says_nothing = kind == to.kind()
            || (!self.sharp && kind == Kind::Bool && !to.kind().is_float())
            || (kind == Kind::Hash && (to == Scalar::U32 || (!self.sharp && to == Scalar::I32)));
        // ⚠ Between a float and an integer a C# cast converts, and this reads the same bits: it
        // keeps the listing's own name. In true C# so does a float read of a cell of no known
        // kind, so that a cast to a float there is always a conversion.
        let whole = kind.is_integer() || matches!(kind, Kind::Bool | Kind::Hash);
        let reread = match self.sharp {
            true => to.kind().is_float() || kind.is_float(),
            false => (to.kind().is_float() && whole) || (!to.kind().is_float() && kind.is_float()),
        };
        if self.sharp && !says_nothing && kind == Kind::Bool && !to.kind().is_float() {
            let text = self.expr(inner, 0);
            return match to {
                Scalar::I32 | Scalar::U32 | Scalar::I64 => {
                    (format!("as_{}({text})", to.name()), POSTFIX)
                }
                Scalar::U64 => (format!("(ulong)as_i64({text})"), UNARY),
                _ => (format!("({})as_i32({text})", to.keyword()), UNARY),
            };
        }
        match (says_nothing, reread) {
            (true, _) => self.spelled(inner),
            (false, true) => (
                format!("as_{}({})", to.name(), self.expr(inner, 0)),
                POSTFIX,
            ),
            (false, false) => (
                format!("({}){}", to.keyword(), self.expr(inner, UNARY)),
                UNARY,
            ),
        }
    }

    /// The truth of `e`, of its negation when `not`; `cond` says the text stands where only a truth can.
    // ⚠ Outside a condition a cell of no known kind is spelled `x != 0`: the value is the truth
    // of the cell and not the cell.
    fn truth(&mut self, e: &Expr, not: bool, cond: bool) -> (String, u8) {
        let (mut e, mut not) = (e, not);
        loop {
            match e {
                Expr::Truth(inner) => e = &**inner,
                Expr::Unary {
                    op: UnOp::Not,
                    e: inner,
                } => {
                    e = &**inner;
                    not = !not;
                }
                Expr::Cast { .. } if self.is_truth(unread(e)) => e = unread(e),
                Expr::Binary {
                    op: op @ (BinOp::Eq | BinOp::Ne),
                    l,
                    r,
                    ..
                } if is_zero(r) && self.dotnet_bool_expr(l).is_some() => {
                    not ^= *op == BinOp::Eq;
                    if let Some(call) = self.dotnet_bool_expr(l) {
                        e = call;
                    }
                }
                Expr::Binary {
                    op: op @ (BinOp::Eq | BinOp::Ne),
                    l,
                    r,
                    ..
                } if is_zero(r) && self.truthy(unread(l)) => {
                    not ^= *op == BinOp::Eq;
                    e = unread(l);
                }
                _ => break,
            }
        }
        match e {
            Expr::Const(c) => (((c.bits != 0) != not).to_string(), POSTFIX),
            Expr::Binary { op, at, l, r } if op.is_comparison() => {
                // ⚠ Not for floats: `!(a < b)` holds for a NaN and `a >= b` does not.
                let flips = matches!(op, BinOp::Eq | BinOp::Ne) || at.is_integer();
                match (not, flips) {
                    (false, _) => self.binary(*op, at, l, r),
                    (true, true) => self.binary(flipped(*op), at, l, r),
                    (true, false) => (format!("!({})", self.binary(*op, at, l, r).0), UNARY),
                }
            }
            Expr::Binary { op, at, l, r } if op.is_logical() => match not {
                false => self.binary(*op, at, l, r),
                true => (format!("!({})", self.binary(*op, at, l, r).0), UNARY),
            },
            // The negation of a type's own equality is its inequality.
            _ if not && self.equated(e).is_some() => match self.equated(e) {
                Some((equal, l, r)) => {
                    let op = if equal { "!=" } else { "==" };
                    (format!("{} {op} {}", self.side(l), self.side(r)), 7)
                }
                None => self.spelled(e),
            },
            // ⚠ A reference is no truth to C#: one that is set is one that is not `null`.
            _ if self.sharp && self.reference(bits(e)) => {
                let test = if not { "==" } else { "!=" };
                (format!("{} {test} null", self.expr(bits(e), 8)), 7)
            }
            _ => match (not, cond || self.truthy(e)) {
                (false, true) => self.spelled(e),
                (true, true) => (format!("!{}", self.expr(e, POSTFIX)), UNARY),
                // ⚠ Under `tests` a bare `!= 0` of a call's result is the test of its low 32 bits.
                (false, false) if self.unproved_result(e) => {
                    (format!("{} != 0L", self.expr(e, 8)), 7)
                }
                (true, false) if self.unproved_result(e) => {
                    (format!("{} == 0L", self.expr(e, 8)), 7)
                }
                (false, false) => (format!("{} != 0", self.expr(e, 8)), 7),
                (true, false) => (format!("{} == 0", self.expr(e, 8)), 7),
            },
        }
    }

    fn binary(&mut self, op: BinOp, at: &Kind, l: &Expr, r: &Expr) -> (String, u8) {
        if let Some(written) = self.enum_binary(op, at, l, r) {
            return written;
        }
        // A test against zero needs no wider reading of a value whose own form holds it narrower.
        let tested = self.sharp && matches!(op, BinOp::Eq | BinOp::Ne) && !at.is_float();
        let l = match tested && is_zero(r) {
            true => zero_read(l),
            false => l,
        };
        // Any reading of a field of an integer as wide as it is zero where the field is.
        let retyped = match tested && is_zero(r) {
            true => self.zero_retyped(l),
            false => None,
        };
        let l = retyped.as_ref().unwrap_or(l);
        if tested && is_zero(r) {
            if let Some(call) = self.dotnet_bool_expr(l) {
                return match op {
                    BinOp::Eq => (format!("!{}", self.expr(call, POSTFIX)), UNARY),
                    _ => (self.expr(call, POSTFIX), POSTFIX),
                };
            }
            let inner = unread(l);
            if self.truthy(inner) {
                return self.truth(inner, op == BinOp::Eq, false);
            }
        }
        let typed = match self.sharp {
            true => self.typed(op, at, l, r),
            false => None,
        };
        if let Some(typed) = typed {
            return typed;
        }
        if let Some(stated) = self.stated_truth(op, at, l, r) {
            return stated;
        }
        if let Some(tested) = self.result_tested(op, at, l, r) {
            return tested;
        }
        let p = op.precedence();
        let truth_op = self.sharp
            && self.options.on(Pass::TruthOps)
            && matches!(op, BinOp::And | BinOp::Or | BinOp::Xor)
            && {
                let is_bool = |e: &Expr| match unread(e) {
                    Expr::Binary { op, .. } if op.is_comparison() => true,
                    e => self.truthy(e),
                };
                is_bool(l) && is_bool(r)
            };
        if truth_op {
            let left = self.expr(unread(l), p);
            let right = self.expr(unread(r), p + 1);
            return (format!("{left} {} {right}", op.symbol()), p);
        }
        let whole = matches!(at, Kind::I64 | Kind::U64 | Kind::Unknown);
        let unsigned_complement = |this: &Self, e: &Expr, other: &Expr| -> Option<String> {
            if !(this.sharp
                && this.options.on(Pass::UnsignedComplement)
                && matches!(op, BinOp::And | BinOp::Or | BinOp::Xor))
            {
                return None;
            }
            let suffix = match (this.kind_of(bits(other)), at, whole) {
                (Kind::U32 | Kind::Hash, _, _) => "U",
                (Kind::U64, _, true) => "UL",
                (Kind::Unknown, Kind::U32, _) => "U",
                (Kind::Unknown, Kind::U64, true) => "UL",
                _ => return None,
            };
            match bits(e) {
                Expr::Unary {
                    op: UnOp::BitNot,
                    e: inner,
                } => match &**inner {
                    Expr::Const(c) if c.kind.is_integer() => unsigned_complement_literal(c, suffix),
                    _ => None,
                },
                _ => None,
            }
        };
        let bool_coerced = |this: &mut Self, side: &Expr, other: &Expr| -> Option<String> {
            if !this.sharp {
                return None;
            }
            let ordering = matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
            let bitwise = matches!(op, BinOp::And | BinOp::Or | BinOp::Xor);
            if !(ordering || bitwise) {
                return None;
            }
            let printed = if bitwise && whole { bits(side) } else { side };
            if !this.prints_bool(printed) {
                return None;
            }
            let other_printed = if bitwise && whole { bits(other) } else { other };
            let other_kind = this.kind_of(other_printed);
            let non_bool_int = other_kind.is_integer() || other_kind == Kind::Hash;
            if bitwise && !non_bool_int {
                return None;
            }
            let helper = match other_kind {
                Kind::U64 => "as_u64",
                _ => "as_i32",
            };
            Some(format!("{helper}({})", this.expr(printed, 0)))
        };
        // In true C#, bitwise `&`/`|`/`^` refuses mixed `ulong` and `long` operands (CS0019).
        let (cast_l_64, cast_r_64): (Option<&'static str>, Option<&'static str>) =
            if self.sharp && matches!(op, BinOp::And | BinOp::Or | BinOp::Xor) {
                let (l_in, r_in) = if whole { (bits(l), bits(r)) } else { (l, r) };
                match (self.printed_64_kind(l_in), self.printed_64_kind(r_in)) {
                    (Some(Kind::U64), Some(Kind::I64)) => match at {
                        Kind::I64 => (Some("long"), None),
                        _ => (None, Some("ulong")),
                    },
                    (Some(Kind::I64), Some(Kind::U64)) => match at {
                        Kind::U64 => (Some("ulong"), None),
                        _ => (None, Some("long")),
                    },
                    _ => (None, None),
                }
            } else {
                (None, None)
            };
        let (left, right) = match op {
            BinOp::LogicalAnd | BinOp::LogicalOr => {
                // `a || (b || c)` tests `a`, `b` and `c` in that order with or without the
                // parentheses, so a chain is written without them.
                let chained = matches!(r, Expr::Binary { op: under, .. } if *under == op);
                let right = if chained { p } else { p + 1 };
                (self.cond(l, p), self.cond(r, right))
            }
            // The sign of a cell does not count to these, so a 64-bit reading of an operand says nothing.
            BinOp::Eq
            | BinOp::Ne
            | BinOp::And
            | BinOp::Or
            | BinOp::Xor
            | BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
                if whole =>
            {
                // A sum, a difference or a product of two narrower numbers is one of 64 bits here.
                let sums = matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul);
                let marked = sums && self.thin(bits(l)) && self.thin(bits(r));
                let left = bool_coerced(self, l, r)
                    .or_else(|| unsigned_complement(self, l, r))
                    .or_else(|| cast_l_64.map(|kw| self.cast_64(kw, bits(l))))
                    .unwrap_or_else(|| self.whole_operand(l, marked, p));
                let unmarked = !left.starts_with("(long)");
                let right = bool_coerced(self, r, l)
                    .or_else(|| unsigned_complement(self, r, l))
                    .or_else(|| cast_r_64.map(|kw| self.cast_64(kw, bits(r))))
                    .unwrap_or_else(|| self.whole_operand(r, marked && unmarked, p + 1));
                (left, right)
            }
            _ => (
                bool_coerced(self, l, r)
                    .or_else(|| unsigned_complement(self, l, r))
                    .or_else(|| cast_l_64.map(|kw| self.cast_64(kw, l)))
                    .unwrap_or_else(|| self.expr(l, p)),
                bool_coerced(self, r, l)
                    .or_else(|| unsigned_complement(self, r, l))
                    .or_else(|| cast_r_64.map(|kw| self.cast_64(kw, r)))
                    .unwrap_or_else(|| self.expr(r, p + 1)),
            ),
        };
        // A sign straight after `+` or `-` would run into it in the form of old; true C# reads
        // `a + -1.5f` as it is.
        let runs = !self.sharp && matches!(op, BinOp::Add | BinOp::Sub);
        let right = match runs && right.starts_with('-') {
            true => format!("({right})"),
            false => right,
        };
        (format!("{left} {} {right}", op.symbol()), p)
    }

    /// Whether `e`, printed as-is by `self.expr`, has C# type `bool` (which cannot directly meet an integer in `&`/`|`/`^` or any ordering operator).
    fn prints_bool(&self, e: &Expr) -> bool {
        if self.kind_of(e) == Kind::Bool || self.project_bool_call(e) {
            return true;
        }
        if matches!(
            e,
            Expr::Call { .. }
                | Expr::Sugar {
                    kind: ExprSugar::Method,
                    ..
                }
        ) && self.dotnet_bool_expr(e).is_some()
        {
            return true;
        }
        if self.options.on(Pass::TruthOps) {
            if let Expr::Binary {
                op: BinOp::And | BinOp::Or | BinOp::Xor,
                l,
                r,
                ..
            } = e
            {
                let is_bool = |x: &Expr| match unread(x) {
                    Expr::Binary { op, .. } if op.is_comparison() => true,
                    x => self.truthy(x),
                };
                return is_bool(l) && is_bool(r);
            }
        }
        false
    }

    /// Whether `e`, printed as-is by `self.expr`, has a C# type (`Cell`, `Bytes4`, or `void*`) that C# cannot use directly as a `switch` governing type or in a direct single-step cast to an enum.
    pub(super) fn prints_non_primitive_switch(&self, e: &Expr) -> bool {
        let mut inner = bits(e);
        loop {
            match inner {
                Expr::Sugar {
                    kind: ExprSugar::Field { owner },
                    e: load,
                } if self.options.on(Pass::Fields) => {
                    if let Expr::Load { ty, offset, .. } = &**load {
                        if let Some(field) = self.project.field(*owner, *offset) {
                            if unkinded(field, *ty)
                                || (*ty == Scalar::U64
                                    && field.bytes == 8
                                    && field.kind == Kind::Unknown)
                            {
                                return true;
                            }
                        }
                    }
                    return matches!(self.kind_of(inner), Kind::Unknown | Kind::Pointer);
                }
                Expr::Load { ty, addr, offset } => {
                    if let Some(field) = self.named_field(addr, *offset, ty.bytes()) {
                        if unkinded(field, *ty)
                            || (*ty == Scalar::U64 && field.kind == Kind::Unknown)
                        {
                            return true;
                        }
                    }
                    return matches!(self.kind_of(inner), Kind::Unknown | Kind::Pointer);
                }
                Expr::Cast { to, e: under } => {
                    let kind = self.kind_of(under);
                    if kind == to.kind() || (kind == Kind::Hash && *to == Scalar::U32) {
                        inner = bits(under);
                        continue;
                    }
                    return false;
                }
                Expr::Binary { op, l, r, .. } if !op.is_logical() && !op.is_comparison() => {
                    return self.prints_non_primitive_switch(l)
                        || self.prints_non_primitive_switch(r);
                }
                Expr::Unary {
                    op: UnOp::Neg | UnOp::BitNot,
                    e: under,
                } => {
                    inner = bits(under);
                    continue;
                }
                Expr::Select { then, els, .. } => {
                    return self.prints_non_primitive_switch(then)
                        || self.prints_non_primitive_switch(els);
                }
                _ => return matches!(self.kind_of(inner), Kind::Unknown | Kind::Pointer),
            }
        }
    }

    /// Casts a 64-bit operand to `kw` (`"ulong"` or `"long"`), wrapping out-of-range constants in `unchecked(...)` so C# accepts them.
    pub(super) fn cast_64(&mut self, kw: &str, e: &Expr) -> String {
        let text = self.expr(e, UNARY);
        if kw == "long" && matches!(e, Expr::Const(c) if c.bits > i64::MAX as u64) {
            format!("unchecked((long){text})")
        } else if kw == "ulong" && is_negative_const(e) {
            format!("unchecked((ulong){text})")
        } else {
            format!("({kw}){text}")
        }
    }

    /// Whether `e`, printed as-is by `self.expr`, has C# type `long` (`Kind::I64`) or `ulong` (`Kind::U64`).
    pub(super) fn printed_64_kind(&self, e: &Expr) -> Option<Kind> {
        match e {
            Expr::Const(c) => {
                if !matches!(c.kind, Kind::I64 | Kind::U64 | Kind::Unknown) {
                    return None;
                }
                let widened_i32 = c.bits >> 32 == 0xFFFF_FFFF && (c.bits as i32) < -0x1_0000;
                if widened_i32 {
                    return None;
                }
                if c.bits > i64::MAX as u64 {
                    if c.kind == Kind::I64 && (-0x1_0000..=0x1_0000).contains(&(c.bits as i64)) {
                        None
                    } else {
                        Some(Kind::U64)
                    }
                } else if c.bits > u64::from(u32::MAX) {
                    Some(Kind::I64)
                } else {
                    None
                }
            }
            Expr::Var(Var::Global {
                program,
                offset,
                statics,
            }) => {
                let info = self.project.programs.get(program);
                let stated = info.and_then(|info| match statics {
                    true => info.statics.get(offset),
                    false => info.globals.get(offset),
                });
                let cell = self.project.cell(*program, *offset, *statics);
                let held = cell.and_then(crate::emit::held);
                match stated.or(held) {
                    Some(k @ (Kind::I64 | Kind::U64)) => Some(k.clone()),
                    _ => None,
                }
            }
            Expr::Var(var) => match self.head.vars.get(var).map(|i| &i.kind) {
                Some(k @ (Kind::I64 | Kind::U64)) => Some(k.clone()),
                _ => None,
            },
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: inner,
            } if self.options.on(Pass::Fields) => match &**inner {
                Expr::Load {
                    ty: Scalar::I64, ..
                } => Some(Kind::I64),
                Expr::Load {
                    ty: Scalar::U64,
                    offset,
                    ..
                } => self
                    .project
                    .field(*owner, *offset)
                    .filter(|f| f.bytes == 8 && matches!(f.kind, Kind::I64 | Kind::U64))
                    .map(|f| f.kind.clone()),
                _ => None,
            },
            Expr::Sugar { e: inner, .. } => self.printed_64_kind(inner),
            Expr::Load {
                ty: Scalar::I64, ..
            } => Some(Kind::I64),
            Expr::Load {
                ty: Scalar::U64,
                addr,
                offset,
            } => self
                .named_field(addr, *offset, 8)
                .filter(|f| matches!(f.kind, Kind::I64 | Kind::U64))
                .map(|f| f.kind.clone()),
            Expr::Cast {
                to: Scalar::I64, ..
            } => Some(Kind::I64),
            Expr::Cast {
                to: Scalar::U64, ..
            } => Some(Kind::U64),
            Expr::Call {
                callee,
                args,
                returns,
            } => match callee {
                Callee::Builtin { path, .. } if path == "System.Convert.ToInt64" => Some(Kind::I64),
                Callee::Builtin { path, .. } if path == "System.Convert.ToUInt64" => {
                    Some(Kind::U64)
                }
                Callee::Intrinsic { name, .. } => match name.as_str() {
                    "i32_to_i64" | "f32_to_i64" | "f64_to_i64" | "max_i64" | "min_i64"
                    | "array_get_i64" => Some(Kind::I64),
                    "u32_to_u64" => Some(Kind::U64),
                    "array_get_u64" if args.len() == 2 => match self.kind_of(bits(&args[0])) {
                        Kind::Array(of) if matches!(&*of, Kind::I64 | Kind::U64) => Some(*of),
                        _ => None,
                    },
                    _ => None,
                },
                Callee::Local { at, .. } if matches!(*returns, None | Some(1)) => self
                    .project
                    .signatures
                    .get(&FunctionKey::new(self.head.program, *at))
                    .filter(|sig| sig.returns == 1 && matches!(sig.result, Kind::I64 | Kind::U64))
                    .map(|sig| sig.result.clone()),
                Callee::Import { program, at, .. } if matches!(*returns, None | Some(1)) => self
                    .project
                    .signatures
                    .get(&FunctionKey::new(*program, *at))
                    .filter(|sig| sig.returns == 1 && matches!(sig.result, Kind::I64 | Kind::U64))
                    .map(|sig| sig.result.clone()),
                Callee::Virtual { ty, slot, .. } if matches!(*returns, None | Some(1)) => {
                    TypeKey::of_name(ty)
                        .and_then(|ty| self.project.slot_result(ty, *slot))
                        .filter(|k| matches!(k, Kind::I64 | Kind::U64))
                        .cloned()
                }
                _ => None,
            },
            Expr::Unary {
                op: UnOp::BitNot | UnOp::Neg,
                e: inner,
            } => self.printed_64_kind(inner),
            Expr::Binary {
                op: BinOp::Shl | BinOp::Shr,
                at,
                l,
                ..
            } => {
                if matches!(at, Kind::I64 | Kind::U64 | Kind::Unknown)
                    && matches!(bits(l), Expr::Const(c) if c.kind.is_integer() || c.kind == Kind::Unknown)
                {
                    return Some(if *at == Kind::U64 {
                        Kind::U64
                    } else {
                        Kind::I64
                    });
                }
                self.printed_64_kind(l)
            }
            Expr::Binary { op, l, r, .. } if !op.is_logical() && !op.is_comparison() => {
                match (self.printed_64_kind(l), self.printed_64_kind(r)) {
                    (Some(Kind::U64), None | Some(Kind::U64)) | (None, Some(Kind::U64)) => {
                        Some(Kind::U64)
                    }
                    (Some(Kind::I64), None | Some(Kind::I64)) | (None, Some(Kind::I64)) => {
                        Some(Kind::I64)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether `e` is a non-constant expression that prints with C# type `int` (which C# refuses to implicitly convert to `uint`).
    pub(super) fn prints_i32(&self, e: &Expr) -> bool {
        let inner = bits(e);
        if spell::folded(inner).is_some() || self.prints_non_primitive_switch(inner) {
            return false;
        }
        if self.kind_of(inner) == Kind::I32 {
            return true;
        }
        match inner {
            Expr::Sugar { e: under, .. } => self.prints_i32(under),
            Expr::Select { then, els, .. } => self.prints_i32(then) || self.prints_i32(els),
            Expr::Call {
                callee, returns, ..
            } if matches!(*returns, None | Some(1)) => match callee {
                Callee::Builtin { path, .. } => {
                    path == "System.Convert.ToInt32"
                        || path.ends_with(".GetHashCode")
                        || path.ends_with(".CompareTo")
                }
                Callee::Intrinsic { name, .. } => matches!(
                    name.as_str(),
                    "array_length"
                        | "f32_to_i32"
                        | "f64_to_i32"
                        | "abs_i32"
                        | "max_i32"
                        | "min_i32"
                        | "clamp_i32"
                        | "integer_power_rounded"
                        | "array_get_i32"
                ),
                Callee::Local { at, .. } => self
                    .project
                    .signatures
                    .get(&FunctionKey::new(self.head.program, *at))
                    .is_some_and(|sig| sig.returns == 1 && sig.result == Kind::I32),
                Callee::Import { program, at, .. } => self
                    .project
                    .signatures
                    .get(&FunctionKey::new(*program, *at))
                    .is_some_and(|sig| sig.returns == 1 && sig.result == Kind::I32),
                Callee::Virtual { ty, slot, .. } => TypeKey::of_name(ty)
                    .and_then(|ty| self.project.slot_result(ty, *slot))
                    .is_some_and(|k| *k == Kind::I32),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether `e` is a non-constant expression that prints with C# type `uint` (which C# refuses to implicitly convert to `int`).
    pub(super) fn prints_u32(&self, e: &Expr) -> bool {
        let inner = bits(e);
        if spell::folded(inner).is_some() || self.prints_non_primitive_switch(inner) {
            return false;
        }
        if matches!(
            inner,
            Expr::Cast {
                to: Scalar::U32,
                ..
            }
        ) || matches!(
            inner,
            Expr::Binary { op, .. } if op.is_comparison() || op.is_logical()
        ) {
            return false;
        }
        match self.kind_of(inner) {
            Kind::U32 | Kind::Hash => return true,
            Kind::Unknown => {}
            _ => return false,
        }
        match inner {
            Expr::Sugar { e: under, .. } => self.prints_u32(under),
            Expr::Select { then, els, .. } => self.prints_u32(then) || self.prints_u32(els),
            Expr::Var(Var::Global {
                program,
                offset,
                statics,
            }) => {
                let info = self.project.programs.get(program);
                let stated = info.and_then(|info| match statics {
                    true => info.statics.get(offset),
                    false => info.globals.get(offset),
                });
                let cell = self.project.cell(*program, *offset, *statics);
                let held = cell.and_then(crate::emit::held);
                matches!(stated.or(held), Some(Kind::U32 | Kind::Hash))
            }
            Expr::Call {
                callee, returns, ..
            } if matches!(*returns, None | Some(1)) => match callee {
                Callee::Builtin { path, .. } => path == "System.Convert.ToUInt32",
                Callee::Intrinsic { name, .. } => {
                    matches!(name.as_str(), "max_u32" | "min_u32" | "array_get_u32")
                }
                Callee::Local { at, .. } => self
                    .project
                    .signatures
                    .get(&FunctionKey::new(self.head.program, *at))
                    .is_some_and(|sig| {
                        sig.returns == 1 && matches!(sig.result, Kind::U32 | Kind::Hash)
                    }),
                Callee::Import { program, at, .. } => self
                    .project
                    .signatures
                    .get(&FunctionKey::new(*program, *at))
                    .is_some_and(|sig| {
                        sig.returns == 1 && matches!(sig.result, Kind::U32 | Kind::Hash)
                    }),
                Callee::Virtual { ty, slot, .. } => TypeKey::of_name(ty)
                    .and_then(|ty| {
                        self.project.slot_result(ty, *slot).or_else(|| {
                            let function = self.project.slot(ty, *slot)?;
                            self.project
                                .signatures
                                .get(&function)
                                .filter(|sig| sig.returns == 1)
                                .map(|sig| &sig.result)
                        })
                    })
                    .is_some_and(|k| matches!(k, Kind::U32 | Kind::Hash)),
                _ => false,
            },
            _ => false,
        }
    }

    /// Formats a conversion `(T)value`, inserting an intermediate primitive cast `(int)`/`(uint)`/... when `T` is a script enum and `value` prints as `Cell`, `Bytes4`, or `void*` (C# does not chain user-defined `Cell -> int` + explicit `int -> Enum` in one cast).
    fn enum_cast(&mut self, raw_to: &str, value: &Expr) -> (String, u8) {
        let to = self.type_name(raw_to);
        let (operand, binds) = self.spelled(value);
        let via = self
            .sharp
            .then(|| TypeKey::of_name(raw_to))
            .flatten()
            .and_then(|key| crate::project::types::enumeration(self.project, key))
            // ⚠ `Hash("x")` is a cell to C#, whatever the number it stands for is.
            .filter(|_| self.prints_non_primitive_switch(value) || operand.starts_with("Hash("))
            .map(|of| enum_underlying_keyword(&of.underlying));
        let via = match via {
            None if self.sharp && self.apart(raw_to, value) => Some("object"),
            via => via,
        };
        let text = match via {
            Some(via) => format!("({to})({via}){}", cast_wrap(via, operand, binds)),
            None => format!("({to}){}", cast_wrap(&to, operand, binds)),
        };
        (text, UNARY)
    }

    /// Whether `value` is an object of a class C# converts to the class `to` only through `object`: neither is the other, a base of it or an interface it states.
    fn apart(&self, to: &str, value: &Expr) -> bool {
        let from = match bits(value) {
            Expr::NewObject(ty) => TypeKey::of_name(&ty.name),
            inner => match self.kind_of(inner) {
                Kind::Object(name) => TypeKey::of_name(&name),
                _ => None,
            },
        };
        let (Some(from), Some(to)) = (from, TypeKey::of_name(to)) else {
            return false;
        };
        let class = |key: TypeKey| {
            let facts = self.project.types.get(&key);
            facts.is_some_and(|facts| !facts.is_value())
        };
        let reaches = |from: TypeKey, to: TypeKey| {
            let mut at = Some(from);
            for _ in 0..spell::MAX_BASES {
                let Some(facts) = at.and_then(|key| self.project.types.get(&key)) else {
                    break;
                };
                if at == Some(to) || facts.interfaces.contains(&to) {
                    return true;
                }
                at = facts.base;
            }
            at == Some(to)
        };
        class(from) && class(to) && !reaches(from, to) && !reaches(to, from)
    }

    /// Whether `place`, a field reached from `addr` via `Expr::ByteOffset`, lives on the heap or in a static field (unfixed in C# so `&place` triggers CS0212 and must be written `addr(ref place)`).
    fn unfixed_field(&self, addr: &Expr, place: &str) -> bool {
        if place.contains("->") {
            return false;
        }
        let mut base = addr;
        while let Expr::ByteOffset {
            addr: inner,
            offset,
        } = base
        {
            if matches!(&**offset, Expr::Const(c) if c.bits <= u64::from(u32::MAX)) {
                base = &**inner;
            } else {
                break;
            }
        }
        match bits(base) {
            Expr::AddrOf {
                var: Var::Global { .. },
                cell: 0,
            } => true,
            Expr::AddrOf { var, .. } => self.is_captured(*var),
            Expr::Call {
                callee: Callee::Intrinsic { name, .. },
                args,
                ..
            } if name == "array_element_address" && args.len() == 2 => {
                matches!(self.kind_of(bits(&args[0])), Kind::Array(_))
            }
            base => {
                let kind = self.kind_of(base);
                let own = matches!(
                    base,
                    Expr::Var(var)
                        if self.this == Some(*var)
                            || (self.bound.is_some() && self.var(*var) == "this")
                );
                matches!(kind, Kind::Object(_))
                    || (own
                        && (matches!(kind, Kind::Value { .. })
                            || !self.project.types.is_empty()
                            || self
                                .project
                                .members
                                .contains_key(&FunctionKey::new(self.head.program, self.head.at))))
                    || matches!(
                        base,
                        Expr::Call { callee: Callee::Intrinsic { name, .. }, .. }
                            if name.starts_with("try_cast<") || name.starts_with("cast<")
                    )
            }
        }
    }

    /// A C# pointer expression (`Cell*`) for `array_element_address(array, index)` when used as the base of `->f_...` in true C#.
    fn element_ptr(&mut self, array: &Expr, index: &Expr) -> String {
        match self.kind_of(bits(array)) {
            Kind::Array(_) => format!("((Cell*)(void*)addr(ref {}))", self.element(array, index)),
            Kind::Pointer => format!("(&{})", self.element(array, index)),
            Kind::Unknown | Kind::I64 | Kind::U64 | Kind::I32 | Kind::U32 => {
                let idx = self
                    .implied(Scalar::I32, index, false)
                    .unwrap_or_else(|| self.value(index));
                let (arr_text, arr_binds) = self.spelled(array);
                let arr = cast_wrap("void*", arr_text, arr_binds);
                format!("(&((Cell*)(void*){arr})[{idx}])")
            }
            _ => format!("(&{})", self.element(array, index)),
        }
    }

    /// The memory at byte `offset` from `addr`, as a field of what `addr` points at, and the strength the text binds at.
    // ⚠ `partial` is a write of fewer bytes than a cell. On a variable it is spelled `.f_0`,
    // because it leaves the cell's other bytes and an assignment would not.
    fn place(&mut self, addr: &Expr, offset: u32, partial: bool) -> (String, u8) {
        self.place_of(addr, offset, partial, None)
    }

    /// [`Writer::place`] for an access of `bytes` bytes, where the access states them.
    // ⚠ An element of an array is written `a[i]` only where the access is as wide as the array's
    // kind says an element is: fewer bytes are a part of the element, spelled `(&a[i])->f_0`,
    // as an assignment to `a[i]` would replace the whole of it.
    fn place_of(
        &mut self,
        addr: &Expr,
        offset: u32,
        partial: bool,
        bytes: Option<u32>,
    ) -> (String, u8) {
        // The access's own offset first, then those of the structs it is in, innermost first.
        let mut fields = vec![u64::from(offset)];
        let mut base = addr;
        while let Expr::ByteOffset { addr, offset } = base {
            match &**offset {
                Expr::Const(c) if c.bits <= u64::from(u32::MAX) => fields.push(c.bits),
                _ => break,
            }
            base = &**addr;
        }
        let embedded = fields.len() > 1;
        // The receiver is no pointer to C#: what it holds is written with a dot, the bytes at 0 too.
        let sharp = self.sharp && self.options.on(Pass::Fields);
        // ⚠ Not in a lambda's body written where it is bound: its object is a variable there.
        let dotted = sharp && self.bound.is_none();
        let own = dotted && matches!(bits(base), Expr::Var(var) if self.this == Some(*var));
        // A variable or expression of one cell has no field of its own: a dot after it goes through
        // what it holds, as one after the receiver does, in a lambda's body too.
        let held = sharp && reads_through_expr(self.head, self.project, base);
        // ⚠ A byte of the receiver's own cell would then read as a member of the object: that
        // one is spelled through the cell's address, and so is one of any variable of one cell.
        let mut boxed =
            dotted && matches!(base, Expr::AddrOf { var, cell: 0 } if self.this == Some(*var));
        boxed |= sharp && matches!(base, Expr::AddrOf { var, cell: 0 } if self.single(*var));
        let (mut text, variable) = match base {
            Expr::AddrOf { var, cell: 0 } => (self.var(*var), true),
            Expr::AddrOf { var, cell } => (format!("{}[{cell}]", self.var(*var)), true),
            // A field of an element of an array of values is the element's field, in place:
            // `a[i].f_8`, and a part of its first bytes `a[i].f_0`, as of a value in a field.
            Expr::Call {
                callee: Callee::Intrinsic { name, .. },
                args,
                ..
            } if sharp
                && name == "array_element_address"
                && self.element_holds(base, &fields, bytes) =>
            {
                if let [array, index] = args.as_slice() {
                    let mut text = self.element(array, index);
                    for (n, field) in fields.iter().enumerate().rev() {
                        if !(*field == 0 && n == 0 && embedded) {
                            let _ = write!(text, ".f_{field:X}");
                        }
                    }
                    return (text, POSTFIX);
                }
                (self.expr(base, POSTFIX), false)
            }
            // `*&a[i]` is `a[i]`: what stands at the address of an element is the element.
            Expr::Call {
                callee: Callee::Intrinsic { name, .. },
                args,
                ..
            } if sharp
                && !embedded
                && offset == 0
                && name == "array_element_address"
                && args.len() == 2 =>
            {
                let wide = match self.kind_of(bits(&args[0])) {
                    Kind::Array(of) => element_bytes(&of),
                    _ => None,
                };
                if bytes.is_some() && wide == bytes {
                    return (self.element(&args[0], &args[1]), POSTFIX);
                }
                return (
                    format!("{}->f_0", self.element_ptr(&args[0], &args[1])),
                    POSTFIX,
                );
            }
            Expr::Call {
                callee: Callee::Intrinsic { name, .. },
                args,
                ..
            } if sharp && name == "array_element_address" && args.len() == 2 => {
                (self.element_ptr(&args[0], &args[1]), false)
            }
            pointer if own => (self.expr(bits(pointer), POSTFIX), false),
            // The first bytes of what a pointer points at are the thing itself.
            pointer if !embedded && offset == 0 => {
                let text = match self.sharp && self.kind_of(bits(pointer)) == Kind::Pointer {
                    true => format!("*(Cell*){}", self.expr(pointer, UNARY)),
                    false => format!("*{}", self.expr(pointer, UNARY)),
                };
                return (text, UNARY);
            }
            pointer if held => (self.expr(bits(pointer), POSTFIX), false),
            pointer => (self.expr(pointer, POSTFIX), false),
        };
        // ⚠ `->` goes through a pointer and `.` stays in place: `local_3->f_8` reads what the
        // pointer in `local_3` points at, `local_3.f_8` the frame cell after `local_3`. With
        // `fields` on, a dot after a variable of one cell goes through it, and the frame cell
        // after it is `(&local_3)->f_8`.
        let dot = own || held;
        let mut through = !variable;
        // ⚠ Fewer bytes than a variable of several cells (or a one-cell value type) holds are a
        // part of it, as a narrow store is of a cell: the variable's name alone is every cell of it.
        let part = self.sharp
            && match (base, bytes) {
                (Expr::AddrOf { var, cell: 0 }, Some(bytes)) => {
                    let value = self
                        .head
                        .vars
                        .get(var)
                        .is_some_and(|info| matches!(info.kind, Kind::Value { .. }));
                    match flat_cells(&Expr::Var(*var), self.head) {
                        Some(cells) => {
                            (cells >= 2 || value) && u64::from(bytes) < u64::from(cells) * 8
                        }
                        None => true,
                    }
                }
                _ => false,
            };
        for (n, field) in fields.iter().enumerate().rev() {
            let unsaid = *field == 0 && n == 0 && (embedded || (variable && !partial && !part));
            if !unsaid {
                if std::mem::take(&mut boxed) {
                    text = format!("(&{text})");
                    through = true;
                }
                let via = match (std::mem::take(&mut through), dot) {
                    (true, false) => "->",
                    _ => ".",
                };
                let _ = write!(text, "{via}f_{field:X}");
            }
        }
        (text, POSTFIX)
    }

    /// The type true C# knows `value` by where that is a type of its own and no cell: a struct, a handle, a reference.
    fn own_type(&self, value: &Expr) -> Option<String> {
        let inner = bits(value);
        if let Expr::Var(var) = inner {
            if let Some(handle) = self.handles.get(var) {
                return Some(handle.clone());
            }
        }
        let kind = self.kind_of(inner);
        let own = match &kind {
            Kind::Value { .. } | Kind::Vector | Kind::Handle | Kind::Aggregate(_) => true,
            kind => reference(kind),
        };
        own.then(|| self.kind_text(&kind))
    }

    /// `place`, where it is what an untyped pointer points at, as what a pointer to the type of `value` does: `*(T*)p`, which takes a `T` as `*(Cell*)p` takes a cell.
    fn through_typed(&self, place: String, value: &Expr) -> String {
        let Some(pointer) = place.strip_prefix("*(Cell*)") else {
            return place;
        };
        match self.own_type(value) {
            Some(ty) => format!("*({ty}*){pointer}"),
            None => place,
        }
    }

    /// `value` as the low `to.bytes()` bytes a narrow store writes: under a cast unless its kind has that width.
    fn stored(&mut self, to: Scalar, value: &Expr) -> String {
        self.stored_for(to, value, false)
    }

    /// [`Writer::stored`], keeping `unchecked((int)0x...)` where `signed_i32` says the target is C# `int`.
    fn stored_for(&mut self, to: Scalar, value: &Expr, signed_i32: bool) -> String {
        if let Some(float) = self.likely(value).filter(|_| to.bytes() == 4) {
            return float;
        }
        // Four bytes are written whatever sign widened the constant they are of.
        if let Some(text) = self
            .narrow_for(value, true, signed_i32)
            .filter(|_| to.bytes() == 4)
        {
            return match signed_i32 {
                true => spell::unchecked_int(text),
                false => text,
            };
        }
        if self.sharp && signed_i32 && self.prints_u32(value) {
            return self.cast(Scalar::I32, bits(value)).0;
        }
        let text = if kind_bytes(&self.kind_of(value)) == Some(to.bytes()) {
            self.expr(value, 0)
        } else {
            let (text, binds) = self.cast(to, value);
            // A constant prints bare under a cast, and a bare number reads as an `int`: one a byte
            // or two wide says so.
            match (unread(value), to.bytes() < 4) {
                (Expr::Const(_), true) => format!("({}){}", to.keyword(), wrap(text, binds, UNARY)),
                _ => text,
            }
        };
        match self.sharp && signed_i32 {
            true => spell::unchecked_int(text),
            false => text,
        }
    }

    fn element(&mut self, array: &Expr, index: &Expr) -> String {
        let base = if self.sharp && !self.in_async && self.kind_of(bits(array)) == Kind::Pointer {
            format!("((Cell*){})", self.expr(array, UNARY))
        } else {
            let base = self.expr(array, POSTFIX);
            match !self.plain && matches!(unread(array), Expr::NewArray { .. }) {
                true => format!("({base})"),
                false => base,
            }
        };
        let index = self
            .implied(Scalar::I32, index, false)
            .filter(|text| !self.load_needs_bytes(index, text))
            .unwrap_or_else(|| self.value(index));
        format!("{base}[{index}]")
    }

    /// Whether `callee` is the function the project proves the constructor of `ty`.
    fn constructor_of(&self, callee: &Callee, ty: &VmType) -> bool {
        let key = match callee {
            Callee::Local { at, .. } => FunctionKey::new(self.head.program, *at),
            Callee::Import { program, at, .. } => FunctionKey::new(*program, *at),
            _ => return false,
        };
        let owner = TypeKey::of(ty);
        (self.project.members.get(&key))
            .is_some_and(|member| member.role == Role::Constructor && Some(member.owner) == owner)
    }

    fn readable_call(&mut self, callee: &Callee, args: &[Expr]) -> (String, u8) {
        // The token of a type the program names is `typeof` of that type.
        // ⚠ Where the call that makes a `Type` of a token is written `typeof`, as C# has it, the
        // token alone says it is one: the two never read alike.
        let typed = self.sharp && self.options.on(Pass::Operators);
        if let Some(ty) = type_token(callee, args) {
            let token = format!("typeof({})", self.type_name(&ty.name));
            return match typed {
                true => (format!("{token}.TypeHandle"), POSTFIX),
                false => (token, POSTFIX),
            };
        }
        if let (true, Callee::Builtin { path, .. }, [token]) = (typed, callee, args) {
            let mut token = bits(token);
            while let Expr::Sugar { e: inner, .. } = token {
                token = bits(inner);
            }
            let named = match token {
                Expr::Call { callee, args, .. } if path == TYPE_OF => type_token(callee, args),
                _ => None,
            };
            if let Some(ty) = named {
                return (format!("typeof({})", self.type_name(&ty.name)), POSTFIX);
            }
        }
        // A constructor run on an object made in the call itself is that object made with the
        // arguments: its type declares it as a constructor, under no name a call could use.
        if let (true, Some((Expr::NewObject(ty), _))) = (
            self.sharp && self.options.on(Pass::Constructors),
            args.split_first(),
        ) {
            if self.constructor_of(callee, ty) {
                let passed = self.arguments(callee, args, 1);
                let made = format!("new {}({passed})", self.type_name(&ty.name));
                return (made, POSTFIX);
            }
        }
        match callee {
            Callee::Intrinsic { name, .. } => {
                if let Some(spelled) = self.intrinsic(name, args) {
                    return spelled;
                }
            }
            // A receiver whose own type is the class says whose method it is.
            // ⚠ The form of old alone: in true C# the receivers pass says which calls are a
            // method's, and the operators pass which are a type's own `==`.
            Callee::Virtual { class, method, .. } if !self.sharp => match args.split_first() {
                Some((receiver, passed))
                    if self.kind_of(receiver) == Kind::Object(class.clone()) =>
                {
                    let receiver = self.expr(receiver, POSTFIX);
                    return (
                        format!("{receiver}.{method}({})", self.list(passed)),
                        POSTFIX,
                    );
                }
                _ => {}
            },
            _ => {}
        }
        if let Some((l, r)) = self.boxed_equality(callee, args) {
            let text = format!("{} == {}", self.expr(l, 8), self.expr(r, 8));
            return (text, 7);
        }
        if let Some((to, value)) = self.boxed_conversion(callee, args) {
            let binds = cast_operand(to);
            let text = self.expr(value, binds);
            // A number the value is written as is the `int` already.
            if self.implies() && text.bytes().all(|b| b.is_ascii_digit()) {
                return (text, POSTFIX);
            }
            return (format!("({to}){text}"), UNARY);
        }
        let equality = match self.sharp {
            true => None,
            false => self.equality(callee, args),
        };
        if let Some((equal, l, r)) = equality {
            let op = if equal { "==" } else { "!=" };
            let text = format!("{} {op} {}", self.side(l), self.side(r));
            return (text, 7);
        }
        let name = self.callee(callee);
        let call = format!("{name}({})", self.arguments(callee, args, 0));
        if self.sharp
            && matches!(
                callee,
                Callee::Builtin { path, .. }
                    if matches!(
                        path.as_str(),
                        "System.Delegate.Combine"
                            | "System.Delegate.Remove"
                            | "System.Delegate.RemoveAll"
                    )
            )
        {
            return (format!("(ScriptDelegate){call}"), UNARY);
        }
        (call, POSTFIX)
    }

    /// Whether `callee` is a native whose result every program only ever tests for zero.
    fn tested_native(&self, callee: &Callee) -> bool {
        let tested =
            || native_key(callee).is_some_and(|key| self.project.native_truths.contains(&key));
        self.sharp && self.options.on(Pass::Interproc) && tested()
    }

    /// The two variables a comparison of bytes compares whole: `bytes_equal_16(&a, &b)` of two variables of 16 bytes, which C# compares with `==`.
    fn whole_equality(&self, name: &str, args: &[Expr]) -> Option<(Var, Var)> {
        let bytes: u32 = name.strip_prefix("bytes_equal_")?.parse().ok()?;
        let [Expr::AddrOf { var: l, cell: 0 }, Expr::AddrOf { var: r, cell: 0 }] = args else {
            return None;
        };
        // Three floats fill twelve bytes of their two cells.
        let whole = |var: &Var| {
            let vector = (self.head.vars.get(var)).is_some_and(|info| info.kind == Kind::Vector);
            let cells = flat_cells(&Expr::Var(*var), self.head).filter(|cells| *cells >= 2);
            let held = cells.map(|cells| if vector { 12 } else { cells * 8 });
            held == Some(bytes)
        };
        let on = self.sharp && self.options.on(Pass::Operators);
        (on && whole(l) && whole(r)).then_some((*l, *r))
    }

    /// The value `e` boxes and the type it boxes it as, where `e` is a `box<T>` of one value.
    fn boxed<'e>(&self, e: &'e Expr) -> Option<(&'e str, &'e Expr)> {
        let Expr::Call {
            callee: Callee::Intrinsic { name, .. },
            args,
            ..
        } = bits(e)
        else {
            return None;
        };
        let ty = name.strip_prefix("box<")?.strip_suffix('>')?;
        match args.as_slice() {
            [value] => Some((ty, value)),
            _ => None,
        }
    }

    /// Whether a value of the type named `ty` is equal to another exactly where its bits are.
    fn equal_by_bits(&self, ty: &str) -> bool {
        bits_equal(&self.type_name(ty), script_enum(ty, self.project))
    }

    /// The two values `object.Equals(box<T>(a), box<T>(b))` holds equal: one type's two values, which C# compares with `==`.
    fn boxed_equality<'e>(
        &self,
        callee: &Callee,
        args: &'e [Expr],
    ) -> Option<(&'e Expr, &'e Expr)> {
        if !(self.sharp && self.options.on(Pass::Boxing)) {
            return None;
        }
        let (Callee::Builtin { path, .. }, [l, r]) = (callee, args) else {
            return None;
        };
        let ((a, l), (b, r)) = (self.boxed(l)?, self.boxed(r)?);
        let same = path == OBJECT_EQUALS && a == b && self.equal_by_bits(a);
        same.then_some((l, r))
    }

    /// `Convert.ToInt32(box<T>(x))` as the cast it is: the keyword of the type and the value, where no value of `T` is past an `int`'s range.
    // ⚠ A value past it throws where a cast would not: only a type of fewer than four bytes, or
    // an enum of four whose constants hold one below zero, which only a signed one can.
    fn boxed_conversion<'e>(
        &self,
        callee: &Callee,
        args: &'e [Expr],
    ) -> Option<(&'static str, &'e Expr)> {
        if !(self.sharp && self.options.on(Pass::Boxing)) {
            return None;
        }
        let (Callee::Builtin { path, .. }, [boxed]) = (callee, args) else {
            return None;
        };
        if path != CONVERT_TO_INT32 {
            return None;
        }
        let (ty, value) = self.boxed(boxed)?;
        let fits = fits_int(&self.type_name(ty), script_enum(ty, self.project));
        fits.then_some(("int", value))
    }

    /// The two values a type's own `==` or `!=` compares, and whether it is `==`.
    // Only for values of several cells: two cells compared whole are written with the same
    // signs, and the operator of a type must not read as that.
    fn equality<'e>(
        &self,
        callee: &Callee,
        args: &'e [Expr],
    ) -> Option<(bool, &'e Expr, &'e Expr)> {
        let (Callee::Builtin { path, .. }, [l, r]) = (callee, args) else {
            return None;
        };
        let equal = match path.rsplit('.').next() {
            Some("op_Equality") => true,
            Some("op_Inequality") => false,
            _ => return None,
        };
        let wide = |e: &Expr| cells_of(e, self.head).is_some_and(|cells| cells >= 2);
        (wide(l) && wide(r)).then_some((equal, l, r))
    }

    /// `x = new T(a, b)` for an object made by one statement and constructed by the next.
    // The two stand side by side, so nothing runs between the making and the constructing.
    fn constructed(&mut self, made: &tree::Stmt, next: Option<&tree::Stmt>) -> Option<String> {
        let tree::Stmt::Simple(
            made @ Stmt::Assign {
                target,
                value: Expr::NewObject(ty),
            },
        ) = made
        else {
            return None;
        };
        let Some(tree::Stmt::Simple(Stmt::Eval(Expr::Call {
            callee: Callee::Builtin { path, .. },
            args,
            ..
        }))) = next
        else {
            return None;
        };
        let (receiver, passed) = args.split_first()?;
        let own = path.strip_suffix(".Ctor") == Some(ty.name.as_str());
        let mut again = false;
        for arg in passed {
            arg.walk(&mut |e| {
                again |= matches!(e, Expr::Var(v) | Expr::AddrOf { var: v, .. } if v == target);
            });
        }
        if !own || *receiver != Expr::Var(*target) || again {
            return None;
        }
        let name = match self.sites.contains(&std::ptr::from_ref(made)) {
            true => format!("{} {}", self.declared_type(*target), self.var(*target)),
            false => self.var(*target),
        };
        let ty = self.type_name(&ty.name);
        Some(format!("{name} = new {ty}({});", self.list(passed)))
    }

    /// A condition as the lines of an `if` or a loop: one line, or one operand a line where one line would be long.
    // True C# leaves the breaking to `line`, which breaks every statement by one rule.
    fn test(&mut self, word: &str, cond: &Expr, indent: usize) {
        let one = self.cond(cond, 0);
        let long = 4 * (self.depth + indent) + word.len() + one.len() > 118;
        let op = match cond {
            Expr::Binary {
                op: op @ (BinOp::LogicalAnd | BinOp::LogicalOr),
                ..
            } if !self.plain && !self.sharp && long => *op,
            _ => {
                self.line(indent, &format!("{word} ({one})"));
                return;
            }
        };
        // The operands of the chain, in the order they are tested, however the chain nests.
        let mut operands = Vec::new();
        let mut open = vec![cond];
        while let Some(e) = open.pop() {
            match e {
                Expr::Binary {
                    op: under, l, r, ..
                } if *under == op => {
                    open.push(r);
                    open.push(l);
                }
                operand => operands.push(operand),
            }
        }
        let p = op.precedence();
        let mut text = String::new();
        for (n, operand) in operands.into_iter().enumerate() {
            if n > 0 {
                text.push('\n');
                push_indent(&mut text, self.depth + indent + 1);
                text.push_str(op.symbol());
                text.push(' ');
            }
            text.push_str(&self.cond(operand, p + 1));
        }
        self.line(indent, &format!("{word} ({text})"));
    }

    /// Whether `raw_ty` names a non-nullable C# value type (struct, enum, primitive, or prelude handle), for which `x as T` triggers CS0077.
    fn is_value_type(&self, raw_ty: &str) -> bool {
        if TypeKey::of_name(raw_ty)
            .and_then(|key| self.project.types.get(&key))
            .is_some_and(TypeFacts::is_value)
        {
            return true;
        }
        let name = self.type_name(raw_ty);
        if name.ends_with("[]") || name.ends_with('?') || name.ends_with('*') {
            return false;
        }
        let short = name.rsplit('.').next().unwrap_or(&name);
        if matches!(
            short,
            "bool"
                | "byte"
                | "sbyte"
                | "short"
                | "ushort"
                | "int"
                | "uint"
                | "long"
                | "ulong"
                | "float"
                | "double"
                | "decimal"
                | "char"
                | "nint"
                | "nuint"
                | "Vector3"
                | "Handle"
                | "Cell"
                | "Guid"
                | "DateTime"
                | "TimeSpan"
                | "Decimal"
                | "IntPtr"
                | "UIntPtr"
                | "RuntimeTypeHandle"
                | "DictionaryEntry"
        ) {
            return true;
        }
        if crate::names::natives::WIDE_HANDLES.contains(&short) {
            return true;
        }
        let numbered = |prefix: &str| {
            short
                .strip_prefix(prefix)
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        };
        numbered("Cells") || numbered("Bytes")
    }

    /// An intrinsic C# has an operator for, as that operator; `None` for one that stays a call.
    fn intrinsic(&mut self, name: &str, args: &[Expr]) -> Option<(String, u8)> {
        if let Some((l, r)) = self.whole_equality(name, args) {
            let text = format!("{} == {}", self.var(l), self.var(r));
            return Some((text, 7));
        }
        match args {
            [target, passed @ ..] if name == "invoke_delegate" => {
                if self.sharp {
                    let target_kind = self.kind_of(bits(target));
                    let target_text = if is_delegate_kind(&target_kind, self.names) {
                        self.expr(target, POSTFIX)
                    } else {
                        let (operand, binds) = self.spelled(bits(target));
                        if target_kind == Kind::Pointer {
                            format!(
                                "((ScriptDelegate)(object)(Cell){})",
                                cast_wrap("Cell", operand, binds)
                            )
                        } else if reference(&target_kind) {
                            format!(
                                "((ScriptDelegate){})",
                                cast_wrap("ScriptDelegate", operand, binds)
                            )
                        } else {
                            format!(
                                "((ScriptDelegate)(object){})",
                                cast_wrap("object", operand, binds)
                            )
                        }
                    };
                    let mut items = Vec::with_capacity(passed.len());
                    for arg in passed {
                        if self.kind_of(bits(arg)) == Kind::Pointer {
                            let (operand, binds) = self.spelled(bits(arg));
                            items.push(format!("(Cell){}", cast_wrap("Cell", operand, binds)));
                        } else {
                            items.push(self.value(arg));
                        }
                    }
                    Some((format!("{target_text}({})", items.join(", ")), POSTFIX))
                } else {
                    let target = self.expr(target, POSTFIX);
                    Some((format!("{target}({})", self.list(passed)), POSTFIX))
                }
            }
            [array] if name == "array_length" => {
                Some((format!("{}.Length", self.expr(array, POSTFIX)), POSTFIX))
            }
            // A cast that must hold; ⚠ never the `as` below, which yields null where this faults.
            [value] if name.starts_with("cast<") => {
                let ty = name.strip_prefix("cast<")?.strip_suffix('>')?;
                Some(self.enum_cast(ty, value))
            }
            [value] => {
                let ty = name.strip_prefix("try_cast<")?.strip_suffix('>')?;
                if self.sharp && self.is_value_type(ty) {
                    let text = format!("try_cast<{}>({})", self.type_name(ty), self.expr(value, 0));
                    return Some((text, POSTFIX));
                }
                // An `as` on the left of an `as` is read first: it needs no parentheses.
                let chained = matches!(bits(value), Expr::Call { callee: Callee::Intrinsic { name, .. }, args, .. }
                    if name.starts_with("try_cast<") && args.len() == 1);
                let min = if chained { 6 } else { 9 };
                let text = format!(
                    "{} as {}",
                    self.tested_object(value, min),
                    self.type_name(ty)
                );
                // Weaker than C# has it, so that a comparison puts it in parentheses.
                Some((text, 6))
            }
            [array, index] if name == "array_element_address" => {
                if self.sharp {
                    match self.kind_of(bits(array)) {
                        Kind::Array(_) => {
                            let element = self.element(array, index);
                            return Some((format!("addr(ref {element})"), POSTFIX));
                        }
                        Kind::Unknown => {
                            let idx = self
                                .implied(Scalar::I32, index, false)
                                .unwrap_or_else(|| self.value(index));
                            let (arr_text, arr_binds) = self.spelled(array);
                            let arr = cast_wrap("void*", arr_text, arr_binds);
                            return Some((format!("&((Cell*)(void*){arr})[{idx}]"), UNARY));
                        }
                        _ => {}
                    }
                }
                let element = self.element(array, index);
                Some((format!("&{element}"), UNARY))
            }
            [array, index] if name == "array_get_value" => {
                Some((self.element(array, index), POSTFIX))
            }
            [array, index] => {
                let ty = Scalar::from_name(name.strip_prefix("array_get_")?)?;
                let element = self.element(array, index);
                let own = matches!(
                    self.kind_of(array),
                    Kind::Array(of)
                        if *of == ty.kind() || (*of == Kind::Hash && ty == Scalar::U32)
                );
                Some(match own {
                    true => (element, POSTFIX),
                    false => self.read_as(ty, element, POSTFIX),
                })
            }
            _ => None,
        }
    }

    /// An intrinsic call that is an assignment in C#, as that assignment.
    fn assignment(&mut self, e: &Expr) -> Option<String> {
        let Expr::Call {
            callee: Callee::Intrinsic { name, .. },
            args,
            ..
        } = e
        else {
            return None;
        };
        let [array, index, cells @ ..] = args.as_slice() else {
            return None;
        };
        let elem_kind = if self.sharp {
            match self.kind_of(bits(array)) {
                Kind::Array(of) => Some(*of),
                _ => None,
            }
        } else {
            None
        };
        let value = match (name.strip_prefix("array_set_")?, cells) {
            ("ref" | "u64" | "slots", [value]) => {
                let rhs = self.value(value);
                if self.sharp {
                    match elem_kind.as_ref() {
                        Some(k) if is_one_cell_kind(k) => {
                            let target_ty = self.kind_text(k);
                            self.coerce_value(value, Some(k), &target_ty, rhs)
                        }
                        None if matches!(
                            self.kind_of(bits(array)),
                            Kind::Unknown | Kind::Pointer
                        ) =>
                        {
                            self.coerce_value(value, Some(&Kind::Unknown), "Cell", rhs)
                        }
                        _ => rhs,
                    }
                } else {
                    rhs
                }
            }
            ("u32", [value]) => match elem_kind.as_ref() {
                Some(Kind::I32) => self.stored_for(Scalar::I32, value, true),
                Some(Kind::U32 | Kind::Hash) => {
                    self.store_rhs_target(StoreKind::I32, value, StoreTarget::UnsignedU32)
                }
                _ => self.stored_for(Scalar::U32, value, false),
            },
            ("u16", [value]) => match elem_kind.as_ref() {
                Some(kind @ (Kind::U16 | Kind::I16)) => {
                    if self.implies() {
                        if let Some(text) = narrow_const_for_kind(kind, 2, value) {
                            return Some(format!("{} = {text}", self.element(array, index)));
                        }
                    }
                    let scalar = if *kind == Kind::I16 {
                        Scalar::I16
                    } else {
                        Scalar::U16
                    };
                    self.stored(scalar, value)
                }
                _ => self.stored(Scalar::U16, value),
            },
            ("u8", [value]) => match elem_kind.as_ref() {
                Some(kind @ (Kind::U8 | Kind::I8 | Kind::Bool)) => {
                    if self.implies() {
                        if let Some(text) = narrow_const_for_kind(kind, 1, value) {
                            return Some(format!("{} = {text}", self.element(array, index)));
                        }
                    }
                    let scalar = if *kind == Kind::I8 {
                        Scalar::I8
                    } else {
                        Scalar::U8
                    };
                    self.stored(scalar, value)
                }
                _ => self.stored(Scalar::U8, value),
            },
            ("slots", [_, _, ..]) if self.sharp => format!("({})", self.list(cells)),
            ("slots", [_, _, ..]) => format!("{{ {} }}", self.list(cells)),
            _ => return None,
        };
        // An element of an array of an enum takes a value of that enum, which no integer is to C#.
        let of_enum = match elem_kind.as_ref() {
            Some(Kind::Value { ty, .. }) => TypeKey::of_name(ty).and_then(|key| {
                let of = crate::project::types::enumeration(self.project, key)?;
                Some((
                    key,
                    self.type_name(ty),
                    enum_underlying_keyword(&of.underlying),
                ))
            }),
            _ => None,
        };
        let value = match (of_enum, cells) {
            (Some((key, ty_name, via)), [stored]) => {
                let read = name.strip_prefix("array_set_").and_then(Scalar::from_name);
                self.enum_array_element(key, &ty_name, via, read, stored, value)
            }
            _ => value,
        };
        Some(format!("{} = {value}", self.element(array, index)))
    }

    /// The text of `e` in the listing's own syntax, in parentheses where it binds less tightly than `min`.
    fn plain_expr(&mut self, e: &Expr, min: u8) -> String {
        let text = match e {
            Expr::Const(c) => {
                let text = plain_const(c);
                // A sign in front of an operand would run into the operator before it.
                return match min > 0 && text.starts_with('-') {
                    true => format!("({text})"),
                    false => text,
                };
            }
            // The listing's own syntax has no source construct: the expression is written as it is.
            Expr::Sugar { e: inner, .. } => return self.plain_expr(inner, min),
            Expr::Var(var) => self.var(*var),
            Expr::GuidEmpty => "GuidEmpty".to_owned(),
            Expr::Cell { base, index } => format!("{}[{index}]", self.expr(base, POSTFIX)),
            Expr::Cells(items) => format!("new VmValues({})", self.list(items)),
            Expr::Cast { to, e } => format!("as_{}({})", to.name(), self.expr(e, 0)),
            Expr::Truth(e) => format!("Truth({})", self.expr(e, 0)),
            Expr::Unary { op, e } => format!("{}{}", op.symbol(), self.expr(e, POSTFIX)),
            Expr::Binary { op, l, r, .. } => {
                let p = op.precedence();
                format!(
                    "{} {} {}",
                    self.expr(l, p),
                    op.symbol(),
                    self.expr(r, p + 1)
                )
            }
            Expr::Select { cond, then, els } => format!(
                "{} ? (VmValue)({}) : (VmValue)({})",
                self.expr(cond, 2),
                self.expr(then, 0),
                self.expr(els, 0)
            ),
            Expr::Call {
                callee,
                args,
                returns,
            } => self.call(callee, args, *returns),
            Expr::Load { ty, addr, offset } => {
                format!("load_{}({}, 0x{offset:X})", ty.name(), self.expr(addr, 0))
            }
            Expr::LoadBytes {
                addr,
                offset,
                bytes,
            } => format!("load_bytes({}, 0x{offset:X}, {bytes})", self.expr(addr, 0)),
            Expr::ExtractBytes {
                value,
                offset,
                bytes,
            } => format!("extract_bytes({}, {offset}, {bytes})", self.expr(value, 0)),
            Expr::ByteOffset { addr, offset } => format!(
                "byte_offset({}, {})",
                self.expr(addr, 0),
                self.expr(offset, 0)
            ),
            Expr::AddrOf { var, cell } => match *var {
                Var::Local(n) => format!("Vm.Address(locals, {})", n + cell),
                Var::Param(n) => format!("Vm.Address(parameters, {})", n + cell),
                Var::Global {
                    program,
                    offset,
                    statics,
                } => {
                    let flag = if statics { ", true" } else { "" };
                    format!("Vm.GlobalAddress(0x{program:08X}U, 0x{offset:X}{flag})")
                }
                temporary => format!("Vm.Address({temporary}, {cell})"),
            },
            Expr::ZeroSlots(cells) => format!("zero_slots({cells})"),
            Expr::Vector3(parts) => format!("vector3({})", self.list(&parts[..])),
            Expr::NewObject(ty) => format!("Vm.NewObject({})", vm_type(ty)),
            Expr::NewArray { ty, len, wrapper } => {
                let path = format!("Operations.{wrapper}");
                if let Some(declared) = self.declared.as_deref_mut() {
                    declared.entry(path.clone()).or_insert_with(|| Wrapper {
                        target: Target::NewArray {
                            ty: ty.clone(),
                            wrapper: wrapper.clone(),
                        },
                        returns: 1,
                        params: 1,
                    });
                }
                format!("{path}({})", self.expr(len, 0))
            }
            Expr::FunctionRef { program, at } => {
                format!("Vm.Function(0x{program:08X}U, 0x{at:06X})")
            }
            Expr::BuiltinFunctionRef { ty, method } => {
                format!("Vm.BuiltinFunction({ty}, {method})")
            }
            Expr::VirtualFunctionRef { receiver, ty, slot } => format!(
                "Vm.VirtualFunction({}, {}, {slot})",
                self.expr(receiver, 0),
                vm_type(ty)
            ),
            Expr::StringConstant { program, offset } => {
                format!("Vm.StringConstant(0x{program:08X}U, 0x{offset:X}U)")
            }
            Expr::BuiltinGlobal(n) => format!("Vm.BuiltinGlobal({n})"),
        };
        let binds = match e {
            Expr::Select { .. } => 1,
            Expr::Binary { op, .. } => op.precedence(),
            Expr::Unary { .. } => UNARY,
            _ => POSTFIX,
        };
        wrap(text, binds, min)
    }

    /// A call in the listing's own syntax, through the declaration it names.
    fn call(&mut self, callee: &Callee, args: &[Expr], returns: Option<u32>) -> String {
        let passed = self.list(args);
        // An intrinsic no declaration wraps is written as the runtime's own call, as a listing has it.
        if let Callee::Intrinsic {
            name,
            ty,
            wrapper: None,
        } = callee
        {
            let mut text = match ty {
                Some(ty) => format!("Vm.TypedIntrinsic({}, {}", quoted(name), vm_type(ty)),
                None => format!("Vm.Intrinsic({}, {}", quoted(name), returns.unwrap_or(0)),
            };
            if !args.is_empty() {
                text.push_str(", ");
                text.push_str(&passed);
            }
            text.push(')');
            if ty.is_none() && returns == Some(1) {
                text.push_str("[0]");
            }
            return text;
        }
        let path = match callee.path() {
            Some(path) => path,
            None => return format!("{}({passed})", callee_name(callee, self.names)),
        };
        if let Some(declared) = self.declared.as_deref_mut() {
            declared.entry(path.clone()).or_insert_with(|| Wrapper {
                target: Target::Call(callee.clone()),
                returns: returns.unwrap_or(0),
                params: args.len() as u32,
            });
        }
        format!("{path}({passed})")
    }
}

/// The type a call is the token of: the intrinsic that pushes one, of a type the program names.
fn type_token<'e>(callee: &'e Callee, args: &[Expr]) -> Option<&'e VmType> {
    match (callee, args) {
        (Callee::Intrinsic { name, ty, .. }, []) if name == TYPE_TOKEN => ty.as_ref(),
        _ => None,
    }
}

/// The first argument of the call `e` is under any reading or test of it: the receiver of a method's call.
fn receiver(e: &Expr) -> Option<&Expr> {
    let mut e = e;
    loop {
        match e {
            Expr::Cast { e: inner, .. }
            | Expr::Sugar { e: inner, .. }
            | Expr::Truth(inner)
            | Expr::Unary { e: inner, .. } => e = &**inner,
            Expr::Binary {
                op: BinOp::Eq | BinOp::Ne,
                l,
                r,
                ..
            } if is_zero(r) => e = &**l,
            Expr::Call { args, .. } => return args.first(),
            _ => return None,
        }
    }
}

/// The receiver of the call a statement assigns the result of.
fn assigned_receiver(stmt: &Stmt) -> Option<&Expr> {
    match stmt {
        Stmt::Assign { value, .. } => receiver(value),
        _ => None,
    }
}

/// Whether `taken` gives the variable `asked` is, and no other, what a call on a receiver yields: an enumerator or an awaiter taken from what is gone through.
fn takes(taken: &Stmt, asked: Option<&Expr>) -> bool {
    let own = matches!(
        (taken, asked),
        (Stmt::Assign { target, .. }, Some(Expr::Var(var))) if target == var
    );
    own && assigned_receiver(taken).is_some()
}
/// Whether the first mention of `name` in `text`, a body, assigns it at the body's top, with no jump before it and no read of it in the value.
// ⚠ A statement at the body's own indentation runs on every way through it unless a `goto`
// before it goes round it; nested ones are deeper.
fn assigned_first(text: &str, name: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let whole = |at: usize| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        !before.is_some_and(|c| ident(c) || c == '.' || c == '@') && !after.is_some_and(ident)
    };
    let Some(at) = text
        .match_indices(name)
        .map(|(at, _)| at)
        .find(|&at| whole(at))
    else {
        return false;
    };
    let top = text.len() - text.trim_start_matches(' ').len();
    let line = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let rest = &text[at + name.len()..];
    let value = rest
        .strip_prefix(" = ")
        .filter(|value| !value.starts_with('='));
    let Some(end) = value.and_then(|value| value.find(';')) else {
        return false;
    };
    let read = rest[3..3 + end]
        .match_indices(name)
        .any(|(n, _)| whole(at + name.len() + 3 + n));
    at - line == top
        && text[line..at].bytes().all(|b| b == b' ')
        && !read
        && !text[..line].contains("goto ")
}

/// Whether `text` names `name` as a whole name that is no member of something before it.
fn named_in(text: &str, name: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        !before.is_some_and(|c| ident(c) || c == '.' || c == '@') && !after.is_some_and(ident)
    })
}

/// Whether control may run off the end of `body`; where nothing says, it may.
// An explicit stack: a chain of `else if` is as deep as it is long.
pub(crate) fn falls(body: &[tree::Stmt]) -> bool {
    let mut open = vec![body];
    while let Some(list) = open.pop() {
        match list.last() {
            Some(
                tree::Stmt::Return(_)
                | tree::Stmt::Break
                | tree::Stmt::Continue
                | tree::Stmt::Goto(_)
                | tree::Stmt::Unreachable,
            ) => {}
            Some(tree::Stmt::Sugar(sugar)) if matches!(**sugar, tree::Sugar::Throw(_)) => {}
            // Both arms leave, so nothing comes out of the `if`.
            Some(tree::Stmt::If { then, els, .. }) if !then.is_empty() && !els.is_empty() => {
                open.push(then);
                open.push(els);
            }
            Some(stmt) if super::passes::structure::never_runs_off(stmt) => {}
            _ => return true,
        }
    }
    false
}

/// The parameters a body reads, writes or takes the address of.
fn named_params(body: &[tree::Stmt]) -> BTreeSet<u32> {
    let mut named = BTreeSet::new();
    tree::each_simple(body, &mut |s| {
        for target in s.targets() {
            if let Var::Param(n) = target {
                named.insert(*n);
            }
        }
    });
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            if let Expr::Var(Var::Param(n))
            | Expr::AddrOf {
                var: Var::Param(n), ..
            } = e
            {
                named.insert(*n);
            }
        });
    });
    named
}

/// The name a type prints under: the user's for a `type_` hash they named, else the listing's; in true C# a .NET primitive by its keyword.
fn type_name(listed: &str, names: &Names, sharp: bool) -> String {
    let name = match names.listed_type(listed) {
        Some(name) => name.to_owned(),
        None => spelled_name(listed),
    };
    if sharp
        && matches!(
            name.as_str(),
            "System.Delegate" | "System.MulticastDelegate"
        )
    {
        return "ScriptDelegate".to_owned();
    }
    match sharp.then(|| spell::keyword(&name)).flatten() {
        Some(keyword) => keyword.to_owned(),
        None => name,
    }
}

/// The C#-like name of a kind where a type must stand; `sharp` asks for the words of true C#.
pub(super) fn kind_text(kind: &Kind, names: &Names, sharp: bool) -> String {
    let name = match kind {
        Kind::Unknown if sharp => "Cell",
        Kind::Unknown => "var",
        Kind::Bool => "bool",
        Kind::I8 => "sbyte",
        Kind::U8 => "byte",
        Kind::I16 => "short",
        Kind::U16 => "ushort",
        Kind::I32 => "int",
        Kind::U32 => "uint",
        Kind::I64 => "long",
        Kind::U64 => "ulong",
        Kind::F32 => "float",
        Kind::F64 => "double",
        Kind::Hash if sharp => "uint",
        Kind::Hash => "Hash",
        Kind::Pointer => "void*",
        Kind::Object(name)
            if sharp
                && matches!(
                    name.as_str(),
                    "System.Delegate" | "System.MulticastDelegate"
                ) =>
        {
            return "ScriptDelegate".to_owned();
        }
        Kind::Object(name) => return type_name(name, names, sharp),
        Kind::String => "string",
        Kind::Vector => "Vector3",
        Kind::Handle => "Handle",
        Kind::Aggregate(cells) if sharp => return format!("Cells{cells}"),
        Kind::Aggregate(cells) => return format!("var[{cells}]"),
        Kind::Value { ty, .. } => return type_name(ty, names, sharp),
        Kind::Array(of) => return format!("{}[]", kind_text(of, names, sharp)),
    };
    name.to_owned()
}

/// The name a call prints under in the readable form.
pub(super) fn callee_name(callee: &Callee, names: &Names) -> String {
    match callee {
        Callee::Local { name, .. } => name.clone(),
        Callee::Intrinsic { name, ty, .. } => {
            // `box<type_..>`: the type inside takes the name the user gave it.
            let generic = name
                .split_once('<')
                .and_then(|(head, rest)| Some((head, rest.strip_suffix('>')?)));
            // A typed intrinsic works on values of its type, which its name alone does not say.
            let typed = ty.as_ref().map(|ty| (name.as_str(), ty.name.as_str()));
            match generic.or(typed) {
                Some((head, ty)) => {
                    let ty = names.listed_type(ty).unwrap_or(ty);
                    spelled_name(&format!("{head}<{ty}>"))
                }
                None => spelled_name(name),
            }
        }
        Callee::Import {
            module,
            name,
            program,
            ..
        } => {
            let module = names
                .listed_module(module)
                .or_else(|| names.program(u64::from(*program)))
                .unwrap_or(module);
            format!("{module}.{name}")
        }
        Callee::Native {
            namespace,
            name,
            hash,
            ..
        } => {
            // A label, a guess opening with `_`, is written only where no natives list names one.
            let listed = names.native(*hash).or_else(|| names.native_label(*hash));
            let (namespace, name) = match listed {
                Some(listed) => (&listed.namespace, &listed.name),
                None => (namespace, name),
            };
            match namespace {
                Some(namespace) => format!("{namespace}.{name}"),
                None => name.clone(),
            }
        }
        Callee::Builtin { path, .. } => path.clone(),
        Callee::Virtual { class, method, .. } => {
            format!("{}.{method}", names.listed_type(class).unwrap_or(class))
        }
    }
}

/// The cells `e` holds, `None` where nothing says.
pub(super) fn cells_of(e: &Expr, head: &Head) -> Option<u32> {
    match e {
        Expr::Cells(items) => items.iter().map(|item| flat_cells(item, head)).sum(),
        other => flat_cells(other, head),
    }
}

fn flat_cells(e: &Expr, head: &Head) -> Option<u32> {
    match e {
        Expr::Var(var) => match head.vars.get(var) {
            Some(info) if info.width == Width::Cells => match info.kind {
                Kind::Vector | Kind::Handle => Some(2),
                Kind::Aggregate(cells) | Kind::Value { cells, .. } => Some(cells),
                _ => None,
            },
            _ => Some(1),
        },
        Expr::Sugar { e: inner, .. } => flat_cells(inner, head),
        Expr::Cells(_) | Expr::BuiltinGlobal(_) => None,
        Expr::GuidEmpty | Expr::Vector3(_) => Some(2),
        Expr::ZeroSlots(cells) => Some(*cells),
        Expr::LoadBytes { bytes, .. } | Expr::ExtractBytes { bytes, .. } => Some(bytes.div_ceil(8)),
        Expr::Call { returns, .. } => returns.filter(|cells| *cells > 0),
        _ => Some(1),
    }
}

/// Whether `var` is a variable of one cell by its head, so that with `fields` on a dot after it reads through what it holds: no global, and no value held in place.
// ⚠ The read-back holds the tree by the same rule, a load through such a name as `x.f_N` and
// its own bytes as `(&x)->f_N`: a change here is a change there.
pub(super) fn reads_through(head: &Head, var: Var) -> bool {
    if matches!(var, Var::Global { .. }) {
        return false;
    }
    match head.vars.get(&var) {
        None => true,
        Some(info) => {
            let several = matches!(
                info.kind,
                Kind::Vector | Kind::Handle | Kind::Aggregate(_) | Kind::Value { .. }
            );
            info.width == Width::Cell && !several
        }
    }
}

/// Whether `e` holds a one-cell reference or address that with `fields` on is read through with a dot rather than `->`.
// ⚠ The read-back holds the tree by the same rule: a change here changes both `print.rs` and `reparse.rs`.
pub(super) fn reads_through_expr(head: &Head, project: &Project, e: &Expr) -> bool {
    match bits(e) {
        Expr::Var(Var::Global {
            program,
            offset,
            statics,
        }) => {
            let info = project.programs.get(program);
            let stated = info.and_then(|info| match statics {
                true => info.statics.get(offset),
                false => info.globals.get(offset),
            });
            let cell = project.cell(*program, *offset, *statics);
            let seen = cell.filter(|cell| cell.bytes == 8).map(|cell| &cell.kind);
            stated
                .or(seen)
                .is_some_and(|kind| reference(kind) || *kind == Kind::Pointer)
        }
        Expr::Var(var) => reads_through(head, *var),
        Expr::NewObject(_) => true,
        Expr::Call {
            callee: Callee::Intrinsic { name, .. },
            ..
        } => name == "array_get_u64" || name.starts_with("try_cast<") || name.starts_with("cast<"),
        Expr::Sugar {
            kind: ExprSugar::Method | ExprSugar::Property,
            e: inner,
        } => reads_through_expr(head, project, inner),
        _ => false,
    }
}

/// The integer scalar type wide enough to hold every `switch` case label in `labels`.
pub(super) fn switch_scalar(labels: &[i64]) -> Scalar {
    if labels
        .iter()
        .any(|&v| v < i64::from(i32::MIN) || v > i64::from(u32::MAX))
    {
        Scalar::I64
    } else if labels.iter().any(|&v| v > i64::from(i32::MAX)) {
        Scalar::U32
    } else {
        Scalar::I32
    }
}

/// The C# keyword for a script enum's underlying integer kind.
pub(super) fn enum_underlying_keyword(kind: &Kind) -> &'static str {
    match kind {
        Kind::I8 => "sbyte",
        Kind::U8 => "byte",
        Kind::I16 => "short",
        Kind::U16 => "ushort",
        Kind::I32 => "int",
        Kind::U32 => "uint",
        Kind::I64 => "long",
        Kind::U64 => "ulong",
        _ => "int",
    }
}

/// A 1-byte or 2-byte constant formatted without a redundant `(byte)`/`(sbyte)`/`(ushort)`/`(short)` cast when the destination is declared of `kind` and `bytes`.
pub(super) fn narrow_const_for_kind(kind: &Kind, bytes: u32, value: &Expr) -> Option<String> {
    if bytes > 2 {
        return None;
    }
    let c = spell::folded(bits(value))?;
    if !(c.kind.is_integer() || c.kind == Kind::Unknown) {
        return None;
    }
    let low = c.bits & ((1u64 << (bytes * 8)) - 1);
    match (kind, bytes) {
        (Kind::Bool, 1) if low <= 1 => Some((low == 1).to_string()),
        (Kind::U8, 1) => Some(low.to_string()),
        (Kind::I8, 1) => Some((low as u8 as i8).to_string()),
        (Kind::U16, 2) => Some(low.to_string()),
        (Kind::I16, 2) => Some((low as u16 as i16).to_string()),
        (Kind::Unknown, 1 | 2) => Some(low.to_string()),
        _ => None,
    }
}

/// Whether `addr` is a base expression `field_store` writes a field assignment through (under 64-bit casts).
// ⚠ Shared with `reparse.rs` so both sides accept the exact same field store bases.
pub(super) fn field_store_addr(addr: &Expr) -> bool {
    match bits(addr) {
        Expr::Var(_)
        | Expr::AddrOf { cell: 0, .. }
        | Expr::NewObject(_)
        | Expr::Sugar {
            kind: ExprSugar::Field { .. } | ExprSugar::Method | ExprSugar::Property,
            ..
        } => true,
        Expr::Call { callee, .. } => match callee {
            Callee::Local { .. } | Callee::Import { .. } | Callee::Virtual { .. } => true,
            Callee::Intrinsic { name, .. } => {
                name == "array_get_u64"
                    || name == "array_element_address"
                    || name.starts_with("try_cast<")
                    || name.starts_with("cast<")
            }
            _ => false,
        },
        _ => false,
    }
}

/// Whether a value of `kind` is a reference: to an object, a string or an array.
fn reference(kind: &Kind) -> bool {
    matches!(kind, Kind::Object(_) | Kind::String | Kind::Array(_))
}

/// Whether `kind` is a 1-cell type eligible for C# cast coercion (never multi-cell `CellsN`/`Vector3`/`Handle`/multi-cell `Value`).
fn is_one_cell_kind(kind: &Kind) -> bool {
    match kind {
        Kind::Aggregate(_) | Kind::Vector | Kind::Handle => false,
        Kind::Value { cells, .. } => *cells == 1,
        _ => true,
    }
}

/// Whether `kind` is a delegate type spelled `ScriptDelegate` in true C#.
fn is_delegate_kind(kind: &Kind, names: &Names) -> bool {
    matches!(
        kind,
        Kind::Object(name)
            if matches!(
                names.listed_type(name).unwrap_or(name.as_str()),
                "System.Delegate" | "System.MulticastDelegate"
            )
    )
}

/// Whether `callee` is a .NET value-type builtin method whose first argument may be `&var` in IR and prints as `var.Method(...)`.
pub(super) fn is_value_builtin(callee: &Callee) -> bool {
    let Callee::Builtin { path, .. } = callee else {
        return false;
    };
    let Some((owner, _)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(
        owner,
        "System.Int32"
            | "System.UInt32"
            | "System.Int64"
            | "System.UInt64"
            | "System.Single"
            | "System.Double"
            | "System.Int16"
            | "System.UInt16"
            | "System.Byte"
            | "System.SByte"
            | "System.Boolean"
            | "System.Char"
            | "System.Guid"
    )
}

/// Formats `~c` with unsigned suffix `U` or `UL`, using hex for large values and respecting 32-bit bounds for `U`.
fn unsigned_complement_literal(c: &Const, suffix: &str) -> Option<String> {
    if suffix == "U" {
        if (c.bits as i64) < 0 || c.bits > u64::from(u32::MAX) {
            return None;
        }
    } else if c.kind == Kind::I32 && (c.bits as i32) < 0 {
        return None;
    }
    if c.bits <= 0x1_0000 {
        Some(format!("~{}{suffix}", c.bits))
    } else {
        Some(format!("~0x{:X}{suffix}", c.bits))
    }
}

/// Whether `e` folds to a negative constant (including `~const` or `-const`), which C# refuses to cast to `ulong` without `unchecked(...)`.
fn is_negative_const(e: &Expr) -> bool {
    match bits(e) {
        Expr::Const(c) => {
            (c.kind == Kind::I32 && (c.bits as i32) < 0)
                || (matches!(c.kind, Kind::I64 | Kind::Unknown) && (c.bits as i64) < 0)
        }
        Expr::Unary {
            op: UnOp::BitNot,
            e: inner,
        } => {
            spell::folded(bits(inner)).is_some_and(|c| c.kind.is_integer() && !(c.bits as i64) < 0)
        }
        Expr::Unary {
            op: UnOp::Neg,
            e: inner,
        } => spell::folded(bits(inner)).is_some_and(|c| c.kind.is_integer() && (c.bits as i64) > 0),
        _ => false,
    }
}

/// Whether `body` indexes `target` as a multi-cell aggregate (`target[i]` or `&target[i]` with `i > 0`).
fn var_cell_indexed(body: &[tree::Stmt], target: Var) -> bool {
    let mut found = false;
    tree::each_expr(body, &mut |top| {
        if found {
            return;
        }
        top.walk(&mut |node| match node {
            Expr::Cell { base, .. } if matches!(bits(base), Expr::Var(v) if *v == target) => {
                found = true;
            }
            Expr::AddrOf { var, cell } if *var == target && *cell > 0 => {
                found = true;
            }
            _ => {}
        });
    });
    found
}

/// Whether a `ZeroBytes` of `bytes` bytes at `var` clears every byte of `var`: whole cell count, or in true C# with `kinds` on, the exact byte size of a `Vector3`, value type, or one-cell scalar.
pub(super) fn clear_matches_var(
    head: &Head,
    project: Option<&Project>,
    var: Var,
    bytes: u32,
) -> bool {
    if flat_cells(&Expr::Var(var), head)
        .is_some_and(|cells| u64::from(bytes) == u64::from(cells) * 8)
    {
        return true;
    }
    let Some(info) = head.vars.get(&var) else {
        return false;
    };
    match &info.kind {
        Kind::Vector => bytes == 12,
        Kind::Value { ty, .. } => project
            .and_then(|p| TypeKey::of_name(ty).and_then(|key| p.types.get(&key)))
            .is_some_and(|facts| facts.byte_size > 0 && facts.byte_size == bytes),
        kind if info.width == Width::Cell => kind_bytes(kind) == Some(bytes),
        _ => false,
    }
}

/// The variable a clear empties whole: `zero_bytes(&x, n)` where `n` is every byte of `x`.
fn whole_clear(s: &Stmt, head: &Head, project: Option<&Project>, typed: bool) -> Option<Var> {
    let Stmt::ZeroBytes {
        addr: Expr::AddrOf { var, cell: 0 },
        bytes,
    } = s
    else {
        return None;
    };
    let matches = match typed {
        true => clear_matches_var(head, project, *var, *bytes),
        false => flat_cells(&Expr::Var(*var), head)
            .is_some_and(|cells| u64::from(*bytes) == u64::from(cells) * 8),
    };
    matches.then_some(*var)
}

/// The address `addr` is, where a load or a store of `bytes` bytes at `offset` through it reaches only bytes of the variable whose address it is.
fn own_access(addr: &Expr, offset: u32, bytes: u32, head: &Head) -> Option<*const Expr> {
    let Expr::AddrOf { var, cell } = addr else {
        return None;
    };
    let cells = flat_cells(&Expr::Var(*var), head)?;
    let end = u64::from(*cell) * 8 + u64::from(offset) + u64::from(bytes);
    (end <= u64::from(cells) * 8).then(|| std::ptr::from_ref(addr))
}

/// The address a statement stores to, clears or steps the bytes of a variable through, where it reaches only that variable's bytes.
fn stored_place(s: &Stmt, head: &Head) -> Option<*const Expr> {
    match s {
        Stmt::Store {
            kind, addr, offset, ..
        } => own_access(addr, *offset, kind.bytes(), head),
        Stmt::StoreBytes {
            addr,
            offset,
            bytes,
            ..
        } => own_access(addr, *offset, *bytes, head),
        Stmt::ZeroBytes { addr, bytes } => own_access(addr, 0, *bytes, head),
        Stmt::StepI32 { addr, offset, .. } => own_access(addr, *offset, 4, head),
        _ => None,
    }
}

/// Where the readable form declares the variables of a body.
struct Placement {
    /// The assignments that declare their target: its first mention, in the block that holds every other.
    sites: HashSet<*const Stmt>,
    /// The variables declared at the top of the function, where a cell starts as zero.
    hoisted: BTreeSet<Var>,
}

/// What the walk has seen of one variable.
struct Seen {
    /// The assignment that mentions it first, where it is an assignment that does.
    site: Option<*const Stmt>,
    first_block: u32,
    first: u32,
    last: u32,
    /// The innermost block that holds every mention.
    within: u32,
    addressed: bool,
}

/// One mention of a variable: its block, the assignment where it is one that may declare, and its position.
type Mention = (u32, Option<*const Stmt>, u32);

/// One step of the walk over a body.
enum Visit<'b> {
    Block(&'b [tree::Stmt], u32),
    /// A section of a switch, in its block, entered at its label from the switch at the position given.
    Section(&'b [tree::Stmt], u32, u32),
    /// What a `do`'s condition reads, after its body.
    Reads(&'b Expr, u32),
    /// A `for`'s step, after its body.
    Step(&'b Stmt, u32),
}

#[derive(Default)]
struct Placer<'h> {
    /// The function's head, where a clear of a whole variable is written as its assignment.
    head: Option<&'h Head>,
    /// The project layouts, for sizing value types cleared by `ZeroBytes`.
    project: Option<&'h Project>,
    /// Whether `kinds` is on so `clear_matches_var` recognizes typed byte sizes.
    typed: bool,
    /// The parent and the depth of each block; block 0 is the function's.
    blocks: Vec<(u32, u32)>,
    seen: BTreeMap<Var, Seen>,
    /// Every mention of each variable: its block, the assignment where it is one that may declare, and its position.
    mentions: BTreeMap<Var, Vec<Mention>>,
    /// The positions of the labels, rising.
    labels: Vec<u32>,
    /// The position of each switch section's label and of the switch that enters it, rising.
    sections: Vec<(u32, u32)>,
    /// The position of what is being walked, counted in source order.
    at: u32,
}

impl Placer<'_> {
    fn child(&mut self, parent: u32) -> u32 {
        let depth = self.blocks[parent as usize].1 + 1;
        self.blocks.push((parent, depth));
        (self.blocks.len() - 1) as u32
    }

    /// The block just inside `outer` that holds `block`, where `outer` holds it and is not it.
    fn below(&self, mut block: u32, outer: u32) -> Option<u32> {
        while block != 0 {
            let (above, _) = self.blocks[block as usize];
            if above == outer {
                return Some(block);
            }
            block = above;
        }
        None
    }

    /// Whether a jump to a label between `first` and `last` may go round what stands at `first`.
    fn jumped(&self, first: u32, last: u32) -> bool {
        let next = self.labels.partition_point(|label| *label <= first);
        let label = (self.labels.get(next)).is_some_and(|label| *label <= last);
        // A section is entered from its switch alone: what stands before the switch ran first.
        let next = self.sections.partition_point(|(label, _)| *label <= first);
        let section = (self.sections[next..].iter())
            .take_while(|(label, _)| *label <= last)
            .any(|(_, switch)| *switch < first);
        label || section
    }

    /// The assignments that declare a variable once in each block just inside the one that holds every mention, where no mention stands in that one itself and each such block's first mention is an assignment in the block that holds the rest of its mentions.
    // ⚠ Each declaration then starts what the variable holds there: no value reaches one block
    // from another, as the blocks are siblings and each is entered at its assignment.
    fn split(&self, var: Var, within: u32) -> Option<Vec<*const Stmt>> {
        let mentions = self.mentions.get(&var)?;
        let mut parts: BTreeMap<u32, Vec<Mention>> = BTreeMap::new();
        for mention in mentions {
            let part = self.below(mention.0, within)?;
            parts.entry(part).or_default().push(*mention);
        }
        if parts.len() < 2 {
            return None;
        }
        let mut sites = Vec::with_capacity(parts.len());
        for part in parts.values() {
            let (first_block, site, first) = *part.first()?;
            let last = part.last()?.2;
            let common =
                (part.iter()).fold(first_block, |held, mention| self.common(held, mention.0));
            if common != first_block || self.jumped(first, last) {
                return None;
            }
            sites.push(site?);
        }
        Some(sites)
    }

    /// The innermost block that holds both `a` and `b`.
    fn common(&self, mut a: u32, mut b: u32) -> u32 {
        while a != b {
            let (above_a, depth_a) = self.blocks[a as usize];
            let (above_b, depth_b) = self.blocks[b as usize];
            match depth_a >= depth_b {
                true => a = above_a,
                false => b = above_b,
            }
        }
        a
    }

    fn mention(&mut self, var: Var, block: u32, site: Option<*const Stmt>, addressed: bool) {
        if !matches!(var, Var::Local(_) | Var::Value { .. } | Var::Stack { .. }) {
            return;
        }
        let at = self.at;
        self.mentions
            .entry(var)
            .or_default()
            .push((block, site, at));
        match self.seen.get(&var).map(|seen| seen.within) {
            Some(within) => {
                let within = self.common(within, block);
                if let Some(seen) = self.seen.get_mut(&var) {
                    seen.within = within;
                    seen.last = at;
                    seen.addressed |= addressed;
                }
            }
            None => {
                let seen = Seen {
                    site,
                    first_block: block,
                    first: at,
                    last: at,
                    within: block,
                    addressed,
                };
                self.seen.insert(var, seen);
            }
        }
    }

    fn reads(&mut self, e: &Expr, block: u32) {
        self.reads_beside(e, block, None);
    }

    /// What `e` reads, where `place` is the address the statement it stands in reads or writes its own bytes through.
    // ⚠ An address that is only where a load or a store of the variable's own bytes goes hands
    // the variable to nothing: it is a mention of it, as the variable itself is.
    fn reads_beside(&mut self, e: &Expr, block: u32, place: Option<*const Expr>) {
        let mut own: HashSet<*const Expr> = place.into_iter().collect();
        if let Some(head) = self.head {
            e.walk(&mut |e| match e {
                Expr::Load { ty, addr, offset } => {
                    own.extend(own_access(addr, *offset, ty.bytes(), head));
                }
                Expr::LoadBytes {
                    addr,
                    offset,
                    bytes,
                } => own.extend(own_access(addr, *offset, *bytes, head)),
                _ => {}
            });
        }
        e.walk(&mut |e| match e {
            Expr::Var(var) => self.mention(*var, block, None, false),
            Expr::AddrOf { var, .. } => {
                let handed = !own.contains(&std::ptr::from_ref(e));
                self.mention(*var, block, None, handed);
            }
            _ => {}
        });
    }

    /// A simple statement: what it reads, then what it assigns; `declares` where an assignment standing here may declare its target.
    fn simple(&mut self, s: &Stmt, block: u32, declares: bool) {
        // A clear of a whole variable is written as its assignment, which may declare it.
        if let Some(var) = self
            .head
            .and_then(|head| whole_clear(s, head, self.project, self.typed))
        {
            let site = declares.then(|| std::ptr::from_ref(s));
            self.mention(var, block, site, false);
            return;
        }
        let place = self.head.and_then(|head| stored_place(s, head));
        s.each_expr(&mut |e| self.reads_beside(e, block, place));
        let site = match s {
            Stmt::Assign { .. } if declares => Some(std::ptr::from_ref(s)),
            _ => None,
        };
        for target in s.targets() {
            self.mention(*target, block, site, false);
        }
    }
}

/// The zero a local of the type C# names `ty` starts as, as true C# spells it.
fn zero_of(ty: &str) -> &'static str {
    const NUMBERS: [&str; 12] = [
        "int", "uint", "long", "ulong", "short", "ushort", "byte", "sbyte", "float", "double",
        "nint", "Cell",
    ];
    let bytes = ty
        .strip_prefix("Bytes")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    match ty {
        "bool" => "false",
        _ if NUMBERS.contains(&ty) || bytes => "0",
        _ if ty.ends_with('*') => "null",
        _ => "default",
    }
}

/// The variables of `body` the source level declares at the top of it, as no assignment declares them.
pub(super) fn hoisted_at(
    body: &[tree::Stmt],
    head: &Head,
    project: Option<&Project>,
    typed: bool,
) -> BTreeSet<Var> {
    placement_with(body, false, Some(head), project, typed).hoisted
}

/// The assignments of `body` the source level declares their target at.
pub(super) fn declared_at(body: &[tree::Stmt], head: &Head) -> HashSet<*const Stmt> {
    placement(body, false, Some(head)).sites
}

/// Finds where each variable of `body` is declared.
// A variable is declared at its first assignment when that is its first mention and the block it
// stands in holds every other; else at the top, where a read before any assignment finds zero.
// ⚠ `old` is the form that writes a construct's statements from a copy: there every variable a
// construct mentions is declared at the top.
fn placement(body: &[tree::Stmt], old: bool, head: Option<&Head>) -> Placement {
    placement_with(body, old, head, None, false)
}

/// [`placement`], threading the project and whether `kinds` is on for typed `ZeroBytes` clears.
fn placement_with(
    body: &[tree::Stmt],
    old: bool,
    head: Option<&Head>,
    project: Option<&Project>,
    typed: bool,
) -> Placement {
    let mut placer = Placer {
        head,
        project,
        typed,
        blocks: vec![(0, 0)],
        ..Placer::default()
    };
    let mut work = vec![Visit::Block(body, 0)];
    while let Some(visit) = work.pop() {
        placer.at += 1;
        let (stmts, block) = match visit {
            Visit::Block(stmts, block) => (stmts, block),
            Visit::Section(stmts, block, switch) => {
                placer.sections.push((placer.at, switch));
                (stmts, block)
            }
            Visit::Reads(e, block) => {
                placer.reads(e, block);
                continue;
            }
            Visit::Step(s, block) => {
                placer.simple(s, block, false);
                continue;
            }
        };
        let Some((first, rest)) = stmts.split_first() else {
            continue;
        };
        work.push(Visit::Block(rest, block));
        match first {
            tree::Stmt::Simple(s) => placer.simple(s, block, true),
            tree::Stmt::If { cond, then, els } => {
                placer.reads(cond, block);
                // An `else` that is one `if` prints as `else if`, with no block of its own.
                let other = match els.as_slice() {
                    [tree::Stmt::If { .. }] => block,
                    _ => placer.child(block),
                };
                work.push(Visit::Block(els, other));
                work.push(Visit::Block(then, placer.child(block)));
            }
            tree::Stmt::While { cond, body } => {
                placer.reads(cond, block);
                work.push(Visit::Block(body, placer.child(block)));
            }
            tree::Stmt::DoWhile { body, cond } => {
                work.push(Visit::Reads(cond, block));
                work.push(Visit::Block(body, placer.child(block)));
            }
            tree::Stmt::For {
                init,
                cond,
                step,
                body,
            } => {
                // What the head declares is the loop's own: the head is a block around the body.
                let head = placer.child(block);
                if let Some(init) = init.as_deref() {
                    placer.simple(init, head, true);
                }
                if let Some(cond) = cond {
                    placer.reads(cond, head);
                }
                if let Some(step) = step.as_deref() {
                    work.push(Visit::Step(step, head));
                }
                work.push(Visit::Block(body, placer.child(head)));
            }
            tree::Stmt::Switch { value, cases } => {
                placer.reads(value, block);
                // ⚠ C# holds every section of a switch in the one block: a name two sections
                // declare is declared twice. Each section is entered at its label, never at the
                // block's top, so what one section assigns is no declaration another reads.
                let sections = placer.child(block);
                let switch = placer.at;
                for case in cases.iter().rev() {
                    work.push(Visit::Section(&case.body, sections, switch));
                }
            }
            tree::Stmt::Return(Some(value)) => placer.reads(value, block),
            tree::Stmt::Label(_) => placer.labels.push(placer.at),
            tree::Stmt::Sugar(sugar) if old => placer.construct(sugar, block),
            tree::Stmt::Sugar(sugar) => match &**sugar {
                // A group is simple statements side by side in this block, written from
                // where the tree holds them in either form: each may declare its target.
                tree::Sugar::Group { parts, .. } => {
                    for s in parts {
                        placer.simple(s, block, true);
                    }
                }
                // A `foreach` declares its item, as a `for` does what its head assigns; the
                // loop it stands for is written from the same parts, so the item's assignment
                // may declare in that form too.
                tree::Sugar::Foreach {
                    setup,
                    cond,
                    item,
                    body,
                    step,
                    after,
                } => {
                    for s in setup {
                        placer.simple(s, block, false);
                    }
                    let head = placer.child(block);
                    placer.reads(cond, head);
                    placer.simple(item, head, true);
                    // Pushed last to first: the body, the step, then what follows the loop.
                    work.push(Visit::Block(after, block));
                    if let Some(step) = step.as_deref() {
                        work.push(Visit::Step(step, head));
                    }
                    work.push(Visit::Block(body, placer.child(head)));
                }
                // The local function's body is a block of its own, and so is what its call runs.
                tree::Sugar::Inlined {
                    test, helper, rest, ..
                } => {
                    if let Some(test) = test {
                        placer.reads(test, block);
                    }
                    let inside = placer.child(block);
                    work.push(Visit::Block(rest, placer.child(block)));
                    work.push(Visit::Block(helper, inside));
                }
                tree::Sugar::Tail { tail, .. } => {
                    work.push(Visit::Block(tail, placer.child(block)));
                }
                // The enumerator and the list are written nowhere: no declaration of them.
                tree::Sugar::InlinedForeach { item, body, .. } => {
                    let head = placer.child(block);
                    let site = Some(std::ptr::from_ref::<Stmt>(item));
                    for target in item.targets() {
                        placer.mention(*target, head, site, false);
                    }
                    work.push(Visit::Block(body, placer.child(head)));
                }
                // What any other construct holds is declared at the top: its statements may
                // be written from a copy, and it may hold a label a jump goes round to.
                _ => placer.construct(sugar, block),
            },
            tree::Stmt::Return(None)
            | tree::Stmt::Break
            | tree::Stmt::Continue
            | tree::Stmt::Goto(_)
            | tree::Stmt::Unreachable => {}
        }
    }

    let mut placement = Placement {
        sites: HashSet::new(),
        hoisted: BTreeSet::new(),
    };
    for (var, seen) in &placer.seen {
        // ⚠ A jump to a label after the assignment may have gone round it.
        let jumped = placer.jumped(seen.first, seen.last);
        // The address of a local can be read through before the local is assigned.
        let exposed = seen.addressed && matches!(var, Var::Local(_));
        match seen.site {
            Some(site) if seen.within == seen.first_block && !jumped && !exposed => {
                placement.sites.insert(site);
            }
            _ => match placer.split(*var, seen.within).filter(|_| !exposed) {
                Some(sites) => placement.sites.extend(sites),
                None => {
                    placement.hoisted.insert(*var);
                }
            },
        }
    }
    placement
}

impl Placer<'_> {
    /// What a construct holds, none of it a place to declare: every variable it mentions is declared at the top.
    fn construct(&mut self, sugar: &tree::Sugar, block: u32) {
        let parts = sugar.parts();
        for s in parts.simples {
            self.simple(s, block, false);
        }
        for e in parts.exprs {
            self.reads(e, block);
        }
        for body in parts.bodies {
            tree::each_simple(body, &mut |s| self.simple(s, block, false));
            tree::each_expr(body, &mut |e| self.reads(e, block));
        }
        self.labels.push(self.at);
    }
}

/// `text` in parentheses where it binds less tightly than `min`.
/// How tightly what a cast to `ty` stands before must bind: a type no keyword names reads as a name in parentheses, so that `(T)*p` would read as a product and `(T)-x` as a difference.
pub(super) fn cast_operand(ty: &str) -> u8 {
    const KEYWORDS: [&str; 17] = [
        "bool", "byte", "sbyte", "char", "decimal", "double", "float", "int", "uint", "long",
        "ulong", "object", "short", "ushort", "string", "nint", "nuint",
    ];
    match KEYWORDS.contains(&ty) {
        true => UNARY,
        false => POSTFIX,
    }
}

/// `text`, which binds at `binds`, as what a cast to `ty` stands before: in parentheses only where C# would not read the two as one cast.
// ⚠ C# reads `(T)` as a cast of any type before `(`, `!` and `~`, so a cast, a negation or a
// complement needs none there; before `-`, `*` or `&` only a keyword's cast is one.
pub(super) fn cast_wrap(ty: &str, text: String, binds: u8) -> String {
    let opens = text.starts_with('(') || text.starts_with('!') || text.starts_with('~');
    match binds == UNARY && opens {
        true => text,
        false => wrap(text, binds, cast_operand(ty)),
    }
}

fn wrap(text: String, binds: u8, min: u8) -> String {
    match binds < min {
        true => format!("({text})"),
        false => text,
    }
}

/// `e` without the 64-bit readings around it, which change no bit of a cell.
fn bits(e: &Expr) -> &Expr {
    let mut e = e;
    while let Expr::Cast {
        to: Scalar::I64 | Scalar::U64,
        e: inner,
    } = e
    {
        e = &**inner;
    }
    e
}

/// `e` without the integer readings around it.
fn unread(e: &Expr) -> &Expr {
    let mut e = e;
    while let Expr::Cast { to, e: inner } = e {
        if to.kind().is_float() {
            break;
        }
        e = &**inner;
    }
    e
}

/// Whether `e` yields 0 or 1 and nothing else by its own form: a truth, a negation, a comparison, `&&` or `||`.
fn yields_truth(e: &Expr) -> bool {
    match e {
        Expr::Truth(_) | Expr::Unary { op: UnOp::Not, .. } => true,
        Expr::Binary { op, .. } => op.is_logical(),
        _ => false,
    }
}

/// The variable a store of `bytes` bytes at `offset` through `addr` writes the whole of as true C# declares it, where the source level writes the store `x = value`: fewer bytes than a cell at the start of a variable of one cell whose declared kind is that wide, and for a `bool` a value of 0 or 1.
// ⚠ C# holds no byte of such a variable that the store leaves: the kind the kinds pass declares
// is the proof. A truth is only a constant whose low byte is 0 or 1, or what yields 0 or 1 alone.
pub(super) fn whole_store(
    head: &Head,
    options: &Options,
    addr: &Expr,
    offset: u32,
    bytes: u32,
    value: &Expr,
) -> Option<Var> {
    let Expr::AddrOf { var, cell: 0 } = addr else {
        return None;
    };
    let on = true_csharp(options) && options.on(Pass::Kinds) && options.on(Pass::Fields);
    if !on || offset != 0 || bytes >= 8 || !reads_through(head, *var) {
        return None;
    }
    let declared = &head.vars.get(var)?.kind;
    if kind_bytes(declared) != Some(bytes) {
        return None;
    }
    let truth = match spell::folded(bits(value)) {
        Some(c) => (c.bits & 0xFF) <= 1,
        None => yields_truth(unread(value)),
    };
    (*declared != Kind::Bool || truth).then_some(*var)
}

/// The declared kind of the array expression in `array_element_address(array, index)`: a variable's kind or a typed field's kind.
fn element_array_kind<'a>(head: &'a Head, project: &'a Project, addr: &Expr) -> Option<&'a Kind> {
    let Expr::Call {
        callee: Callee::Intrinsic { name, .. },
        args,
        ..
    } = addr
    else {
        return None;
    };
    let [array, _] = args.as_slice() else {
        return None;
    };
    if name != "array_element_address" {
        return None;
    }
    match array {
        Expr::Var(var) => head.vars.get(var).map(|info| &info.kind),
        Expr::Sugar {
            kind: ExprSugar::Field { owner },
            e,
        } => match &**e {
            Expr::Load { offset, .. } => project.field(*owner, *offset).map(|f| &f.kind),
            _ => None,
        },
        _ => None,
    }
}

/// The script value type `addr` is the address of an element of: `addr` is `array_element_address(a, i)` of a variable or field typed as an array of values of that type.
// ⚠ By the declared kind alone, as the fields pass reads it: an array of references holds a
// reference at the address, whose field `a[i].f_N` would read through it.
pub(super) fn element_type(head: &Head, project: &Project, addr: &Expr) -> Option<TypeKey> {
    let kind = element_array_kind(head, project, addr)?;
    layouts::element_of(project, kind)
}

/// Whether an access of `bytes` bytes at byte `offset` from `addr` lies in one element of an array of values held in place and is less than all of it, where the source level writes it the element's field in place: `a[i].f_8`.
pub(super) fn in_element(
    head: &Head,
    project: &Project,
    addr: &Expr,
    offset: u64,
    bytes: u32,
) -> bool {
    let Ok(offset) = u32::try_from(offset) else {
        return false;
    };
    if let Some(ty) = element_type(head, project, addr) {
        return layouts::within_element(project, ty, offset, bytes);
    }
    let Some(Kind::Array(of)) = element_array_kind(head, project, addr) else {
        return false;
    };
    let total = match &**of {
        Kind::Aggregate(cells) => cells.saturating_mul(8),
        Kind::Vector | Kind::Handle => 16,
        _ => return false,
    };
    let end = u64::from(offset) + u64::from(bytes);
    bytes > 0 && bytes < total && end <= u64::from(total)
}

/// Whether `e` is a constant with no bit set, under any reading of it.
fn is_zero(e: &Expr) -> bool {
    let mut e = e;
    while let Expr::Cast { e: inner, .. } | Expr::Truth(inner) = e {
        e = &**inner;
    }
    matches!(e, Expr::Const(c) if c.bits == 0)
}

/// The field of an enum `value` reads whole: the enum, the address the field is read through, the type that declares the field and its offset; `None` for anything else.
// ⚠ Every reading over the field must keep every bit of it: one of fewer bits is another value.
fn enum_field<'e>(project: &Project, value: &'e Expr) -> Option<(TypeKey, &'e Expr, TypeKey, u32)> {
    let mut e = value;
    let mut narrowest = 8;
    let (owner, load) = loop {
        match e {
            Expr::Sugar {
                kind: ExprSugar::Field { owner },
                e: inner,
            } => break (*owner, &**inner),
            Expr::Cast { to, e: inner } if to.kind().is_integer() => {
                narrowest = narrowest.min(to.bytes());
                e = &**inner;
            }
            _ => return None,
        }
    };
    let Expr::Load { ty, addr, offset } = load else {
        return None;
    };
    let field = project.field(owner, *offset)?;
    let Kind::Value { ty: name, .. } = &field.kind else {
        return None;
    };
    let key = TypeKey::of_name(name)?;
    let of = crate::project::types::enumeration(project, key)?;
    let bytes = ty.bytes();
    let whole = field.bytes == bytes && of.bytes == bytes && narrowest >= bytes;
    (ty.kind().is_integer() && whole).then_some((key, &**addr, owner, *offset))
}

/// `e` without the integer readings over it that are as wide as the value under them or wider: each is zero exactly where that value is.
// ⚠ Only for a test against zero: as an operand a reading of 32 bits is what makes C# work
// in 32 bits.
fn zero_read(e: &Expr) -> &Expr {
    let mut e = e;
    while let Expr::Cast { to, e: inner } = e {
        let within = held_bytes(inner).is_some_and(|bytes| bytes <= to.bytes());
        if !to.kind().is_integer() || !within {
            break;
        }
        e = &**inner;
    }
    e
}

/// The bytes the form of `e` alone holds its value to, widened in its cell: a load, a reading or an element of an integer type, and bytes taken out of a value.
fn held_bytes(e: &Expr) -> Option<u32> {
    match e {
        Expr::Load { ty, .. } | Expr::Cast { to: ty, .. } if ty.kind().is_integer() => {
            Some(ty.bytes())
        }
        Expr::ExtractBytes { bytes, .. } => Some(*bytes),
        Expr::Sugar { e: inner, .. } => held_bytes(inner),
        Expr::Call {
            callee: Callee::Intrinsic { name, .. },
            args,
            ..
        } if args.len() == 2 => {
            let element = name.strip_prefix("array_get_").and_then(Scalar::from_name);
            element
                .filter(|ty| ty.kind().is_integer())
                .map(Scalar::bytes)
        }
        _ => None,
    }
}

/// The comparison that holds exactly when `op` does not, for operands that always compare.
fn flipped(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Ge,
        BinOp::Le => BinOp::Gt,
        BinOp::Gt => BinOp::Le,
        BinOp::Ge => BinOp::Lt,
        BinOp::Eq => BinOp::Ne,
        BinOp::Ne => BinOp::Eq,
        other => other,
    }
}

/// `++` or `--` where `value` is `target` one up or down in 32 bits, which is how a listing's step reads.
fn step_of(target: Var, value: &Expr) -> Option<&'static str> {
    let Expr::Binary {
        op,
        at: Kind::I32,
        l,
        r,
    } = value
    else {
        return None;
    };
    let mut stepped = &**l;
    while let Expr::Cast {
        to: Scalar::I32,
        e: inner,
    } = stepped
    {
        stepped = &**inner;
    }
    let one = matches!(&**r, Expr::Const(c) if c.bits == 1);
    let itself = matches!(stepped, Expr::Var(var) if *var == target);
    match (op, one && itself) {
        (BinOp::Add, true) => Some("++"),
        (BinOp::Sub, true) => Some("--"),
        _ => None,
    }
}

/// The constant `as_T(c)` is: the low bits of `c` read as `to`.
fn reread(to: Scalar, c: &Const) -> Const {
    let bits = match to {
        Scalar::I8 => c.bits as i8 as i64 as u64,
        Scalar::U8 => u64::from(c.bits as u8),
        Scalar::I16 => c.bits as i16 as i64 as u64,
        Scalar::U16 => u64::from(c.bits as u16),
        Scalar::I32 => c.bits as i32 as i64 as u64,
        Scalar::U32 | Scalar::F32 => u64::from(c.bits as u32),
        Scalar::I64 | Scalar::U64 | Scalar::F64 => c.bits,
    };
    // A kind that says what the constant means, a hash or a truth, outlives a change of width.
    let numeric = c.kind.is_integer() || c.kind.is_float() || c.kind == Kind::Unknown;
    let kind = match numeric {
        true => to.kind(),
        false => c.kind.clone(),
    };
    Const { bits, kind }
}

/// A constant's readable text and the strength it binds at: a sign in front makes it a unary expression.
fn constant(c: &Const) -> (String, u8) {
    let text = readable_const(c);
    let binds = match text.starts_with('-') || text.starts_with('(') {
        true => UNARY,
        false => POSTFIX,
    };
    (text, binds)
}

/// The bytes a value of `kind` fills, `None` where the kind does not say.
fn kind_bytes(kind: &Kind) -> Option<u32> {
    match kind {
        Kind::Bool | Kind::I8 | Kind::U8 => Some(1),
        Kind::I16 | Kind::U16 => Some(2),
        Kind::I32 | Kind::U32 | Kind::F32 | Kind::Hash => Some(4),
        Kind::I64 | Kind::U64 | Kind::F64 | Kind::Pointer | Kind::Object(_) | Kind::String => {
            Some(8)
        }
        Kind::Array(_) => Some(8),
        Kind::Unknown | Kind::Vector | Kind::Handle | Kind::Aggregate(_) | Kind::Value { .. } => {
            None
        }
    }
}

/// The bytes an element of an array of `kind` takes in the array, where the kind states them.
fn element_bytes(kind: &Kind) -> Option<u32> {
    match kind {
        Kind::Vector | Kind::Handle => Some(16),
        Kind::Aggregate(cells) | Kind::Value { cells, .. } => cells.checked_mul(8),
        scalar => kind_bytes(scalar),
    }
}

/// A name the listing states in a string: as it stands where it is one, quoted where it is not.
fn spelled_name(text: &str) -> String {
    let spelled = |c: char| c.is_ascii_alphanumeric() || "_.<>,`[]".contains(c);
    // The arguments of a generic type stand a comma and a space apart.
    let joined = text.replace(", ", ",");
    match !text.is_empty() && joined.chars().all(spelled) {
        true => text.to_owned(),
        false => quoted(text),
    }
}

fn push_indent(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push_str("    ");
    }
}

/// The declaration classes of the wrappers `declared` holds, nested as their paths say.
fn declarations(out: &mut String, declared: &BTreeMap<String, Wrapper>) {
    let mut open: Vec<&str> = Vec::new();
    for (path, wrapper) in declared {
        let mut classes: Vec<&str> = path.split('.').collect();
        let Some(member) = classes.pop() else {
            continue;
        };
        let shared = open
            .iter()
            .zip(classes.iter())
            .take_while(|(a, b)| a == b)
            .count();
        while open.len() > shared {
            open.pop();
            push_indent(out, open.len() + 1);
            out.push_str("}\n");
        }
        for class in classes.iter().skip(shared).copied() {
            push_indent(out, open.len() + 1);
            let _ = writeln!(out, "public static class {class}");
            push_indent(out, open.len() + 1);
            out.push_str("{\n");
            open.push(class);
        }
        push_indent(out, open.len() + 1);
        out.push_str(&member_text(member, wrapper));
        out.push('\n');
    }
    while open.pop().is_some() {
        push_indent(out, open.len() + 1);
        out.push_str("}\n");
    }
}

/// One wrapper as the listing declares it.
fn member_text(member: &str, wrapper: &Wrapper) -> String {
    let returns = wrapper.returns;
    let params: Vec<String> = (0..wrapper.params)
        .map(|n| format!("VmValue p{n}"))
        .collect();
    let params = params.join(", ");
    let mut passed = String::new();
    for n in 0..wrapper.params {
        let _ = write!(passed, ", p{n}");
    }
    let (ty, cell) = match returns {
        0 => ("void", ""),
        1 => ("VmValue", "[0]"),
        _ => ("VmValues", ""),
    };
    let call = match &wrapper.target {
        Target::NewArray { ty, .. } => {
            let ty = vm_type(ty);
            return format!(
                "public static VmValue {member}({params}) => Vm.NewArray({ty}{passed});"
            );
        }
        Target::Call(Callee::Import { program, at, .. }) => {
            format!("Vm.Script(0x{program:08X}U, 0x{at:06X}, {returns}{passed})")
        }
        Target::Call(Callee::Native { hash, rva, .. }) => {
            format!("Vm.Native(0x{hash:016X}UL, 0x{rva:08X}U, {returns}{passed})")
        }
        Target::Call(Callee::Builtin { ty, method, .. }) => {
            format!("Vm.Builtin({ty}, {method}, {returns}{passed})")
        }
        Target::Call(Callee::Virtual { ty, slot, .. }) => {
            format!("Vm.Virtual({}, {slot}, {returns}{passed})", quoted(ty))
        }
        Target::Call(Callee::Intrinsic { name, .. } | Callee::Local { name, .. }) => {
            format!("Vm.Intrinsic({}, {returns}{passed})", quoted(name))
        }
    };
    format!("public static {ty} {member}({params}) => {call}{cell};")
}

/// `new VmType(..)` as a listing writes it.
fn vm_type(ty: &VmType) -> String {
    format!(
        "new VmType({}, {}, {}U, 0x{:08X}U)",
        quoted(&ty.name),
        ty.byte_size,
        ty.id,
        ty.flags
    )
}

/// A C# string literal.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04X}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A constant as a C# literal of the type its kind names, so that it reads back as it was.
fn plain_const(c: &Const) -> String {
    match c.kind {
        Kind::Bool => (c.bits != 0).to_string(),
        Kind::I32 => (c.bits as i64).to_string(),
        Kind::U32 => format!("{}U", c.bits),
        Kind::I64 => format!("{}L", c.bits as i64),
        Kind::F32 => {
            let value = c.as_f32();
            let text = format!("{value:?}");
            let read_back = text.parse::<f32>().ok().map(f32::to_bits);
            // A float no literal spells, such as a NaN, keeps its bits.
            match value.is_finite() && read_back == Some(c.bits as u32) {
                true => format!("{text}f"),
                false => format!("float_bits(0x{:08X})", c.bits as u32),
            }
        }
        Kind::F64 => {
            let value = c.as_f64();
            let text = format!("{value:?}");
            let read_back = text.parse::<f64>().ok().map(f64::to_bits);
            // ⚠ No literal spells a double that is not finite: this reads back as a cast of bits.
            match value.is_finite() && read_back == Some(c.bits) {
                true => format!("{text}d"),
                false => format!("as_f64(0x{:016X}UL)", c.bits),
            }
        }
        _ => format!("0x{:X}UL", c.bits),
    }
}

/// A constant by what its kind says it is; a number of no known kind is hex once it is large.
fn readable_const(c: &Const) -> String {
    // ⚠ Sixteen digits that are a negative `int` widened with its sign read as the `int` they
    // are: `(int)0x8E7B3F2C` is the cell `0xFFFFFFFF8E7B3F2C`, bit for bit.
    let widened = |bits: u64| bits >> 32 == 0xFFFF_FFFF && (bits as i32) < -0x1_0000;
    let decimal = |value: i64| match (-0x1_0000..=0x1_0000).contains(&value) {
        true => value.to_string(),
        false if widened(value as u64) => format!("(int)0x{:08X}", value as u32),
        false => format!("0x{:X}", value as u64),
    };
    match c.kind {
        Kind::Bool => (c.bits != 0).to_string(),
        Kind::I8 => (c.bits as i8).to_string(),
        Kind::U8 => (c.bits as u8).to_string(),
        Kind::I16 => (c.bits as i16).to_string(),
        Kind::U16 => (c.bits as u16).to_string(),
        Kind::I32 if (c.bits as i32).unsigned_abs() > 0x1_0000 => {
            format!("0x{:08X}", c.bits as u32)
        }
        Kind::I32 => (c.bits as i32).to_string(),
        Kind::U32 | Kind::Hash if c.bits as u32 > 0x1_0000 => format!("0x{:08X}", c.bits as u32),
        Kind::U32 | Kind::Hash => (c.bits as u32).to_string(),
        Kind::I64 => decimal(c.bits as i64),
        Kind::U64 if widened(c.bits) => format!("(int)0x{:08X}", c.bits as u32),
        Kind::U64 if c.bits > 0x1_0000 => format!("0x{:X}", c.bits),
        Kind::U64 => c.bits.to_string(),
        Kind::F32 if c.as_f32().is_finite() => format!("{:?}f", c.as_f32()),
        Kind::F32 => format!("float_bits(0x{:08X})", c.bits as u32),
        Kind::F64 => format!("{:?}", c.as_f64()),
        // Only zero is ever given a reference's kind.
        Kind::Pointer if c.bits == 0 => "null".to_owned(),
        _ => decimal(c.bits as i64),
    }
}

#[cfg(test)]
mod tests;
