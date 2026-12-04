//! What a decompile is asked for: the level of its output and the passes that run.
//!
//! Every pass and every reconstruction has a name here, so that one can be switched off from the
//! command line and a pass that changes what code does can be found by halving the set.

/// How far the output is taken from the bytecode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// The front end's own form in a listing's syntax: no pass runs.
    Lifted,
    /// Functions of structured statements, with no source construct rebuilt.
    Structured,
    /// Classes with their members, and the source constructs a pass can prove.
    Source,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Lifted, Level::Structured, Level::Source];

    pub fn name(self) -> &'static str {
        match self {
            Level::Lifted => "lifted",
            Level::Structured => "structured",
            Level::Source => "source",
        }
    }

    pub fn from_name(name: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|level| level.name() == name)
    }
}

/// One pass or one reconstruction, by the name that switches it.
// ⚠ In the order of `ALL`: a pass's place in a `PassSet` is its number here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pass {
    Values,
    Escape,
    Forward,
    DeadLoads,
    Constants,
    Coalesce,
    Interproc,
    Aggregates,
    Types,
    Kinds,
    Signs,
    Structure,
    Gotos,
    Names,
    HashText,
    NativeParams,
    RoleNames,
    WideJoins,
    Repeats,
    Fields,
    Classes,
    Receivers,
    Constructors,
    Properties,
    Operators,
    Await,
    Iterators,
    Wait,
    Lambdas,
    LocalFunctions,
    Delegates,
    Events,
    Foreach,
    Using,
    Lock,
    Try,
    For,
    SwitchOn,
    NullOps,
    Compound,
    Concat,
    Initialisers,
    RefOut,
    Nullable,
    Tuples,
    Boxing,
    Conditions,
    Runtime,
    Floats,
    InPlace,
    Tests,
    HashValues,
    NativeTypes,
    Tails,
    Locals,
    AsyncLocals,
    ImpliedCasts,
    SlotNames,
    SlotLikely,
    WidenedInts,
    Enums,
    StatedRoles,
    AcrossNames,
    ShapeNames,
    FilledLocals,
    FieldRefs,
    Inlined,
    CaseBodies,
    ImpliedThis,
    DefaultLast,
    Modifiers,
    DeclaredUsed,
    HeadLay,
    UnsignedComplement,
    TruthOps,
    ZeroInit,
    FileClass,
    ListForeach,
    Accessors,
    ClosureBodies,
    CallKinds,
    FieldLayouts,
    LikelyParams,
}

impl Pass {
    pub const ALL: [Pass; 83] = [
        Pass::Values,
        Pass::Escape,
        Pass::Forward,
        Pass::DeadLoads,
        Pass::Constants,
        Pass::Coalesce,
        Pass::Interproc,
        Pass::Aggregates,
        Pass::Types,
        Pass::Kinds,
        Pass::Signs,
        Pass::Structure,
        Pass::Gotos,
        Pass::Names,
        Pass::HashText,
        Pass::NativeParams,
        Pass::RoleNames,
        Pass::WideJoins,
        Pass::Repeats,
        Pass::Fields,
        Pass::Classes,
        Pass::Receivers,
        Pass::Constructors,
        Pass::Properties,
        Pass::Operators,
        Pass::Await,
        Pass::Iterators,
        Pass::Wait,
        Pass::Lambdas,
        Pass::LocalFunctions,
        Pass::Delegates,
        Pass::Events,
        Pass::Foreach,
        Pass::Using,
        Pass::Lock,
        Pass::Try,
        Pass::For,
        Pass::SwitchOn,
        Pass::NullOps,
        Pass::Compound,
        Pass::Concat,
        Pass::Initialisers,
        Pass::RefOut,
        Pass::Nullable,
        Pass::Tuples,
        Pass::Boxing,
        Pass::Conditions,
        Pass::Runtime,
        Pass::Floats,
        Pass::InPlace,
        Pass::Tests,
        Pass::HashValues,
        Pass::NativeTypes,
        Pass::Tails,
        Pass::Locals,
        Pass::AsyncLocals,
        Pass::ImpliedCasts,
        Pass::SlotNames,
        Pass::SlotLikely,
        Pass::WidenedInts,
        Pass::Enums,
        Pass::StatedRoles,
        Pass::AcrossNames,
        Pass::ShapeNames,
        Pass::FilledLocals,
        Pass::FieldRefs,
        Pass::Inlined,
        Pass::CaseBodies,
        Pass::ImpliedThis,
        Pass::DefaultLast,
        Pass::Modifiers,
        Pass::DeclaredUsed,
        Pass::HeadLay,
        Pass::UnsignedComplement,
        Pass::TruthOps,
        Pass::ZeroInit,
        Pass::FileClass,
        Pass::ListForeach,
        Pass::Accessors,
        Pass::ClosureBodies,
        Pass::CallKinds,
        Pass::FieldLayouts,
        Pass::LikelyParams,
    ];

    /// The four passes `decompile` has always run.
    pub const BASELINE: [Pass; 4] = [Pass::Values, Pass::Types, Pass::Structure, Pass::Names];

    /// The name the command line switches the pass by.
    pub fn name(self) -> &'static str {
        match self {
            Pass::Values => "values",
            Pass::Escape => "escape",
            Pass::Forward => "forward",
            Pass::DeadLoads => "dead-loads",
            Pass::Constants => "constants",
            Pass::Coalesce => "coalesce",
            Pass::Interproc => "interproc",
            Pass::Aggregates => "aggregates",
            Pass::Types => "types",
            Pass::Kinds => "kinds",
            Pass::Signs => "signs",
            Pass::Structure => "structure",
            Pass::Gotos => "gotos",
            Pass::Names => "names",
            Pass::HashText => "hash-text",
            Pass::NativeParams => "native-params",
            Pass::RoleNames => "role-names",
            Pass::WideJoins => "wide-joins",
            Pass::Repeats => "repeats",
            Pass::Fields => "fields",
            Pass::Classes => "classes",
            Pass::Receivers => "receivers",
            Pass::Constructors => "constructors",
            Pass::Properties => "properties",
            Pass::Operators => "operators",
            Pass::Await => "await",
            Pass::Iterators => "iterators",
            Pass::Wait => "wait",
            Pass::Lambdas => "lambdas",
            Pass::LocalFunctions => "local-functions",
            Pass::Delegates => "delegates",
            Pass::Events => "events",
            Pass::Foreach => "foreach",
            Pass::Using => "using",
            Pass::Lock => "lock",
            Pass::Try => "try",
            Pass::For => "for",
            Pass::SwitchOn => "switch-on",
            Pass::NullOps => "null-ops",
            Pass::Compound => "compound",
            Pass::Concat => "concat",
            Pass::Initialisers => "initialisers",
            Pass::RefOut => "ref-out",
            Pass::Nullable => "nullable",
            Pass::Tuples => "tuples",
            Pass::Boxing => "boxing",
            Pass::Conditions => "conditions",
            Pass::Runtime => "runtime",
            Pass::Floats => "floats",
            Pass::InPlace => "in-place",
            Pass::Tests => "tests",
            Pass::HashValues => "hash-values",
            Pass::NativeTypes => "native-types",
            Pass::Tails => "tails",
            Pass::Locals => "locals",
            Pass::AsyncLocals => "async-locals",
            Pass::ImpliedCasts => "implied-casts",
            Pass::SlotNames => "slot-names",
            Pass::SlotLikely => "slot-likely",
            Pass::WidenedInts => "widened-ints",
            Pass::Enums => "enums",
            Pass::StatedRoles => "stated-roles",
            Pass::AcrossNames => "across-names",
            Pass::ShapeNames => "shape-names",
            Pass::FilledLocals => "filled-locals",
            Pass::FieldRefs => "field-refs",
            Pass::Inlined => "inlined",
            Pass::CaseBodies => "case-bodies",
            Pass::ImpliedThis => "implied-this",
            Pass::DefaultLast => "default-last",
            Pass::Modifiers => "modifiers",
            Pass::DeclaredUsed => "declared-used",
            Pass::HeadLay => "head-lay",
            Pass::UnsignedComplement => "unsigned-complement",
            Pass::TruthOps => "truth-ops",
            Pass::ZeroInit => "zero-init",
            Pass::FileClass => "file-class",
            Pass::ListForeach => "list-foreach",
            Pass::Accessors => "accessors",
            Pass::ClosureBodies => "closure-bodies",
            Pass::CallKinds => "call-kinds",
            Pass::FieldLayouts => "field-layouts",
            Pass::LikelyParams => "likely-params",
        }
    }

    pub fn from_name(name: &str) -> Option<Pass> {
        Pass::ALL.into_iter().find(|pass| pass.name() == name)
    }

    /// The lowest level whose output the pass belongs to: a reconstruction of a source construct is `Source`.
    pub fn level(self) -> Level {
        // ⚠ The file's form is the structured level's too, which wrote it before the pass was named.
        match self >= Pass::Fields && self != Pass::FileClass {
            true => Level::Source,
            false => Level::Structured,
        }
    }

    fn bit(self) -> u128 {
        1 << self as u32
    }
}

/// A set of passes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PassSet(u128);

impl PassSet {
    pub fn of(passes: &[Pass]) -> PassSet {
        PassSet(passes.iter().fold(0, |bits, pass| bits | pass.bit()))
    }

    pub fn has(self, pass: Pass) -> bool {
        self.0 & pass.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The passes of the set, in the order of [`Pass::ALL`].
    pub fn iter(self) -> impl Iterator<Item = Pass> {
        Pass::ALL.into_iter().filter(move |pass| self.has(*pass))
    }
}

/// The level of the output and the passes that run for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Options {
    pub level: Level,
    pub passes: PassSet,
}

impl Options {
    /// Every pass that belongs to `level` or to a level below it; none at `Lifted`.
    pub fn at(level: Level) -> Options {
        let passes: Vec<Pass> = Pass::ALL
            .into_iter()
            .filter(|pass| level != Level::Lifted && pass.level() <= level)
            .collect();
        Options {
            level,
            passes: PassSet::of(&passes),
        }
    }

    /// The four first passes at `Structured`: what `decompile` has always run.
    pub fn baseline() -> Options {
        Options {
            level: Level::Structured,
            passes: PassSet::of(&Pass::BASELINE),
        }
    }

    pub fn on(&self, pass: Pass) -> bool {
        self.passes.has(pass)
    }

    /// Whether any of `passes` is on.
    pub fn any(&self, passes: &[Pass]) -> bool {
        passes.iter().any(|pass| self.on(*pass))
    }

    pub fn with(mut self, pass: Pass) -> Options {
        self.passes.0 |= pass.bit();
        self
    }

    pub fn without(mut self, pass: Pass) -> Options {
        self.passes.0 &= !pass.bit();
        self
    }
}

/// The most that can be proved: every pass, at `Source`.
impl Default for Options {
    fn default() -> Options {
        Options::at(Level::Source)
    }
}

impl Pass {
    /// The names no pass reads yet: each is taken wherever a pass is named, and rebuilds nothing.
    // ⚠ Kept by hand: a pass that starts to read one of these names takes it out of here.
    pub const INERT: &'static [Pass] = &[
        Pass::Wait,
        Pass::LocalFunctions,
        Pass::Nullable,
        Pass::Tuples,
        // Read only where a front end states the regions a handler covers, and none does yet.
        Pass::Try,
    ];

    /// Whether any pass reads the name yet.
    pub fn rebuilds(self) -> bool {
        !Pass::INERT.contains(&self)
    }
}

impl Pass {
    /// Whether the pass writes a likely reading, of a value's bits or of its use, which the `exact` profile leaves out.
    pub fn likely(self) -> bool {
        matches!(
            self,
            Pass::Floats
                | Pass::Tests
                | Pass::HashValues
                | Pass::SlotLikely
                | Pass::RoleNames
                | Pass::NativeParams
                | Pass::StatedRoles
                | Pass::AcrossNames
                | Pass::ShapeNames
                | Pass::WidenedInts
                | Pass::LikelyParams
                | Pass::FilledLocals
                | Pass::FieldRefs
                | Pass::Inlined
        )
    }
}

/// Which readings the source level writes: `source` also the likely ones, `exact` only what the code or a list states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Profile {
    Source,
    Exact,
}

impl Profile {
    pub const ALL: [Profile; 2] = [Profile::Source, Profile::Exact];

    pub fn name(self) -> &'static str {
        match self {
            Profile::Source => "source",
            Profile::Exact => "exact",
        }
    }

    pub fn from_name(name: &str) -> Option<Profile> {
        Profile::ALL
            .into_iter()
            .find(|profile| profile.name() == name)
    }
}

impl Options {
    /// These options under `profile`: under `exact`, every pass of a likely reading is off.
    pub fn profiled(self, profile: Profile) -> Options {
        match profile {
            Profile::Source => self,
            Profile::Exact => (Pass::ALL.into_iter())
                .filter(|pass| pass.likely())
                .fold(self, Options::without),
        }
    }

    /// The profile the passes on make: `exact` where no pass of a likely reading is on.
    pub fn profile(&self) -> Profile {
        match self.passes.iter().any(Pass::likely) {
            true => Profile::Source,
            false => Profile::Exact,
        }
    }
}

#[cfg(test)]
mod tests;
