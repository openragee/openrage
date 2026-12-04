use super::*;
use crate::class::Role;
use crate::ir::{
    BinOp, Const, ExprSugar, FunctionKey, Head, Returns, Scalar, Stmt, StoreKind, Var, VarInfo,
    VmType, Width,
};
use crate::listing::Import;
use crate::project::TypeFacts;
use crate::{Names, Options, Project};

const PROGRAM: u32 = 0x1234_ABCD;

fn function(at: u32, params: u32, returns: Returns, body: Vec<tree::Stmt>) -> tree::Function {
    let head = Head {
        program: PROGRAM,
        at,
        name: format!("func_{at:06X}"),
        returns,
        params,
        locals: 0,
        vars: BTreeMap::new(),
        incomplete: None,
        value_types: BTreeMap::new(),
    };
    tree::Function { head, body }
}

fn member(role: Role, is_static: bool, function: tree::Function) -> Method {
    Method {
        function,
        role,
        is_static,
        is_async: false,
        slot: None,
        overrides: false,
    }
}

fn p(n: u32) -> Expr {
    Expr::Var(Var::Param(n))
}

fn load(ty: Scalar, offset: u32) -> Expr {
    Expr::Load {
        ty,
        addr: Box::new(p(0)),
        offset,
    }
}

fn store(kind: StoreKind, offset: u32, value: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Store {
        kind,
        addr: p(0),
        offset,
        value,
    })
}

fn eval(e: Expr) -> tree::Stmt {
    tree::Stmt::Simple(Stmt::Eval(e))
}

fn field(offset: u32, bytes: u32, kind: Kind, is_static: bool) -> Field {
    Field {
        offset,
        bytes,
        kind,
        is_static,
    }
}

fn class(key: u64, kind: ClassKind) -> Class {
    Class {
        key: TypeKey(key),
        kind,
        base: None,
        interfaces: Vec::new(),
        fields: Vec::new(),
        methods: Vec::new(),
        nested: Vec::new(),
    }
}

/// A program of two free functions, a class with every kind of member and a class nested in it, a struct and an enum.
// ⚠ Out of order on purpose: the file's order is by offset and by key, whatever order the unit holds.
fn program() -> Unit {
    let shared = Callee::Import {
        module: "shared".to_owned(),
        name: "func_00A1B2".to_owned(),
        program: 0x0A0B_0C0D,
        at: 0xA1B2,
    };
    let call = Expr::Call {
        callee: shared,
        args: vec![p(0), Expr::Const(Const::f32(15.0))],
        returns: Some(0),
    };
    let free = function(0, 1, Returns::Void, vec![eval(call)]);
    let mut unread = function(0x20, 0, Returns::Void, Vec::new());
    unread.head.incomplete = Some("no code".to_owned());

    let stored = store(StoreKind::I32, 0x8, p(1));
    let mut made = function(0x40, 2, Returns::Void, vec![stored]);
    let mut count = VarInfo::new(Width::Cell);
    count.kind = Kind::I32;
    made.head.vars.insert(Var::Param(1), count);
    let read = Expr::cast(Scalar::I32, p(1));
    let sum = Expr::binary(
        BinOp::Add,
        Expr::cast(Scalar::I32, load(Scalar::I32, 0x8)),
        read,
    );
    let update = function(0x60, 2, Returns::Cell, vec![tree::Stmt::Return(Some(sum))]);
    let got = tree::Stmt::Return(Some(load(Scalar::I32, 0x8)));
    let get = function(0x80, 1, Returns::Cell, vec![got]);
    let kept = store(StoreKind::U64, 0x18, p(1));
    let set = function(0xA0, 2, Returns::Void, vec![kept]);
    let fixed = function(0xC0, 1, Returns::Void, vec![tree::Stmt::Return(None)]);
    let back = Expr::Call {
        callee: Callee::Local {
            at: 0,
            name: "func_000000".to_owned(),
        },
        args: vec![p(0)],
        returns: Some(0),
    };
    let lambda = function(0xE0, 1, Returns::Void, vec![eval(back)]);

    let mut closure = class(0xBB, ClassKind::Closure);
    closure.fields = vec![field(0x8, 8, Kind::Unknown, false)];
    closure.methods = vec![member(Role::Lambda, false, lambda)];
    let mut overriding = member(Role::Method, false, update);
    overriding.slot = Some(3);
    overriding.overrides = true;
    let mut whole = class(0x0123_4567_89AB_CDEF, ClassKind::Class);
    whole.base = Some(TypeKey(0xAA));
    whole.fields = vec![
        field(0x10, 16, Kind::Unknown, false),
        field(0x8, 4, Kind::I32, false),
    ];
    whole.methods = vec![
        member(Role::Method, true, fixed),
        member(Role::Setter, false, set),
        overriding,
        member(Role::Getter, false, get),
        member(Role::Constructor, false, made),
    ];
    whole.nested = vec![closure];
    let mut value = class(1, ClassKind::Struct);
    value.base = Some(TypeKey(0xCC));
    value.interfaces = vec![TypeKey(0xDD)];
    value.fields = vec![
        field(0x20, 8, Kind::Unknown, true),
        field(0, 4, Kind::Unknown, false),
    ];
    let listed = class(2, ClassKind::Enum);
    Unit {
        program: PROGRAM,
        imports: vec![Import {
            index: 1,
            program: 0x0A0B_0C0D,
            types: 2..100,
        }],
        classes: vec![listed, value, whole],
        functions: vec![Method::free(unread), Method::free(free)],
        front: None,
    }
}

/// A project that knows the values of the enum of `program`.
fn project() -> Project {
    let mut project = Project::default();
    let facts = TypeFacts {
        constants: vec![0, 1, 2],
        ..TypeFacts::default()
    };
    project.types.insert(TypeKey(2), facts);
    project
}

fn stats() -> Stats {
    Stats {
        functions: 9,
        incomplete: 1,
        ..Stats::default()
    }
}

/// The one file `unit` is written as by the options given.
fn file(unit: &Unit, names: &Names, project: &Project, options: Options) -> File {
    let cx = Context::new(names, project, options);
    let mut files = super::unit(unit, &cx, &stats());
    assert_eq!(files.len(), 1, "one file a program");
    files.remove(0)
}

/// Every pass but `modifiers`: the form a test of another rule compares, with no word of who reaches a member.
fn unworded() -> Options {
    Options::default().without(Pass::Modifiers)
}

const BODY: &str = "\
using static program_1234ABCD;

static partial class program_1234ABCD
{
    internal static void func_000000(Cell p0)
    {
        shared.func_00A1B2(p0, 15.0f);
    }

    // func_000020: no body (no code)
}

class type_0123456789ABCDEF : type_00000000000000AA
{
    internal int f_8;
    internal Cells2 f_10;

    internal type_0123456789ABCDEF(int p1) // func_000040
    {
        f_8 = p1;
    }

    internal type_0123456789ABCDEF() // no function of the program
    {
    }

    internal Cell func_000080 => (int)f_8;

    internal Cell func_0000A0
    {
        set
        {
            f_18 = value;
        }
    }

    public override Cell Method_3(Cell p1) // func_000060
    {
        return (int)f_8 + (int)p1;
    }

    internal static void func_0000C0(Cell p0)
    {
        return;
    }

    internal class type_00000000000000BB // a closure
    {
        internal Cell f_8;

        internal void func_0000E0()
        {
            func_000000(this);
        }
    }
}

struct type_0000000000000001 : type_00000000000000DD // base type_00000000000000CC
{
    internal Bytes4 f_0;
    internal static Cell f_20;

    public static bool operator ==(type_0000000000000001 a, type_0000000000000001 b) => default;
    public static bool operator !=(type_0000000000000001 a, type_0000000000000001 b) => default;
}

enum type_0000000000000002
{
    // values: 0, 1, 2
}
";

#[test]
fn a_program_is_one_file_of_its_functions_and_then_its_classes() {
    let (names, project) = (Names::default(), project());
    let written = file(&program(), &names, &project, Options::default());
    assert_eq!(written.name, "program_1234ABCD.cs");
    let Some((header, body)) = written.text.split_once("\n\n") else {
        panic!("no blank line after the header:\n{}", written.text);
    };
    let top = "\
// OpenRage: GTA VI script, program 0x1234ABCD
// level: source; profile: source (also every likely reading); passes off: none
// lists: none
// 9 function(s), 1 with no body, 0 goto(s) left
// imports (1): 0x0A0B0C0D
// words: ";
    assert!(header.starts_with(top), "{header}");
    // Five facts and the legend, each a comment that goes on under itself where it passes the width.
    let facts = header.lines().filter(|line| !line.starts_with("//   "));
    assert_eq!(facts.count(), 6, "{header}");
    assert!(header.lines().all(|line| line.chars().count() <= 120));
    assert_eq!(body, BODY);

    // ⚠ C# takes a function at the top of a file only before the first type.
    let first_class = body.find("\nclass ").unwrap_or(0);
    let last_function = body.find("// func_000020").unwrap_or(usize::MAX);
    assert!(last_function < first_class, "{body}");
    // No tab, no space at the end of a line, and one line end at the end of the file.
    assert!(!written.text.contains('\t') && !written.text.contains('\r'));
    assert!(written.text.lines().all(|line| !line.ends_with(' ')));
    assert!(written.text.ends_with("}\n") && !written.text.ends_with("\n\n"));
}

#[test]
fn a_member_is_internal_where_other_code_reaches_it_and_public_where_it_fills_a_slot() {
    let names = Names::default();
    // A program the project closes, of whose functions and types nothing outside it reaches any.
    let mut closed = project();
    closed.outside.closed = vec![PROGRAM];
    closed.outside.unnamed = vec![
        (TypeKey(0x0123_4567_89AB_CDEF), PROGRAM),
        (TypeKey(0xBB), PROGRAM),
    ];
    closed.outside.unnamed.sort_unstable();
    let text = file(&program(), &names, &closed, Options::default()).text;
    for line in [
        // Reached from nowhere but its own class: no word.
        "    static void func_0000C0(Cell p0)",
        "    Cell func_000080 => (int)f_8;",
        // A slot's filler is public, whoever calls it.
        "    public override Cell Method_3(Cell p1) // func_000060",
        // The closure's method calls the program's function, which its class therefore reaches.
        "    internal static void func_000000(Cell p0)",
        // A nested class is reached from outside the class it is nested in.
        "    internal class type_00000000000000BB // a closure",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "no line `{line}` in:\n{text}"
        );
    }
    assert!(text.contains("\n    int f_8;\n"), "{text}");
    // Off, no member says who reaches it.
    let off = Options::default().without(Pass::Modifiers);
    let text = file(&program(), &names, &closed, off).text;
    assert!(
        !text.contains("internal ") && !text.contains("public "),
        "{text}"
    );
}

#[test]
fn file_class_off_writes_the_functions_at_the_top_of_the_file_and_no_using() {
    let (names, project) = (Names::default(), project());
    let off = Options::default().without(Pass::FileClass);
    let text = file(&program(), &names, &project, off).text;
    assert!(
        !text.contains("static partial class") && !text.contains("\nusing "),
        "{text}"
    );
    assert!(text.contains("\nvoid func_000000(Cell p0)\n{\n"), "{text}");
}

#[test]
fn implied_this_off_writes_every_this_and_changes_nothing_else() {
    let (names, project) = (Names::default(), project());
    let on = file(&program(), &names, &project, Options::default()).text;
    let off = Options::default().without(Pass::ImpliedThis);
    let off = file(&program(), &names, &project, off).text;
    assert!(off.contains("        this.f_8 = p1;\n"), "{off}");
    assert!(
        off.contains("        return (int)this.f_8 + (int)p1;\n"),
        "{off}"
    );
    // Off, the text is the one with every `this.` written where the rule took one out.
    let header = |text: &str| print::header_len(text);
    let (on, off) = (&on[header(&on)..], &off[header(&off)..]);
    assert_eq!(on, off.replace("this.f_", "f_"), "{on}");
}

#[test]
fn the_bytes_are_the_same_whatever_order_the_unit_holds_its_parts_in() {
    let (names, project) = (Names::default(), project());
    let unit = program();
    let first = file(&unit, &names, &project, Options::default());
    assert_eq!(first, file(&unit, &names, &project, Options::default()));

    // Functions, classes, members and fields turned round: the offsets and the keys order the file.
    let mut turned = program();
    turned.functions.reverse();
    turned.classes.reverse();
    for class in &mut turned.classes {
        class.methods.reverse();
        class.fields.reverse();
    }
    assert_eq!(first, file(&turned, &names, &project, Options::default()));
}

#[test]
fn a_file_is_named_by_the_programs_hash_whatever_the_lists_name() {
    let mut names = Names::default();
    names
        .programs
        .insert(u64::from(PROGRAM), "minigame".to_owned());
    names.programs.insert(0x0A0B_0C0D, "shared_code".to_owned());
    names.types.insert(0xAA, "CBase".to_owned());
    let owner = TypeKey(0x0123_4567_89AB_CDEF);
    names.fields.insert((owner, 0x8), "count".to_owned());
    names.methods.insert((owner, 3), "Update".to_owned());
    let project = project();
    let written = file(&program(), &names, &project, unworded());
    assert_eq!(written.name, "program_1234ABCD.cs");
    let text = &written.text;
    let top = "\
// OpenRage: GTA VI script, program 0x1234ABCD (minigame)
// level: source; profile: source (also every likely reading); passes off: modifiers
// lists: none
// 9 function(s), 1 with no body, 0 goto(s) left
// imports (1): shared_code
";
    assert!(text.starts_with(top), "{text}");
    for line in [
        "        shared_code.func_00A1B2(p0, 15.0f);",
        "class type_0123456789ABCDEF : CBase",
        // A name the user gave leaves the slot unsaid: a comment keeps it.
        "    int count; // f_8",
        "    override Cell Update(Cell p1) // func_000060",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "no line `{line}` in:\n{text}"
        );
    }
}

#[test]
fn the_natives_a_unit_calls_are_counted_in_its_header() {
    let native = |name: &str, hash: u64| {
        let callee = Callee::Native {
            namespace: None,
            name: name.to_owned(),
            hash,
            rva: 0,
        };
        eval(Expr::Call {
            callee,
            args: Vec::new(),
            returns: Some(0),
        })
    };
    let body = vec![
        native("DO_THING", 0xA1),
        native("_0x00000000000000BB", 0xBB),
        native("DO_THING", 0xA1),
    ];
    let mut inner = class(0xBB, ClassKind::Class);
    let nested = function(0x40, 0, Returns::Void, vec![native("OTHER", 0xA2)]);
    inner.methods = vec![member(Role::Method, true, nested)];
    let mut outer = class(0xAA, ClassKind::Class);
    outer.nested = vec![inner];
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![outer],
        functions: vec![Method::free(function(0, 0, Returns::Void, body))],
        front: None,
    };
    let (names, project) = (Names::default(), Project::default());
    let text = file(&unit, &names, &project, Options::default()).text;
    let said = "\n// lists: none; natives: 3 called: 2 named by the program itself, 1 by hash\n";
    assert!(text.contains(said), "{text}");
    // A unit with no import and no native says nothing of either.
    let empty = Unit::flat(PROGRAM, Vec::new(), Vec::new());
    let text = file(&empty, &names, &project, Options::default()).text;
    assert!(
        !text.contains("imports") && !text.contains("natives"),
        "{text}"
    );
    let facts = text
        .lines()
        .take_while(|line| !line.starts_with("// words:"));
    assert_eq!(facts.count(), 4, "{text}");

    // ⚠ A compiled program states no hash of a native no list reaches: such a one is counted
    // by the address of its handler, and never as named by the program.
    let by_address = |rva: u32| {
        let callee = Callee::Native {
            namespace: None,
            name: format!("rva_{rva:08X}"),
            hash: 0,
            rva,
        };
        eval(Expr::Call {
            callee,
            args: Vec::new(),
            returns: Some(0),
        })
    };
    let body = vec![
        by_address(0x1000),
        native("_0x00000000000000BB", 0xBB),
        by_address(0x2000),
        by_address(0x1000),
    ];
    let mut compiled = Unit::flat(PROGRAM, Vec::new(), Vec::new());
    compiled.functions = vec![Method::free(function(0, 0, Returns::Void, body))];
    compiled.front = Some(print::PROGRAM);
    let text = file(&compiled, &names, &project, Options::default()).text;
    let said =
        "\n// lists: none; natives: 3 called: 1 by hash, 2 by the address of their handler\n";
    assert!(text.contains(said), "{text}");
}

#[test]
fn a_class_is_written_as_the_kind_c_sharp_can_hold_it_as() {
    let (names, project) = (Names::default(), project());
    let write = |class: Class| {
        let unit = Unit {
            program: PROGRAM,
            imports: Vec::new(),
            classes: vec![class],
            functions: Vec::new(),
            front: None,
        };
        file(&unit, &names, &project, unworded()).text
    };
    // ⚠ An enum with members is no enum of C#: it is written as the value type it is.
    let mut listed = class(2, ClassKind::Enum);
    listed.fields = vec![field(0, 4, Kind::I32, false)];
    let text = write(listed);
    let expected = "\
struct type_0000000000000002 // an enum
{
    // values: 0, 1, 2
    int f_0;
}
";
    assert!(text.ends_with(expected), "{text}");

    let mut machine = class(3, ClassKind::StateMachine);
    machine.interfaces = vec![TypeKey(0xDD), TypeKey(0xEE)];
    machine.fields = vec![field(0x8, 12, Kind::Unknown, false)];
    let text = write(machine);
    let expected = "\
class type_0000000000000003 : type_00000000000000DD, type_00000000000000EE // a state machine
{
    Bytes12 f_8;
}
";
    assert!(text.ends_with(expected), "{text}");

    let text = write(class(4, ClassKind::Interface));
    assert!(
        text.ends_with("\ninterface type_0000000000000004\n{\n}\n"),
        "{text}"
    );
}

#[test]
fn a_lambda_bound_once_is_written_where_it_is_bound_and_left_out_of_its_closure_class() {
    let (names, project) = (Names::default(), Project::default());
    let text = file(&binding(), &names, &project, unworded()).text;
    let written = "\
static partial class program_1234ABCD
{
    static Cell func_000000(Cell p0)
    {
        Cell local_0 = new type_00000000000000BB();
        local_0.f_8 = p0;
        return del((Cell p1) => shared.func_00A1B2(local_0.f_8, p1));
    }
}

class type_00000000000000BB // a closure
{
    Cell f_8;
}
";
    assert!(text.ends_with(written), "{text}");
    assert!(!text.contains("func_0000E0"), "{text}");

    // With `lambdas` off the delegate names the function, and the function stands in its class.
    let off = unworded().without(Pass::Lambdas);
    let text = file(&binding(), &names, &project, off).text;
    assert!(
        text.contains("\n        return del(local_0.func_0000E0);\n"),
        "{text}"
    );
    let member = "\n    void func_0000E0(Cell p1)\n    {\n        \
                  shared.func_00A1B2(f_8, p1);\n    }\n}\n";
    assert!(text.ends_with(member), "{text}");

    // ⚠ A body the unit names twice is written once, in its class: neither place is the one.
    let mut twice = binding();
    let again = Expr::FunctionRef {
        program: PROGRAM,
        at: 0xE0,
    };
    let names_it = function(
        0x100,
        0,
        Returns::Cell,
        vec![tree::Stmt::Return(Some(again))],
    );
    twice.functions.push(Method::free(names_it));
    let text = file(&twice, &names, &project, unworded()).text;
    assert!(
        text.contains("\n        return del(local_0.func_0000E0);\n"),
        "{text}"
    );
    assert!(text.contains("\n    void func_0000E0(Cell p1)\n"), "{text}");
}

#[test]
fn the_globals_and_statics_a_program_names_are_declared_with_their_kinds_before_its_functions() {
    use crate::project::{FieldFacts, ProgramInfo};
    let global = |program: u32, offset: u32, statics: bool| Var::Global {
        program,
        offset,
        statics,
    };
    let body = vec![
        tree::Stmt::Simple(Stmt::Assign {
            target: global(PROGRAM, 0x18, false),
            value: Expr::Const(Const::i32(1)),
        }),
        eval(Expr::Call {
            callee: Callee::Import {
                module: "shared".to_owned(),
                name: "func_00A1B2".to_owned(),
                program: 0x0A0B_0C0D,
                at: 0xA1B2,
            },
            args: vec![
                Expr::Var(global(PROGRAM, 0x10, false)),
                Expr::Var(global(0x0A0B_0C0D, 0x20, false)),
                Expr::AddrOf {
                    var: global(PROGRAM, 0x8, true),
                    cell: 0,
                },
                Expr::AddrOf {
                    var: global(PROGRAM, 0x30, false),
                    cell: 0,
                },
            ],
            returns: Some(0),
        }),
    ];
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: Vec::new(),
        functions: vec![Method::free(function(0, 0, Returns::Void, body))],
        front: None,
    };
    let mut project = Project::default();
    let cell = |offset: u32, kind: Kind| FieldFacts {
        offset,
        bytes: 4,
        kind,
    };
    let info = ProgramInfo {
        program: PROGRAM,
        global_cells: vec![cell(0x10, Kind::I32), cell(0x30, Kind::F32)],
        statics: BTreeMap::from([(0x8, Kind::Object("type_00000000000000AB".to_owned()))]),
        ..ProgramInfo::default()
    };
    project.programs.insert(PROGRAM, info);
    let names = Names::default();
    let text = file(&unit, &names, &project, unworded()).text;
    // ⚠ A global whose address the code hands on is of no kind its accesses agree on.
    let declared = "\n    static int Global_10;\n    static Cell Global_18, Global_30;\n    \
                    static type_00000000000000AB Static_8;\n\n    static void func_000000()\n";
    assert!(text.contains(declared), "{text}");
    // What another program holds is that program's to declare.
    assert!(!text.contains(" Global_20;"), "{text}");
    // ⚠ The comment over them goes on under itself where it passes the width.
    assert!(
        text.contains(
            "\nstatic partial class program_1234ABCD\n{\n    // the globals and statics of this program "
        ),
        "{text}"
    );
    assert!(
        text.lines().all(|line| line.chars().count() <= 120),
        "{text}"
    );

    // With `kinds` off, or nothing of the program named, nothing is declared.
    let off = unworded().without(Pass::Kinds);
    let text = file(&unit, &names, &project, off).text;
    assert!(!text.contains("Global_10;"), "{text}");
    let text = file(&program(), &names, &project, unworded()).text;
    assert!(!text.contains("// the globals and statics"), "{text}");
}

#[test]
fn a_class_writes_its_constructors_then_its_properties_then_its_methods_each_by_offset() {
    let (names, project) = (Names::default(), Project::default());
    let got = tree::Stmt::Return(Some(load(Scalar::I32, 0x8)));
    let made = store(StoreKind::I32, 0x8, p(1));
    // ⚠ A constructor that hands back a value has no constructor's form: it is a method, and stands with them.
    let handed = tree::Stmt::Return(Some(p(1)));
    let mut zq = class(0x7A, ClassKind::Class);
    zq.methods = vec![
        member(
            Role::Method,
            false,
            function(0x10, 1, Returns::Void, Vec::new()),
        ),
        member(
            Role::Getter,
            false,
            function(0x20, 1, Returns::Cell, vec![got]),
        ),
        member(
            Role::Constructor,
            false,
            function(0x30, 2, Returns::Void, vec![made]),
        ),
        member(
            Role::Constructor,
            false,
            function(0x08, 2, Returns::Cell, vec![handed]),
        ),
    ];
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![zq],
        functions: Vec::new(),
        front: None,
    };
    let text = file(&unit, &names, &project, unworded()).text;
    let at = |name: &str| text.find(name).unwrap_or(usize::MAX);
    let order = [
        "type_000000000000007A(Cell p1) // func_000030",
        "Cell func_000020 => ",
        "Cell func_000008(Cell p1)",
        "void func_000010()",
    ];
    assert!(
        order.windows(2).all(|pair| at(pair[0]) < at(pair[1])),
        "{text}"
    );
    // One blank line between two members, and none after the brace that opens the class.
    assert!(text.contains("\n{\n    type_000000000000007A("), "{text}");
    assert!(text.contains("}\n\n    Cell func_000020 => "), "{text}");

    // The form of old writes them by offset alone.
    let old = file(&unit, &names, &project, Options::baseline()).text;
    let at = |name: &str| old.find(name).unwrap_or(usize::MAX);
    let heads = [
        "func_000008(",
        "func_000010(",
        "func_000020(",
        "func_000030(",
    ];
    assert!(
        heads.windows(2).all(|pair| at(pair[0]) < at(pair[1])),
        "{old}"
    );
}

#[test]
fn a_function_written_as_a_static_member_says_static_before_its_head_and_after_its_comments() {
    let text = "    // a note\n    async Task f()\n    {\n    }\n";
    assert_eq!(
        modified(text, 1, "static "),
        "    // a note\n    static async Task f()\n    {\n    }\n"
    );
    // A function with no body is its comment alone.
    assert_eq!(
        modified("    // f: no body\n", 1, "static "),
        "    // f: no body\n"
    );
    // A head that `static` takes past the width is laid again.
    let params: Vec<String> = (0..11).map(|n| format!("Cell p{n}")).collect();
    let head = format!("    void func_000010({})", params.join(", "));
    assert!(head.len() <= 120 && head.len() + 7 > 120, "{}", head.len());
    let laid = modified(&format!("{head}\n    {{\n    }}\n"), 1, "static ");
    assert!(laid.lines().all(|line| line.len() <= 120), "{laid}");
    assert!(
        laid.starts_with("    static void func_000010(Cell p0, "),
        "{laid}"
    );
    assert!(laid.ends_with(")\n    {\n    }\n"), "{laid}");
}

#[test]
fn a_program_of_a_dotted_name_is_a_class_in_the_class_of_the_name_before_it() {
    let mut names = Names::default();
    names
        .programs
        .insert(u64::from(PROGRAM), "modes.story".to_owned());
    let text = file(&program(), &names, &project(), unworded()).text;
    // ⚠ The program `modes` declares the class `modes` too: both are partial, and C# merges them.
    let open = "\nstatic partial class modes\n{\n    public static partial class story\n    {\n";
    assert!(text.contains(open), "{text}");
    assert!(!text.contains("namespace "), "{text}");
    assert!(text.contains("\n        static void func_"), "{text}");
    assert!(text.contains("\n    }\n}\n"), "{text}");
    names
        .programs
        .insert(u64::from(PROGRAM), "modes".to_owned());
    let text = file(&program(), &names, &project(), unworded()).text;
    assert!(text.contains("\nstatic partial class modes\n{\n"), "{text}");
}

#[test]
fn a_file_reads_back_as_the_functions_of_its_program() {
    use crate::reparse::agrees_file;
    let (names, project) = (Names::default(), project());
    let unit = program();
    let text = file(&unit, &names, &project, Options::default()).text;
    let functions: Vec<&tree::Function> = unit.functions.iter().map(|m| &m.function).collect();
    let options = Options::default();
    let read = agrees_file(&text, &names, &functions, options, &project).expect("the file reads");
    assert!(read.iter().all(Result::is_ok), "{read:?}\n{text}");

    // A runtime type a list names is read back by the short name the file writes it by.
    let random = Callee::Builtin {
        path: "System.Random.Next".to_owned(),
        ty: 4,
        method: 1,
    };
    let call = Expr::Call {
        callee: random,
        args: vec![p(0)],
        returns: Some(0),
    };
    let f = function(0x10, 1, Returns::Void, vec![eval(call)]);
    let one = Unit {
        functions: vec![Method::free(f.clone())],
        classes: Vec::new(),
        ..program()
    };
    let mut names = Names::default();
    names.types.insert(0x8000_0004, "System.Random".to_owned());
    names
        .programs
        .insert(u64::from(PROGRAM), "modes.story".to_owned());
    let text = file(&one, &names, &project, options).text;
    assert!(text.contains("\nusing System;\n"), "{text}");
    assert!(text.contains("            Random.Next(p0);\n"), "{text}");
    let read = agrees_file(&text, &names, &[&f], options, &project).expect("the file reads");
    assert!(read.iter().all(Result::is_ok), "{read:?}\n{text}");
    // What the file writes otherwise does not read back as the function.
    let other = text.replace("Random.Next(p0)", "Random.Other(p0)");
    let read = agrees_file(&other, &names, &[&f], options, &project).expect("the file reads");
    assert!(read[0].is_err(), "{other}");
    let unused = text.replace("\nusing System;\n", "\n");
    let read = agrees_file(&unused, &names, &[&f], options, &project).expect("the file reads");
    assert!(read[0].is_err(), "{unused}");
}

#[test]
fn a_file_written_with_a_natives_list_reads_back_with_the_list() {
    use crate::reparse::agrees_file;
    use or_io::gta5::script::natives::{NativeDb, NativeName};
    let ready = NativeName {
        namespace: Some("ZQ".to_owned()),
        name: "ZQ_IS_READY".to_owned(),
        params: Vec::new(),
        returns: Some("BOOL".to_owned()),
    };
    let names = Names {
        natives: Some(NativeDb::from_names("a test's", [(0xA1, ready)])),
        ..Names::default()
    };
    let native = Callee::Native {
        namespace: None,
        name: "_0x00000000000000A1".to_owned(),
        hash: 0xA1,
        rva: 0,
    };
    let call = Expr::Call {
        callee: native,
        args: Vec::new(),
        returns: Some(1),
    };
    let tested = Expr::Binary {
        op: BinOp::Ne,
        at: Kind::U32,
        l: Box::new(Expr::Cast {
            to: Scalar::U32,
            e: Box::new(call),
        }),
        r: Box::new(Expr::Const(Const::i32(0))),
    };
    let f = function(
        0x10,
        1,
        Returns::Void,
        vec![store(StoreKind::I32, 0, tested)],
    );
    let one = Unit {
        functions: vec![Method::free(f.clone())],
        classes: Vec::new(),
        ..program()
    };
    let (project, options) = (project(), Options::default());
    let text = file(&one, &names, &project, options).text;
    // The list states a truth, so the file tests it bare.
    assert!(text.contains("*p0 = ZQ.ZQ_IS_READY();\n"), "{text}");
    let read = agrees_file(&text, &names, &[&f], options, &project).expect("the file reads");
    assert!(read.iter().all(Result::is_ok), "{read:?}\n{text}");
}

#[test]
fn a_type_whose_text_holds_a_pointer_is_unsafe_and_its_head_laid_again() {
    let text = "\
static partial class demo
{
    static void func_000000(void* p0)
    {
    }
}

class type_A
{
    int f_8;

    int func_000010(int p1)
    {
        return p1 * 2 & p1;
    }
}

struct type_B
{
    void Run()
    {
        DEMO.USE(&f_8, p->f_10, *ptr);
    }
}
";
    let made = unsafe_where_pointed(text);
    assert!(
        made.starts_with("static unsafe partial class demo\n"),
        "{made}"
    );
    // A product and a bitwise and are no pointer; an address, an arrow and a deref are.
    assert!(made.contains("\nclass type_A\n"), "{made}");
    assert!(made.contains("\nunsafe struct type_B\n"), "{made}");
    for (line, pointed) in [
        ("    void* f_8;", true),
        ("    x = (Cells2*)p;", true),
        ("    x = a * b & c;", false),
        ("    x = a && b;", false),
        ("    // void* in a comment", false),
    ] {
        assert_eq!(holds_pointer(line), pointed, "{line}");
    }
    // A type that only reads a member of a pointer's type another declares needs the word too:
    // on the type whole where it holds no `async` method, and on the reading member alone where
    // the type holds `async`/`await` so `await` does not stand in an unsafe context (`CS4004`).
    let text = "\
class type_P
{
    internal void* f_8;
}

class type_R
{
    void Read(type_P p1)
    {
        DEMO.USE(p1.f_8);
    }
}

class type_Q
{
    int f_10;

    void Read(type_P p1)
    {
        DEMO.USE(p1.f_8);
    }

    async Task Wait()
    {
        await DEMO.LATER();
    }

    int Plain()
    {
        return f_10;
    }
}
";
    let made = unsafe_where_pointed(text);
    assert!(made.starts_with("unsafe class type_P\n"), "{made}");
    assert!(made.contains("\nunsafe class type_R\n"), "{made}");
    assert!(made.contains("\nclass type_Q\n"), "{made}");
    assert!(!made.contains("\nunsafe class type_Q\n"), "{made}");
    assert!(
        made.contains("\n    unsafe void Read(type_P p1)\n"),
        "{made}"
    );
    assert!(made.contains("\n    async Task Wait()\n"), "{made}");
    assert!(made.contains("\n    unsafe int Plain()\n"), "{made}");
    // A head the word passes the width with is laid again at it.
    let bases: Vec<String> = (0..4).map(|n| format!("type_00000000000000B{n}")).collect();
    let head = format!("class type_A0123456789ABCDE : {}", bases.join(", "));
    assert!(head.len() <= 120 && head.len() + 7 > 120, "{}", head.len());
    let wide = unsafe_where_pointed(&format!("{head}\n{{\n    void* f_8;\n}}\n"));
    assert!(wide.lines().all(|line| line.len() <= 120), "{wide}");
    assert!(
        wide.starts_with("unsafe class type_A0123456789ABCDE : type_00000000000000B0,"),
        "{wide}"
    );
}

/// A unit of one function that makes a closure object, keeps `p0` in it and binds the lambda of its closure class to it.
fn binding() -> Unit {
    let ty = |name: &str, id: u32| VmType {
        name: name.to_owned(),
        byte_size: 16,
        id,
        flags: 0,
    };
    let local = |n: u32| Expr::Var(Var::Local(n));
    let reference = Expr::FunctionRef {
        program: PROGRAM,
        at: 0xE0,
    };
    let ctor = Expr::Call {
        callee: Callee::Builtin {
            path: "System.Delegate.Ctor".to_owned(),
            ty: 9,
            method: 0,
        },
        args: vec![
            local(1),
            local(0),
            Expr::sugar(ExprSugar::Lambda, reference),
        ],
        returns: Some(0),
    };
    let parts = vec![
        Stmt::Assign {
            target: Var::Local(1),
            value: Expr::NewObject(ty("System.Delegate", 9)),
        },
        Stmt::Eval(ctor),
    ];
    let body = vec![
        tree::Stmt::Simple(Stmt::Assign {
            target: Var::Local(0),
            value: Expr::NewObject(ty("type_00000000000000BB", 5)),
        }),
        tree::Stmt::Simple(Stmt::Store {
            kind: StoreKind::U64,
            addr: local(0),
            offset: 0x8,
            value: p(0),
        }),
        tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
            kind: tree::Group::Delegate,
            parts,
        })),
        tree::Stmt::Return(Some(local(1))),
    ];
    let called = Expr::Call {
        callee: Callee::Import {
            module: "shared".to_owned(),
            name: "func_00A1B2".to_owned(),
            program: 0x0A0B_0C0D,
            at: 0xA1B2,
        },
        args: vec![load(Scalar::U64, 0x8), p(1)],
        returns: Some(0),
    };
    let lambda = function(0xE0, 2, Returns::Void, vec![eval(called)]);
    let mut closure = class(0xBB, ClassKind::Closure);
    closure.fields = vec![field(0x8, 8, Kind::Unknown, false)];
    closure.methods = vec![member(Role::Lambda, false, lambda)];
    Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![closure],
        functions: vec![Method::free(function(0, 1, Returns::Cell, body))],
        front: None,
    }
}

#[test]
fn globals_without_file_class_are_not_static_and_explicit_interface_methods_qualify() {
    let mut unit = Unit::flat(PROGRAM, Vec::new(), Vec::new());
    let g = Var::Global {
        program: PROGRAM,
        offset: 0x10,
        statics: false,
    };
    let body = vec![tree::Stmt::Simple(Stmt::Assign {
        target: g,
        value: Expr::Const(Const::i32(1)),
    })];
    unit.functions = vec![Method::free(function(0x40, 0, Returns::Void, body))];
    let text = file(
        &unit,
        &Names::default(),
        &Project::default(),
        unworded().without(Pass::FileClass),
    )
    .text;
    assert!(text.contains("\nCell Global_10;\n"), "{text}");
    assert!(!text.contains("static Cell Global_10"), "{text}");

    let iface = TypeKey(0xAA00_0000_0000_0001);
    let cls_key = TypeKey(0xAA00_0000_0000_0002);
    let mut project = Project::default();
    project.types.insert(
        iface,
        TypeFacts {
            flags: 0x2_0000,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        cls_key,
        TypeFacts {
            interfaces: vec![iface],
            ..TypeFacts::default()
        },
    );
    project.interface_slots.insert(cls_key, vec![(2, iface)]);
    let mut names = Names::default();
    names
        .types
        .insert(iface.0, "System.Collections.IEnumerator".to_owned());
    names.methods.insert((cls_key, 1), "Reset".to_owned());
    names.methods.insert((cls_key, 2), "Reset".to_owned());
    let m1 = Method {
        slot: Some(1),
        ..member(
            Role::Method,
            false,
            function(0x80, 1, Returns::Void, vec![]),
        )
    };
    let m2 = Method {
        slot: Some(2),
        ..member(
            Role::Method,
            false,
            function(0x90, 1, Returns::Void, vec![]),
        )
    };
    let mut cls = class(cls_key.0, ClassKind::Class);
    cls.interfaces = vec![iface];
    cls.methods = vec![m1, m2];
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![cls],
        functions: Vec::new(),
        front: None,
    };
    let text = file(&unit, &names, &project, unworded()).text;
    assert!(
        text.contains("IEnumerator.Reset()"),
        "expected explicit interface qualification:\n{text}"
    );
}

#[test]
fn duplicate_interface_methods_qualify_explicitly_without_modifiers_and_reparse() {
    let icollection = TypeKey(0xBB00_0000_0000_0001);
    let ienumerator = TypeKey(0xBB00_0000_0000_0002);
    let cls_key = TypeKey(0xBB00_0000_0000_0003);
    let iscript = TypeKey(0xBB00_0000_0000_0004);
    let mut project = Project::default();
    for iface in [icollection, ienumerator, iscript] {
        project.types.insert(
            iface,
            TypeFacts {
                flags: 0x2_0000,
                ..TypeFacts::default()
            },
        );
    }
    project.types.insert(
        cls_key,
        TypeFacts {
            interfaces: vec![icollection, ienumerator, iscript],
            ..TypeFacts::default()
        },
    );
    project.interface_slots.insert(
        cls_key,
        vec![
            (10, icollection),
            (20, ienumerator),
            (25, ienumerator),
            (30, iscript),
        ],
    );
    let mut names = Names::default();
    names
        .types
        .insert(icollection.0, "System.Collections.ICollection".to_owned());
    names
        .types
        .insert(ienumerator.0, "System.Collections.IEnumerator".to_owned());
    names.types.insert(iscript.0, "IScriptFace".to_owned());
    names.methods.insert((cls_key, 1), "CopyTo".to_owned());
    names.methods.insert((cls_key, 10), "CopyTo".to_owned());
    names.methods.insert((cls_key, 2), "get_Current".to_owned());
    names
        .methods
        .insert((cls_key, 20), "get_Current".to_owned());
    names.methods.insert((cls_key, 3), "Add".to_owned());
    names.methods.insert((cls_key, 11), "Add".to_owned());
    names.methods.insert((cls_key, 4), "Reset".to_owned());
    names.methods.insert((cls_key, 25), "Reset".to_owned());
    names.methods.insert((cls_key, 5), "Execute".to_owned());
    names.methods.insert((cls_key, 30), "Execute".to_owned());
    names
        .methods
        .insert((cls_key, 6), "GetEnumerator".to_owned());
    names
        .methods
        .insert((cls_key, 7), "GetEnumerator".to_owned());

    let copy1 = Method {
        slot: Some(1),
        ..member(
            Role::Method,
            false,
            function(0x100, 3, Returns::Void, vec![]),
        )
    };
    let copy2 = Method {
        slot: Some(10),
        ..member(
            Role::Method,
            false,
            function(0x110, 3, Returns::Void, vec![]),
        )
    };
    let cur1 = Method {
        slot: Some(2),
        ..member(
            Role::Method,
            false,
            function(
                0x120,
                1,
                Returns::Cell,
                vec![tree::Stmt::Return(Some(p(0)))],
            ),
        )
    };
    let cur2 = Method {
        slot: Some(20),
        ..member(
            Role::Method,
            false,
            function(
                0x130,
                1,
                Returns::Cell,
                vec![tree::Stmt::Return(Some(p(0)))],
            ),
        )
    };
    let mut add_int_fn = function(0x140, 2, Returns::Void, vec![]);
    let mut int_var = VarInfo::new(Width::Cell);
    int_var.kind = Kind::I32;
    add_int_fn.head.vars.insert(Var::Param(1), int_var);
    let add1 = Method {
        slot: Some(3),
        ..member(Role::Method, false, add_int_fn)
    };
    let add2 = Method {
        slot: Some(11),
        ..member(
            Role::Method,
            false,
            function(0x150, 2, Returns::Void, vec![]),
        )
    };
    let reset1 = Method {
        slot: Some(4),
        ..member(
            Role::Method,
            false,
            function(0x160, 1, Returns::Void, vec![]),
        )
    };
    let reset2 = Method {
        slot: Some(25),
        ..member(
            Role::Method,
            false,
            function(0x170, 1, Returns::Void, vec![]),
        )
    };
    let exec1 = Method {
        slot: Some(5),
        ..member(
            Role::Method,
            false,
            function(0x180, 2, Returns::Void, vec![]),
        )
    };
    let exec2 = Method {
        slot: Some(30),
        ..member(
            Role::Method,
            false,
            function(0x190, 2, Returns::Void, vec![]),
        )
    };
    let enum1 = Method {
        slot: Some(6),
        ..member(
            Role::Method,
            false,
            function(
                0x1A0,
                1,
                Returns::Cell,
                vec![tree::Stmt::Return(Some(p(0)))],
            ),
        )
    };
    let enum2 = Method {
        slot: Some(7),
        ..member(
            Role::Method,
            false,
            function(
                0x1B0,
                1,
                Returns::Cell,
                vec![tree::Stmt::Return(Some(p(0)))],
            ),
        )
    };

    let mut cls = class(cls_key.0, ClassKind::Class);
    cls.interfaces = vec![icollection, ienumerator, iscript];
    cls.methods = vec![
        copy1, copy2, cur1, cur2, add1, add2, reset1, reset2, exec1, exec2, enum1, enum2,
    ];
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![cls],
        functions: Vec::new(),
        front: None,
    };
    let text = file(&unit, &names, &project, Options::default()).text;
    // Invalid BCL explicit targets (`ICollection.CopyTo(Cell, Cell)`, `IEnumerator.get_Current()`)
    // are disambiguated by slot instead of triggering `CS0539` or `CS0111`.
    assert!(
        text.contains("\n    public virtual void CopyTo(Cell p1, Cell p2) // func_000100\n"),
        "{text}"
    );
    assert!(
        text.contains("\n    public virtual void CopyTo_10(Cell p1, Cell p2) // func_000110\n"),
        "{text}"
    );
    assert!(
        text.contains("\n    public virtual Cell get_Current() // func_000120\n"),
        "{text}"
    );
    assert!(
        text.contains("\n    public virtual Cell get_Current_20() // func_000130\n"),
        "{text}"
    );
    // Valid BCL (`IEnumerator.Reset()`) and non-generic script interface (`IScriptFace.Execute`)
    // explicit targets qualify explicitly without `public`/`virtual`.
    assert!(
        text.contains("\n    public virtual void Reset() // func_000160\n"),
        "{text}"
    );
    assert!(
        text.contains("\n    void IEnumerator.Reset() // func_000170\n"),
        "{text}"
    );
    assert!(
        text.contains("\n    public virtual void Execute(Cell p1) // func_000180\n"),
        "{text}"
    );
    assert!(
        text.contains("\n    void IScriptFace.Execute(Cell p1) // func_000190\n"),
        "{text}"
    );
    // Unmapped slot 7 never guesses an arbitrary interface from `class.interfaces`.
    assert!(
        text.contains("\n    public virtual Cell GetEnumerator() // func_0001A0\n"),
        "{text}"
    );
    assert!(
        text.contains("\n    public virtual Cell GetEnumerator_7() // func_0001B0\n"),
        "{text}"
    );
    // Distinct parameter types (`Add(int)` vs `Add(Cell)`) are valid C# overloads and stay public.
    assert!(
        text.contains("\n    public virtual void Add(int p1) // func_000140\n"),
        "{text}"
    );
    assert!(
        text.contains("\n    public virtual void Add(Cell p1) // func_000150\n"),
        "{text}"
    );
    // The program's own members: the stubs of the runtime's interfaces are none of them.
    let stub = |line: &&str| line.ends_with("=> throw null;");
    assert!(text.lines().any(|line| stub(&line)), "{text}");
    let text: String = text.lines().filter(|line| !stub(line)).collect();
    assert!(
        !text.contains("ICollection.CopyTo")
            && !text.contains("IEnumerator.get_Current")
            && !text.contains("public void IEnumerator.Reset")
            && !text.contains("virtual void IEnumerator.Reset")
            && !text.contains("public void IScriptFace.Execute")
            && !text.contains("IScriptFace.GetEnumerator"),
        "{text}"
    );
    // Verify `holds_pointer` also marks types calling `addr(ref ...)` as `unsafe`.
    assert!(holds_pointer("        zero_bytes(addr(ref Global_0), 16);"));
    assert!(!holds_pointer("        my_addr(x);"));
}

#[test]
fn multiline_pointer_globals_mark_using_classes_unsafe() {
    let text = "\
static partial class demo
{
    internal static void* Global_0, Global_20, Global_58,
        Global_C8, Global_D0;
    internal static Cell Global_10;
}

class type_FirstLine
{
    void Run()
    {
        object local_0 = Global_20;
    }
}

class type_SecondLine
{
    void Run()
    {
        object local_0 = Global_D0;
    }
}

class type_Clean
{
    void Run()
    {
        Cell local_0 = Global_10;
    }
}
";
    let made = unsafe_where_pointed(text);
    assert!(
        made.starts_with("static unsafe partial class demo\n"),
        "{made}"
    );
    assert!(made.contains("\nunsafe class type_FirstLine\n"), "{made}");
    assert!(made.contains("\nunsafe class type_SecondLine\n"), "{made}");
    assert!(made.contains("\nclass type_Clean\n"), "{made}");
}

#[test]
fn cs0122_store_bytes_load_bytes_construct_and_inherited_fields_are_internal() {
    let outer_key = TypeKey(0x4845_535A_02F8_5996);
    let inner_key = TypeKey(0x4845_535A_02F8_5997);
    let base_key = TypeKey(0x4845_535A_02F8_5998);
    let derived_key = TypeKey(0x4845_535A_02F8_5999);
    let vm_ty = |key: TypeKey| VmType {
        name: key.to_string(),
        byte_size: 0x60,
        id: 5,
        flags: 0,
    };

    // Free function constructs `outer_key` with `StoreBytes` (16-byte handle field `f_2C`),
    // constructs a nested `inner_key` with `StoreBytes` (`f_10`) inside the same `Group::Construct`,
    // reads `outer_key.f_3C` via `ExprSugar::Field` + `LoadBytes`, takes `&outer_key.f_4C` via
    // `ExprSugar::Field` + `ByteOffset`, and writes `outer_key.f_50` via an unwrapped `StoreBytes`
    // on a typed local.
    let construct_parts = vec![
        Stmt::Assign {
            target: Var::Local(0),
            value: Expr::NewObject(vm_ty(outer_key)),
        },
        Stmt::StoreBytes {
            addr: Expr::Var(Var::Local(0)),
            offset: 0x2C,
            bytes: 16,
            value: Expr::ZeroSlots(2),
        },
        Stmt::Assign {
            target: Var::Local(1),
            value: Expr::NewObject(vm_ty(inner_key)),
        },
        Stmt::StoreBytes {
            addr: Expr::Var(Var::Local(1)),
            offset: 0x10,
            bytes: 16,
            value: Expr::ZeroSlots(2),
        },
        Stmt::Store {
            kind: StoreKind::Ref,
            addr: Expr::Var(Var::Local(0)),
            offset: 0x8,
            value: Expr::Var(Var::Local(1)),
        },
    ];
    let load_bytes = Expr::sugar(
        ExprSugar::Field { owner: outer_key },
        Expr::LoadBytes {
            addr: Box::new(Expr::Var(Var::Local(0))),
            offset: 0x3C,
            bytes: 16,
        },
    );
    let byte_off = Expr::sugar(
        ExprSugar::Field { owner: outer_key },
        Expr::ByteOffset {
            addr: Box::new(Expr::Var(Var::Local(0))),
            offset: Box::new(Expr::Const(Const::i32(0x4C))),
        },
    );
    let mut free_fn = function(
        0x10,
        0,
        Returns::Void,
        vec![
            tree::Stmt::Sugar(Box::new(tree::Sugar::Group {
                kind: tree::Group::Construct,
                parts: construct_parts,
            })),
            tree::Stmt::Simple(Stmt::Assign {
                target: Var::Local(2),
                value: load_bytes,
            }),
            tree::Stmt::Simple(Stmt::Assign {
                target: Var::Local(3),
                value: byte_off,
            }),
            tree::Stmt::Simple(Stmt::StoreBytes {
                addr: Expr::Var(Var::Local(0)),
                offset: 0x50,
                bytes: 16,
                value: Expr::ZeroSlots(2),
            }),
        ],
    );
    let mut obj_var = VarInfo::new(Width::Cell);
    obj_var.kind = Kind::Object(outer_key.to_string());
    free_fn.head.vars.insert(Var::Local(0), obj_var);

    // Derived class reads inherited `f_8` declared on `base_key`, while `base_key.f_10` stays private.
    let derived_read = Expr::sugar(
        ExprSugar::Field { owner: derived_key },
        Expr::Load {
            ty: Scalar::I32,
            addr: Box::new(p(0)),
            offset: 0x8,
        },
    );
    let derived_fn = function(
        0x40,
        1,
        Returns::Cell,
        vec![tree::Stmt::Return(Some(derived_read))],
    );

    let mut outer = class(outer_key.0, ClassKind::Class);
    outer.fields = vec![
        field(0x8, 8, Kind::Object(inner_key.to_string()), false),
        field(0x2C, 16, Kind::Handle, false),
        field(0x3C, 16, Kind::Handle, false),
        field(0x4C, 4, Kind::I32, false),
        field(0x50, 16, Kind::Handle, false),
        field(0x60, 4, Kind::I32, false),
    ];
    let mut inner = class(inner_key.0, ClassKind::Class);
    inner.fields = vec![
        field(0x10, 16, Kind::Handle, false),
        field(0x20, 4, Kind::I32, false),
    ];
    let mut base = class(base_key.0, ClassKind::Class);
    base.fields = vec![
        field(0x8, 4, Kind::I32, false),
        field(0x10, 4, Kind::I32, false),
    ];
    let mut derived = class(derived_key.0, ClassKind::Class);
    derived.base = Some(base_key);
    derived.methods = vec![member(Role::Method, false, derived_fn)];

    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![outer, inner, base, derived],
        functions: vec![Method::free(free_fn)],
        front: None,
    };
    let mut closed = Project::default();
    closed.outside.closed = vec![PROGRAM];
    closed.outside.unnamed = vec![
        (outer_key, PROGRAM),
        (inner_key, PROGRAM),
        (base_key, PROGRAM),
        (derived_key, PROGRAM),
    ];
    closed.outside.unnamed.sort_unstable();
    closed.types.insert(
        derived_key,
        TypeFacts {
            base: Some(base_key),
            ..TypeFacts::default()
        },
    );

    let text = file(&unit, &Names::default(), &closed, Options::default()).text;
    for expected in [
        "    internal type_4845535A02F85997 f_8;",
        "    internal Handle f_2C;",
        "    internal Handle f_3C;",
        "    internal int f_4C;",
        "    internal Handle f_50;",
        "    internal Handle f_10;",
        "    internal int f_8;",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing `{expected}` in:\n{text}"
        );
    }
    // Unreached fields stay private.
    assert!(text.contains("\n    int f_60;\n"), "{text}");
    assert!(text.contains("\n    int f_20;\n"), "{text}");
    assert!(text.contains("\n    int f_10;\n"), "{text}");
}

#[test]
fn cs4004_async_classes_and_program_classes_emit_per_member_unsafe_and_reparse() {
    use crate::reparse::unfiled;

    // 1. Program static partial class with both `void*` globals/functions and an `async` function:
    //    `static partial class` must NOT be `unsafe`, pointer globals & non-async functions get
    //    per-member `unsafe`, and `reparse::unfiled` still reads the file cleanly.
    let prog = "\
// OpenRage: GTA VI script, program 0x1234ABCD

static partial class program_1234ABCD
{
    // the globals and statics of this program that its code names
    internal static void* Global_0, Global_8;
    internal static int Global_10;

    internal static void func_000000(void* p0)
    {
        DEMO.USE(p0);
    }

    internal static async Task func_000020()
    {
        await DEMO.LATER();
    }

    internal static void func_000040()
    {
        DEMO.USE(Global_10);
    }
}
";
    let made = unsafe_where_pointed(prog);
    assert!(
        made.contains("\nstatic partial class program_1234ABCD\n"),
        "{made}"
    );
    assert!(!made.contains("static unsafe partial class"), "{made}");
    assert!(
        made.contains("\n    internal unsafe static void* Global_0, Global_8;\n"),
        "{made}"
    );
    assert!(
        made.contains("\n    internal static int Global_10;\n"),
        "{made}"
    );
    assert!(
        made.contains("\n    internal unsafe static void func_000000(void* p0)\n"),
        "{made}"
    );
    assert!(
        made.contains("\n    internal static async Task func_000020()\n"),
        "{made}"
    );
    assert!(
        made.contains("\n    internal unsafe static void func_000040()\n"),
        "{made}"
    );
    let parsed = unfiled(&made).expect("per-member unsafe file must reparse cleanly");
    assert_eq!(parsed.program, "program_1234ABCD");
    assert!(
        parsed
            .members
            .contains("internal unsafe static void func_000000(void* p0)"),
        "{}",
        parsed.members
    );

    // 2. Class with `async` method, pointer field, pointer virtual method, pointer property,
    //    and non-async nested class with pointer field:
    //    outer class stays safe; pointer members get per-member `unsafe`; non-async nested class
    //    gets `internal unsafe class`.
    // 3. Non-async outer class whose nested class has `async`:
    //    outer class stays safe so nested `await` does not inherit an unsafe context.
    let classes = "\
class type_AsyncHost
{
    internal void* f_8;
    int f_10;

    internal Cell Prop => *f_8; // func_000060

    public virtual void Method_3(int p1) // func_000080
    {
        DEMO.USE(&p1);
    }

    public override async Task Method_10(int p1) // func_0000A0
    {
        await DEMO.LATER();
    }

    internal class type_NestedSync
    {
        internal void* f_8;
    }
}

class type_OuterWithAsyncNested
{
    internal void* f_8;

    internal class type_NestedAsync
    {
        async Task Wait()
        {
            await DEMO.LATER();
        }
    }
}

class type_PureSync
{
    internal void* f_8;

    void Run()
    {
        DEMO.USE(f_8);
    }
}
";
    let made = unsafe_where_pointed(classes);
    assert!(made.starts_with("class type_AsyncHost\n"), "{made}");
    assert!(
        made.contains("\n    internal unsafe void* f_8;\n"),
        "{made}"
    );
    assert!(made.contains("\n    int f_10;\n"), "{made}");
    assert!(
        made.contains("\n    internal unsafe Cell Prop => *f_8; // func_000060\n"),
        "{made}"
    );
    assert!(
        made.contains("\n    public unsafe virtual void Method_3(int p1) // func_000080\n"),
        "{made}"
    );
    assert!(
        made.contains("\n    public override async Task Method_10(int p1) // func_0000A0\n"),
        "{made}"
    );
    assert!(
        made.contains("\n    internal unsafe class type_NestedSync\n"),
        "{made}"
    );
    assert!(
        made.contains("\nclass type_OuterWithAsyncNested\n"),
        "{made}"
    );
    assert!(
        !made.contains("\nunsafe class type_OuterWithAsyncNested\n"),
        "{made}"
    );
    assert!(
        made.contains("\n    internal class type_NestedAsync\n"),
        "{made}"
    );
    // Pure non-async class keeps class-level `unsafe`.
    assert!(made.contains("\nunsafe class type_PureSync\n"), "{made}");
    assert!(made.contains("\n    void Run()\n"), "{made}");
}

#[test]
fn four_byte_non_enum_structs_emit_conversion_operators_and_reparse() {
    use crate::reparse::{agrees_file, agrees_members, unfiled};

    let hash_key = TypeKey(0xAA10);
    let wide_key = TypeKey(0xAA20);
    let enum_key = TypeKey(0xAA30);

    let mut hash_struct = class(hash_key.0, ClassKind::Struct);
    hash_struct.fields = vec![field(0, 4, Kind::U32, false)];
    let getter = function(
        0x40,
        1,
        Returns::Cell,
        vec![tree::Stmt::Return(Some(Expr::sugar(
            ExprSugar::Field { owner: hash_key },
            load(Scalar::U32, 0),
        )))],
    );
    hash_struct.methods = vec![member(Role::Getter, false, getter.clone())];

    let mut wide_struct = class(wide_key.0, ClassKind::Struct);
    wide_struct.fields = vec![field(0, 12, Kind::Unknown, false)];

    let mut enum_with_field = class(enum_key.0, ClassKind::Enum);
    enum_with_field.fields = vec![field(0, 4, Kind::I32, false)];

    let free_fn = function(0x10, 1, Returns::Void, vec![tree::Stmt::Return(None)]);
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![hash_struct, wide_struct, enum_with_field],
        functions: vec![Method::free(free_fn.clone())],
        front: None,
    };

    let mut project = Project::default();
    project.types.insert(
        hash_key,
        TypeFacts {
            byte_size: 4,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        wide_key,
        TypeFacts {
            byte_size: 12,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    project.types.insert(
        enum_key,
        TypeFacts {
            byte_size: 4,
            flags: 0x08,
            constants: vec![0, 1],
            ..TypeFacts::default()
        },
    );

    let mut names = Names::default();
    names.types.insert(hash_key.0, "HashString".to_owned());
    names.types.insert(wide_key.0, "WideStruct".to_owned());
    names.types.insert(enum_key.0, "FourByteEnum".to_owned());
    names
        .functions
        .insert(FunctionKey::new(PROGRAM, 0x40), "get_Value".to_owned());

    let options = Options::default();
    let text = file(&unit, &names, &project, options).text;
    for expected in [
        "    public static bool operator ==(HashString a, HashString b) => default;",
        "    public static bool operator !=(HashString a, HashString b) => default;",
        "    public static implicit operator HashString(int v) => default;",
        "    public static implicit operator HashString(uint v) => default;",
        "    public static implicit operator HashString(Cell v) => default;",
        "    public static implicit operator Cell(HashString v) => default;",
        "    public static explicit operator int(HashString v) => default;",
        "    public static explicit operator uint(HashString v) => default;",
        "    public static bool operator ==(WideStruct a, WideStruct b) => default;",
        "    public static bool operator !=(WideStruct a, WideStruct b) => default;",
        "    public static implicit operator WideStruct(Cells2 v) => default;",
        "    public static implicit operator Cells2(WideStruct v) => default;",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing `{expected}` in:\n{text}"
        );
    }
    assert!(!text.contains("operator WideStruct(int"), "{text}");
    assert!(!text.contains("operator WideStruct(Cell "), "{text}");
    assert!(!text.contains("operator FourByteEnum("), "{text}");
    assert!(!text.contains("operator ==(FourByteEnum"), "{text}");

    // Baseline (non-sharp) mode omits synthetic operators.
    let old = file(&unit, &names, &project, Options::baseline()).text;
    assert!(!old.contains("operator HashString("), "{old}");

    // Reparse round-trip cleanly ignores synthetic operators on structs.
    let parsed = unfiled(&text).expect("unfiled must parse file with 4-byte struct operators");
    assert_eq!(parsed.program, "program_1234ABCD");
    let file_read =
        agrees_file(&text, &names, &[&free_fn], options, &project).expect("agrees_file must read");
    assert!(file_read.iter().all(Result::is_ok), "{file_read:?}\n{text}");
    let members_read = agrees_members(&text, &[(&getter, None)], &names, options, &project);
    assert!(
        members_read.iter().all(Result::is_ok),
        "{members_read:?}\n{text}"
    );
}

#[test]
fn delegate_classes_emit_combine_and_remove_operators_and_reparse() {
    use crate::reparse::{agrees_file, unfiled};

    let del_key = TypeKey(0xBB10);
    let mut del = class(del_key.0, ClassKind::Delegate);
    del.methods = vec![member(
        Role::Method,
        false,
        function(0x40, 2, Returns::Void, vec![tree::Stmt::Return(None)]),
    )];
    let free_fn = function(0x10, 1, Returns::Void, vec![tree::Stmt::Return(None)]);
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![del],
        functions: vec![Method::free(free_fn.clone())],
        front: None,
    };

    let mut names = Names::default();
    names.types.insert(del_key.0, "OnMissionEvent".to_owned());
    let project = Project::default();
    let options = Options::default();
    let text = file(&unit, &names, &project, options).text;

    for expected in [
        "    public static OnMissionEvent operator +(OnMissionEvent a, object b) => default;",
        "    public static OnMissionEvent operator -(OnMissionEvent a, object b) => default;",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing `{expected}` in:\n{text}"
        );
    }

    let old = file(&unit, &names, &project, Options::baseline()).text;
    assert!(!old.contains("operator +("), "{old}");

    let parsed = unfiled(&text).expect("unfiled must parse file with delegate operators");
    assert_eq!(parsed.program, "program_1234ABCD");
    let file_read =
        agrees_file(&text, &names, &[&free_fn], options, &project).expect("agrees_file must read");
    assert!(file_read.iter().all(Result::is_ok), "{file_read:?}\n{text}");
}

#[test]
fn cs0115_override_verification_strips_invalid_and_preserves_valid_and_external() {
    let sys_obj = TypeKey(0x8000_0001);
    let struct_base = TypeKey(0xCC01);
    let grand_base = TypeKey(0xCC10);
    let mid_cls = TypeKey(0xCC20);
    let leaf_cls = TypeKey(0xCC30);
    let obj_sub = TypeKey(0xCC40);
    let struct_sub = TypeKey(0xCC50);
    let ext_base = TypeKey(0xDD01);
    let ext_mid = TypeKey(0xCC60);
    let ext_leaf = TypeKey(0xCC70);

    let typed_fn = |at: u32, ret_kind: Option<Kind>, p1_kind: Option<Kind>| {
        let returns = match &ret_kind {
            Some(_) => Returns::Cell,
            None => Returns::Void,
        };
        let params = if p1_kind.is_some() { 2 } else { 1 };
        let body = match &ret_kind {
            Some(_) => vec![tree::Stmt::Return(Some(p(0)))],
            None => vec![tree::Stmt::Return(None)],
        };
        let mut f = function(at, params, returns, body);
        if let Some(kind) = p1_kind {
            let mut info = VarInfo::new(Width::Cell);
            info.kind = kind;
            f.head.vars.insert(Var::Param(1), info);
        }
        f
    };

    let slotted = |slot: u32, overrides: bool, f: tree::Function| Method {
        slot: Some(slot),
        overrides,
        ..member(Role::Method, false, f)
    };

    let mut project = Project::default();
    project.types.insert(
        struct_base,
        TypeFacts {
            byte_size: 8,
            flags: 0x04,
            ..TypeFacts::default()
        },
    );
    let mut set_ret = |at: u32, kind: Kind| {
        project.signatures.insert(
            FunctionKey::new(PROGRAM, at),
            crate::project::Signature {
                params: Vec::new(),
                returns: 1,
                result: kind,
            },
        );
    };

    // GrandBase (higher offset than Leaf on purpose to test emission-order independence):
    //   virtual Cell Method_5(int p1)
    //   virtual Cell Method_6()
    //   void Plain() (non-virtual!)
    let gb_m5 = slotted(
        5,
        false,
        typed_fn(0x500, Some(Kind::Unknown), Some(Kind::I32)),
    );
    let gb_m6 = slotted(6, false, typed_fn(0x510, Some(Kind::Unknown), None));
    let gb_plain = member(Role::Method, false, typed_fn(0x520, None, None));
    let mut grand = class(grand_base.0, ClassKind::Class);
    grand.methods = vec![gb_m5, gb_m6, gb_plain];

    // Mid : GrandBase
    //   override Cell Method_5(int p1) -> VALID (matches GrandBase virtual)
    //   override Cell Method_5(Cell p1) -> INVALID (param type mismatch: Cell != int)
    //   override int Method_6() -> INVALID (return type mismatch: int != Cell)
    //   override Cell Method_99() -> INVALID (not on GrandBase or object)
    let mid_m5_ok = slotted(
        5,
        true,
        typed_fn(0x200, Some(Kind::Unknown), Some(Kind::I32)),
    );
    let mid_m5_bad = slotted(
        15,
        true,
        typed_fn(0x210, Some(Kind::Unknown), Some(Kind::Unknown)),
    );
    let mid_m6_bad = slotted(6, true, typed_fn(0x220, Some(Kind::I32), None));
    set_ret(0x220, Kind::I32);
    let mid_m99_bad = slotted(99, true, typed_fn(0x230, Some(Kind::Unknown), None));
    let mut mid = class(mid_cls.0, ClassKind::Class);
    mid.base = Some(grand_base);
    mid.methods = vec![mid_m5_ok, mid_m5_bad, mid_m6_bad, mid_m99_bad];

    // Leaf : Mid (lowest offset -> emitted BEFORE Mid and GrandBase!)
    //   override Cell Method_5(int p1) -> VALID (chains through Mid to GrandBase virtual)
    //   override Cell Method_99() -> INVALID (Mid's override was invalid too)
    //   override void Plain() -> INVALID (GrandBase.Plain is non-virtual)
    let leaf_m5_ok = slotted(
        5,
        true,
        typed_fn(0x100, Some(Kind::Unknown), Some(Kind::I32)),
    );
    let leaf_m99_bad = slotted(99, true, typed_fn(0x110, Some(Kind::Unknown), None));
    let leaf_plain_bad = slotted(20, true, typed_fn(0x120, None, None));
    let mut leaf = class(leaf_cls.0, ClassKind::Class);
    leaf.base = Some(mid_cls);
    leaf.methods = vec![leaf_m5_ok, leaf_m99_bad, leaf_plain_bad];

    // ObjSub : System.Object
    //   override string ToString() -> VALID
    //   override bool Equals(object p1) -> VALID
    //   override int GetHashCode() -> VALID
    //   override Cell Method_13(Cell p1) -> INVALID
    //   override bool Equals(Cell p1) -> INVALID (param type mismatch)
    let obj_tostring = slotted(1, true, typed_fn(0x300, Some(Kind::String), None));
    set_ret(0x300, Kind::String);
    let obj_equals_ok = slotted(
        2,
        true,
        typed_fn(
            0x310,
            Some(Kind::Bool),
            Some(Kind::Object("System.Object".to_owned())),
        ),
    );
    set_ret(0x310, Kind::Bool);
    let obj_hash = slotted(3, true, typed_fn(0x320, Some(Kind::I32), None));
    set_ret(0x320, Kind::I32);
    let obj_m13_bad = slotted(
        13,
        true,
        typed_fn(0x330, Some(Kind::Unknown), Some(Kind::Unknown)),
    );
    let obj_equals_bad = slotted(
        14,
        true,
        typed_fn(0x340, Some(Kind::Bool), Some(Kind::Unknown)),
    );
    set_ret(0x340, Kind::Bool);
    let mut obj_sub_cls = class(obj_sub.0, ClassKind::Class);
    obj_sub_cls.base = Some(sys_obj);
    obj_sub_cls.methods = vec![
        obj_tostring,
        obj_equals_ok,
        obj_hash,
        obj_m13_bad,
        obj_equals_bad,
    ];

    // StructSub : StructBase (resolved value type -> strip override)
    let struct_sub_m3 = slotted(3, true, typed_fn(0x380, Some(Kind::Unknown), None));
    let mut struct_sub_cls = class(struct_sub.0, ClassKind::Class);
    struct_sub_cls.base = Some(struct_base);
    struct_sub_cls.methods = vec![struct_sub_m3];

    // ExtMid : ExternalBase & ExtLeaf : ExtMid (external base -> preserve override on both!)
    let ext_mid_m13 = slotted(
        13,
        true,
        typed_fn(0x400, Some(Kind::Unknown), Some(Kind::Unknown)),
    );
    let mut ext_mid_cls = class(ext_mid.0, ClassKind::Class);
    ext_mid_cls.base = Some(ext_base);
    ext_mid_cls.methods = vec![ext_mid_m13];

    let ext_leaf_m13 = slotted(
        13,
        true,
        typed_fn(0x410, Some(Kind::Unknown), Some(Kind::Unknown)),
    );
    let mut ext_leaf_cls = class(ext_leaf.0, ClassKind::Class);
    ext_leaf_cls.base = Some(ext_mid);
    ext_leaf_cls.methods = vec![ext_leaf_m13];

    let mut names = Names::default();
    names.types.insert(sys_obj.0, "System.Object".to_owned());
    names.types.insert(struct_base.0, "StructBase".to_owned());
    names.types.insert(grand_base.0, "GrandBase".to_owned());
    names.types.insert(mid_cls.0, "Mid".to_owned());
    names.types.insert(leaf_cls.0, "Leaf".to_owned());
    names.types.insert(obj_sub.0, "ObjSub".to_owned());
    names.types.insert(struct_sub.0, "StructSub".to_owned());
    names.types.insert(ext_base.0, "ExternalBase".to_owned());
    names.types.insert(ext_mid.0, "ExtMid".to_owned());
    names.types.insert(ext_leaf.0, "ExtLeaf".to_owned());
    names
        .functions
        .insert(FunctionKey::new(PROGRAM, 0x520), "Plain".to_owned());
    names.methods.insert((mid_cls, 15), "Method_5".to_owned());
    names.methods.insert((leaf_cls, 20), "Plain".to_owned());
    names.methods.insert((obj_sub, 1), "ToString".to_owned());
    names.methods.insert((obj_sub, 2), "Equals".to_owned());
    names.methods.insert((obj_sub, 3), "GetHashCode".to_owned());
    names.methods.insert((obj_sub, 14), "Equals".to_owned());

    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![
            leaf,
            mid,
            grand,
            obj_sub_cls,
            struct_sub_cls,
            ext_mid_cls,
            ext_leaf_cls,
        ],
        functions: Vec::new(),
        front: None,
    };

    let text = file(&unit, &names, &project, Options::default()).text;
    for expected in [
        // Valid same-file chain overrides preserved (even though Leaf preceded GrandBase).
        "    public override Cell Method_5(int p1) // func_000100",
        "    public override Cell Method_5(int p1) // func_000200",
        // Mismatched / missing / non-virtual same-file overrides stripped.
        "    public Cell Method_5(Cell p1) // func_000210",
        "    public int Method_6() // func_000220",
        "    public Cell Method_99() // func_000230",
        "    public Cell Method_99() // func_000110",
        "    public void Plain() // func_000120",
        // System.Object overrides: valid ones kept, non-object / wrong-sig stripped.
        "    public override string ToString() // func_000300",
        "    public override bool Equals(object p1) // func_000310",
        "    public override int GetHashCode() // func_000320",
        "    public Cell Method_13(Cell p1) // func_000330",
        "    public bool Equals(Cell p1) // func_000340",
        // Struct base: override stripped.
        "    public Cell Method_3() // func_000380",
        // External cross-file base chain: overrides preserved.
        "    public override Cell Method_13(Cell p1) // func_000400",
        "    public override Cell Method_13(Cell p1) // func_000410",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing `{expected}` in:\n{text}"
        );
    }
}

#[test]
fn with_unsafe_relays_long_member_heads_within_width_and_heads_relaid_fixed_point() {
    // 1. A member head with ` // func_005E7F` that fits <= 120 before `unsafe ` and exceeds 120
    //    after `unsafe `, while the head alone fits <= 120: moves `// func_005E7F` above the head.
    let params: Vec<String> = (1..=7).map(|n| format!("Cell p{n}")).collect();
    let multi_head = format!(
        "    public virtual void Method_3000000({}) // func_005E7F",
        params.join(", ")
    );
    assert!(
        multi_head.len() <= 120 && multi_head.len() + 7 > 120,
        "len={}",
        multi_head.len()
    );
    // 2. A 1-parameter head with ` // func_005E80` (no comma) pushed past 120 by `unsafe `.
    let one_param_head = format!(
        "    public virtual void Method_31({} p1) // func_005E80",
        "VeryLongTypeName".repeat(4)
    );
    assert!(
        one_param_head.len() <= 120 && one_param_head.len() + 7 > 120,
        "len={}",
        one_param_head.len()
    );
    // 3. A head already > 120 even without comment after `unsafe ` wraps across lines <= 120.
    let wide_params: Vec<String> = (1..=9).map(|n| format!("Cell p{n}")).collect();
    let wide_head = format!(
        "    public virtual void Method_32000({})",
        wide_params.join(", ")
    );
    assert!(
        wide_head.len() <= 120 && wide_head.len() + 7 > 120,
        "len={}",
        wide_head.len()
    );

    let text = format!(
        "\
class type_AsyncUnsafeHead
{{
    internal void* f_8;

{multi_head}
    {{
        DEMO.USE(f_8);
    }}

{one_param_head}
    {{
        DEMO.USE(f_8);
    }}

{wide_head}
    {{
        DEMO.USE(f_8);
    }}

    public async Task Wait()
    {{
        await DEMO.LATER();
    }}
}}
"
    );

    let made = unsafe_where_pointed(&text);
    assert!(
        made.lines().all(|l| l.chars().count() <= 120),
        "line exceeded 120 cols:\n{made}"
    );
    assert_eq!(
        print::heads_relaid(&made),
        made,
        "unsafe_where_pointed must leave heads at heads_relaid fixed point:\n{made}"
    );
    assert!(
        made.contains("\n    // func_005E7F\n    public unsafe virtual void Method_3000000("),
        "{made}"
    );
    assert!(
        made.contains("\n    // func_005E80\n    public unsafe virtual void Method_31("),
        "{made}"
    );
    assert!(
        made.contains("\n    public unsafe virtual void Method_32000(Cell p1, "),
        "{made}"
    );
}

#[test]
fn multibyte_structs_emit_equality_and_cells_conversions_and_reparse() {
    use crate::print::prelude::{prelude, Used};
    use crate::reparse::{agrees_file, unfiled};

    let s8_key = TypeKey(0xDA08);
    let s16_key = TypeKey(0xDA10);
    let s240_key = TypeKey(0xDAF0);

    let mut s8 = class(s8_key.0, ClassKind::Struct);
    s8.fields = vec![field(0, 8, Kind::U64, false)];

    let mut s16 = class(s16_key.0, ClassKind::Struct);
    s16.fields = vec![field(0, 16, Kind::Unknown, false)];

    let mut s240 = class(s240_key.0, ClassKind::Struct);
    s240.fields = vec![field(0, 8, Kind::Unknown, false)];

    let free_fn = function(0x10, 1, Returns::Void, vec![tree::Stmt::Return(None)]);
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![s8, s16, s240],
        functions: vec![Method::free(free_fn.clone())],
        front: None,
    };

    let mut project = Project::default();
    for (key, byte_size) in [(s8_key, 8), (s16_key, 16), (s240_key, 240)] {
        project.types.insert(
            key,
            TypeFacts {
                byte_size,
                flags: 0x04,
                ..TypeFacts::default()
            },
        );
    }

    let mut names = Names::default();
    names.types.insert(s8_key.0, "Struct8".to_owned());
    names.types.insert(s16_key.0, "Struct16".to_owned());
    names.types.insert(s240_key.0, "Struct240".to_owned());

    let options = Options::default();
    let text = file(&unit, &names, &project, options).text;

    for expected in [
        // 8-byte struct (`cells == 1`): equality + Cell conversions.
        "    public static bool operator ==(Struct8 a, Struct8 b) => default;",
        "    public static bool operator !=(Struct8 a, Struct8 b) => default;",
        "    public static implicit operator Struct8(Cell v) => default;",
        "    public static implicit operator Cell(Struct8 v) => default;",
        // 16-byte struct (`cells == 2`): equality + Cells2 conversions.
        "    public static bool operator ==(Struct16 a, Struct16 b) => default;",
        "    public static bool operator !=(Struct16 a, Struct16 b) => default;",
        "    public static implicit operator Struct16(Cells2 v) => default;",
        "    public static implicit operator Cells2(Struct16 v) => default;",
        // 240-byte struct (`cells == 30`): equality + Cells30 conversions.
        "    public static bool operator ==(Struct240 a, Struct240 b) => default;",
        "    public static bool operator !=(Struct240 a, Struct240 b) => default;",
        "    public static implicit operator Struct240(Cells30 v) => default;",
        "    public static implicit operator Cells30(Struct240 v) => default;",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing `{expected}` in:\n{text}"
        );
    }
    assert!(!text.contains("operator Struct8(int"), "{text}");
    assert!(!text.contains("operator Struct16(Cell "), "{text}");

    // Prelude scanner picks up `Cells2` and `Cells30` automatically from emitted source.
    let mut used = Used::default();
    used.read(&text);
    let generated_prelude = prelude(&names, &used);
    assert!(
        generated_prelude.contains("public struct Cells2\n"),
        "{generated_prelude}"
    );
    assert!(
        generated_prelude.contains("public struct Cells30\n"),
        "{generated_prelude}"
    );

    // Reparse round-trip cleanly ignores all synthetic `=> default;` operators.
    let parsed = unfiled(&text).expect("unfiled must parse file with multi-byte struct operators");
    assert_eq!(parsed.program, "program_1234ABCD");
    let file_read =
        agrees_file(&text, &names, &[&free_fn], options, &project).expect("agrees_file must read");
    assert!(file_read.iter().all(Result::is_ok), "{file_read:?}\n{text}");
}

#[test]
fn indexer_disambiguates_duplicate_get_item_and_unpaired_set_item_and_reparses() {
    use crate::project::{Member, Param, Signature};
    use crate::reparse::{agrees_file, agrees_members, unfiled};

    let cls_key = TypeKey(0xEE10);
    let ilist_only_key = TypeKey(0xEE20);
    let ilist_iface = TypeKey(0xEE90);

    let int_var = VarInfo {
        kind: Kind::I32,
        ..VarInfo::new(Width::Cell)
    };
    let obj_var = VarInfo {
        kind: Kind::Object("System.Object".to_owned()),
        ..VarInfo::new(Width::Cell)
    };

    let mut project = Project::default();
    let mut names = Names::default();
    names.types.insert(cls_key.0, "IndexedList".to_owned());
    names.types.insert(ilist_only_key.0, "RawIList".to_owned());
    names
        .types
        .insert(ilist_iface.0, "System.Collections.IList".to_owned());

    let register = |project: &mut Project,
                    names: &mut Names,
                    owner: TypeKey,
                    at: u32,
                    slot: u32,
                    name: &str,
                    params: Vec<Kind>,
                    returns: u32,
                    result: Kind| {
        let key = FunctionKey::new(PROGRAM, at);
        project.members.insert(
            key,
            Member {
                owner,
                role: Role::Method,
                is_static: false,
                slot: Some(slot),
            },
        );
        names.methods.insert((owner, slot), name.to_owned());
        project.signatures.insert(
            key,
            Signature {
                params: params
                    .into_iter()
                    .map(|kind| Param { kind, cells: 1 })
                    .collect(),
                returns,
                result,
            },
        );
    };

    // Primary indexer pair: `this[int p1]` (get at 0x200 slot 10, set at 0x220 slot 11).
    // Duplicate `get_Item(int)` at 0x300 slot 20 (triggers CS0082 unless renamed).
    // Unpaired `set_Item(int, object)` at 0x100 slot 21 (before indexer by offset!) and
    // another unpaired `set_Item(int, object)` at 0x320 slot 22 (after indexer, CS0470).
    let obj_kind = Kind::Object("System.Object".to_owned());
    register(
        &mut project,
        &mut names,
        cls_key,
        0x200,
        10,
        "get_Item",
        vec![Kind::Unknown, Kind::I32],
        1,
        Kind::Unknown,
    );
    register(
        &mut project,
        &mut names,
        cls_key,
        0x220,
        11,
        "set_Item",
        vec![Kind::Unknown, Kind::I32, Kind::Unknown],
        0,
        Kind::Unknown,
    );
    register(
        &mut project,
        &mut names,
        cls_key,
        0x300,
        20,
        "get_Item",
        vec![Kind::Unknown, Kind::I32],
        1,
        Kind::Unknown,
    );
    register(
        &mut project,
        &mut names,
        cls_key,
        0x100,
        21,
        "set_Item",
        vec![Kind::Unknown, Kind::I32, obj_kind.clone()],
        0,
        Kind::Unknown,
    );
    register(
        &mut project,
        &mut names,
        cls_key,
        0x320,
        22,
        "set_Item",
        vec![Kind::Unknown, Kind::I32, obj_kind.clone()],
        0,
        Kind::Unknown,
    );
    // Class implementing `System.Collections.IList` with no `this[...]` but an unpaired `set_Item`.
    register(
        &mut project,
        &mut names,
        ilist_only_key,
        0x400,
        30,
        "set_Item",
        vec![Kind::Unknown, Kind::I32, obj_kind.clone()],
        0,
        Kind::Unknown,
    );

    let mut get_primary_fn = function(
        0x200,
        2,
        Returns::Cell,
        vec![tree::Stmt::Return(Some(load(Scalar::U64, 0x8)))],
    );
    get_primary_fn
        .head
        .vars
        .insert(Var::Param(1), int_var.clone());

    let mut set_primary_fn = function(
        0x220,
        3,
        Returns::Void,
        vec![store(StoreKind::U64, 0x8, p(2))],
    );
    set_primary_fn
        .head
        .vars
        .insert(Var::Param(1), int_var.clone());

    let mut get_dup_fn = function(
        0x300,
        2,
        Returns::Cell,
        vec![tree::Stmt::Return(Some(load(Scalar::U64, 0x8)))],
    );
    get_dup_fn.head.vars.insert(Var::Param(1), int_var.clone());

    let mut set_before_fn = function(0x100, 3, Returns::Void, vec![tree::Stmt::Return(None)]);
    set_before_fn
        .head
        .vars
        .insert(Var::Param(1), int_var.clone());
    set_before_fn
        .head
        .vars
        .insert(Var::Param(2), obj_var.clone());

    let mut set_after_fn = function(0x320, 3, Returns::Void, vec![tree::Stmt::Return(None)]);
    set_after_fn
        .head
        .vars
        .insert(Var::Param(1), int_var.clone());
    set_after_fn
        .head
        .vars
        .insert(Var::Param(2), obj_var.clone());

    let mut ilist_set_fn = function(0x400, 3, Returns::Void, vec![tree::Stmt::Return(None)]);
    ilist_set_fn.head.vars.insert(Var::Param(1), int_var);
    ilist_set_fn.head.vars.insert(Var::Param(2), obj_var);

    let mut cls = class(cls_key.0, ClassKind::Class);
    cls.fields = vec![field(0x8, 8, Kind::Unknown, false)];
    cls.interfaces = vec![ilist_iface];
    cls.methods = vec![
        Method {
            slot: Some(10),
            ..member(Role::Getter, false, get_primary_fn.clone())
        },
        Method {
            slot: Some(11),
            ..member(Role::Setter, false, set_primary_fn.clone())
        },
        Method {
            slot: Some(20),
            ..member(Role::Method, false, get_dup_fn)
        },
        Method {
            slot: Some(21),
            ..member(Role::Method, false, set_before_fn)
        },
        Method {
            slot: Some(22),
            ..member(Role::Method, false, set_after_fn)
        },
    ];

    let mut ilist_only = class(ilist_only_key.0, ClassKind::Class);
    ilist_only.interfaces = vec![ilist_iface];
    ilist_only.methods = vec![Method {
        slot: Some(30),
        ..member(Role::Method, false, ilist_set_fn)
    }];

    let free_fn = function(0x10, 1, Returns::Void, vec![tree::Stmt::Return(None)]);
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![cls, ilist_only],
        functions: vec![Method::free(free_fn.clone())],
        front: None,
    };

    let options = Options::default();
    let text = file(&unit, &names, &project, options).text;

    for expected in [
        "    public virtual Cell this[int p1] // func_000200",
        "        set // func_000220",
        "    public virtual Cell get_Item_20(int p1) // func_000300",
        "    public virtual void set_Item_21(int p1, object p2) // func_000100",
        "    public virtual void set_Item_22(int p1, object p2) // func_000320",
        "    public virtual void set_Item_30(int p1, object p2) // func_000400",
    ] {
        assert!(
            text.lines().any(|l| l == expected),
            "missing `{expected}` in:\n{text}"
        );
    }
    assert!(
        !text.contains(" get_Item(") && !text.contains(" set_Item("),
        "bare get_Item/set_Item must not remain alongside indexer or IList:\n{text}"
    );

    // Reparse round-trip cleanly parses the file and verifies both indexer accessors.
    let parsed = unfiled(&text).expect("unfiled must parse file with disambiguated indexers");
    assert_eq!(parsed.program, "program_1234ABCD");
    let file_read =
        agrees_file(&text, &names, &[&free_fn], options, &project).expect("agrees_file must read");
    assert!(file_read.iter().all(Result::is_ok), "{file_read:?}\n{text}");
    let members_read = agrees_members(
        &text,
        &[
            (&get_primary_fn, None),
            (&set_primary_fn, Some(Var::Param(2))),
        ],
        &names,
        options,
        &project,
    );
    assert!(
        members_read.iter().all(Result::is_ok),
        "{members_read:?}\n{text}"
    );
}

#[test]
fn a_class_whose_constructors_all_take_arguments_is_given_one_without_and_reads_back() {
    use crate::reparse::{agrees_file, unfiled};
    let (names, project) = (Names::default(), Project::default());
    let made = |at: u32, params: u32| {
        let body = vec![store(StoreKind::I32, 0x8, p(params - 1))];
        member(
            Role::Constructor,
            false,
            function(at, params, Returns::Void, body),
        )
    };
    let method = |at: u32| {
        member(
            Role::Method,
            false,
            function(at, 1, Returns::Void, Vec::new()),
        )
    };
    // Constructors of arguments alone, then a method: the one without stands between them.
    let mut argued = class(0x7A, ClassKind::Class);
    argued.methods = vec![method(0x40), made(0x30, 2), made(0x20, 3)];
    // Constructors alone: it closes the class.
    let mut closed = class(0x7B, ClassKind::Closure);
    closed.methods = vec![made(0x50, 2)];
    // One that declares its own, a struct, and a class with none are given none.
    let mut own = class(0x7C, ClassKind::Class);
    own.methods = vec![made(0x60, 2), made(0x68, 1)];
    let mut value = class(0x7D, ClassKind::Struct);
    value.methods = vec![made(0x70, 2)];
    let mut plain = class(0x7E, ClassKind::Class);
    plain.methods = vec![method(0x80)];
    let free = function(0x08, 0, Returns::Void, Vec::new());
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![argued, closed, own, value, plain],
        functions: vec![Method::free(free.clone())],
        front: None,
    };
    let options = Options::default();
    let text = file(&unit, &names, &project, options).text;
    let bare = |key: u32| {
        format!(
            "    internal type_00000000000000{key:02X}() // no function of the program\n    {{\n    }}\n"
        )
    };
    let at = |what: &str| text.find(what).unwrap_or(usize::MAX);
    let order = [
        "type_000000000000007A(Cell p1) // func_000030".to_owned(),
        bare(0x7A),
        "void func_000040()".to_owned(),
    ];
    assert!(
        order.windows(2).all(|pair| at(&pair[0]) < at(&pair[1])),
        "{text}"
    );
    assert_eq!(text.matches(&bare(0x7A)).count(), 1, "{text}");
    assert!(text.contains(&format!("\n{}}}\n", bare(0x7B))), "{text}");
    for key in [0x7C, 0x7D, 0x7E] {
        let head = format!("type_00000000000000{key:02X}() // no function");
        assert!(!text.contains(&head), "{text}");
    }
    // It is no function of the program: the file reads back as before, and it stands in what follows the program's class.
    let read = agrees_file(&text, &names, &[&free], options, &project).expect("the file reads");
    assert!(read.iter().all(Result::is_ok), "{read:?}\n{text}");
    let parts = unfiled(&text).expect("the file reads");
    assert!(parts.rest.contains(&bare(0x7A)), "{text}");
    assert!(!parts.members.contains("no function of the program"));

    // With `modifiers` off no member says who reaches it, and none is written for the compiler.
    let old = file(&unit, &names, &project, unworded()).text;
    assert!(!old.contains("no function of the program"), "{old}");
}

#[test]
fn the_members_a_runtime_interface_asks_for_are_implemented_for_it_alone_once_each() {
    let listed = [
        "System.Collections.Generic.IDictionary<HashString, (int, int)>".to_owned(),
        "System.Collections.IList".to_owned(),
        "System.Collections.Generic.IEnumerable<void*>".to_owned(),
        "IScriptFace".to_owned(),
    ];
    // What the class implements for an interface alone is not written again.
    let body = "    void System.Collections.IList.Clear() // func_000010\n    {\n    }\n\
                \x20   void Clear() // func_000020\n    {\n    }\n";
    let stubs = runtime_interface_stubs(&listed, body, &[]);
    let has = |line: &str| stubs.iter().filter(|stub| *stub == line).count();
    let pair = "System.Collections.Generic.KeyValuePair<HashString, (int, int)>";
    for line in [
        // The interface's own members, with its arguments where it names them.
        "(int, int) System.Collections.Generic.IDictionary<HashString, (int, int)>.this[HashString key] \
         { get => throw null; set => throw null; }"
            .to_owned(),
        "bool System.Collections.Generic.IDictionary<HashString, (int, int)>.TryGetValue(HashString key, \
         out (int, int) value) => throw null;"
            .to_owned(),
        // Those of each interface it holds, down to the last.
        format!("void System.Collections.Generic.ICollection<{pair}>.Add({pair} item) => throw null;"),
        format!(
            "System.Collections.Generic.IEnumerator<{pair}> System.Collections.Generic.IEnumerable<{pair}>\
             .GetEnumerator() => throw null;"
        ),
        "int System.Collections.IList.Add(object value) => throw null;".to_owned(),
        "object System.Collections.IList.this[int index] { get => throw null; set => throw null; }"
            .to_owned(),
        "void System.Collections.ICollection.CopyTo(System.Array array, int index) => throw null;"
            .to_owned(),
        // One two interfaces hold is written once.
        "System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() => throw null;"
            .to_owned(),
    ] {
        assert_eq!(has(&line), 1, "{line}\n{stubs:#?}");
    }
    assert_eq!(
        has("void System.Collections.IList.Clear() => throw null;"),
        0
    );
    // An interface of a pointer and one no list of the runtime holds are left as they are.
    assert!(!stubs.iter().any(|stub| stub.contains('*')), "{stubs:#?}");
    assert!(
        !stubs.iter().any(|stub| stub.contains("IScriptFace")),
        "{stubs:#?}"
    );
    let mut sorted = stubs.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), stubs.len(), "{stubs:#?}");

    // A read-only indexer has a getter alone.
    let read = runtime_interface_stubs(
        &["System.Collections.Generic.IReadOnlyList<int>".to_owned()],
        "",
        &[],
    );
    let indexer =
        "int System.Collections.Generic.IReadOnlyList<int>.this[int index] { get => throw null; }";
    assert!(read.iter().any(|stub| stub == indexer), "{read:#?}");
}

#[test]
fn a_class_that_lists_a_runtime_interface_writes_its_members_after_its_own_and_reads_back() {
    use crate::reparse::{agrees_file, unfiled};
    let ilist = TypeKey(0xBB10_0000_0000_0001);
    let mut names = Names::default();
    names
        .types
        .insert(ilist.0, "System.Collections.IList".to_owned());
    let project = Project::default();
    let mut listing = class(0x7A, ClassKind::Class);
    listing.interfaces = vec![ilist];
    listing.methods = vec![member(
        Role::Method,
        false,
        function(0x40, 1, Returns::Void, Vec::new()),
    )];
    // An interface a script declares asks for nothing here, and neither does a class that lists none.
    let mut face = class(0x7B, ClassKind::Interface);
    face.interfaces = vec![ilist];
    let plain = class(0x7C, ClassKind::Class);
    let free = function(0x08, 0, Returns::Void, Vec::new());
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![listing, face, plain],
        functions: vec![Method::free(free.clone())],
        front: None,
    };
    let options = Options::default();
    let text = file(&unit, &names, &project, options).text;
    let said = "    // no functions of the program: what the interfaces of the runtime ask for\n";
    assert_eq!(text.matches(said).count(), 1, "{text}");
    // Whichever of the runtime's types the file's `using` lines shorten.
    let flat = text.replace("System.Collections.", "");
    let at = |what: &str| flat.find(what).unwrap_or(usize::MAX);
    let order = [
        "void func_000040()",
        said,
        "    object IList.this[int index]\n    {\n        get => throw null;\n        set => throw null;\n    }\n",
        "    bool IList.IsFixedSize => throw null;\n",
        "    void IList.RemoveAt(int index) => throw null;\n",
        "    int ICollection.Count => throw null;\n",
        "    IEnumerator IEnumerable.GetEnumerator() => throw null;\n}\n",
    ];
    assert!(
        order.windows(2).all(|pair| at(pair[0]) < at(pair[1])),
        "{text}"
    );
    let read = agrees_file(&text, &names, &[&free], options, &project).expect("the file reads");
    assert!(read.iter().all(Result::is_ok), "{read:?}\n{text}");
    let parts = unfiled(&text).expect("the file reads");
    assert!(parts.rest.contains(said), "{text}");

    let old = file(&unit, &names, &project, unworded()).text;
    assert!(!old.contains("throw null"), "{old}");
}

#[test]
fn a_public_member_of_the_same_name_parameters_and_result_fills_what_an_interface_asks_for() {
    let method = |ret: &str, name: &str, params: &[&str]| OverrideSig::Method {
        ret: ret.to_owned(),
        name: name.to_owned(),
        params: params.iter().map(|ty| (*ty).to_owned()).collect(),
    };
    let property = |ret: &str, name: &str| OverrideSig::Property {
        ret: ret.to_owned(),
        name: name.to_owned(),
    };
    let indexer = |set: bool| {
        let sig = OverrideSig::Indexer {
            ret: "object".to_owned(),
            params: vec!["int".to_owned()],
        };
        (sig, set)
    };
    let listed = ["System.Collections.IList".to_owned()];
    let own = [
        (method("void", "Clear", &[]), false),
        (method("void", "RemoveAt", &["int"]), false),
        (property("int", "Count"), false),
        // Another result, other parameters and an indexer never written to fill nothing.
        (method("Cell", "Contains", &["object"]), false),
        (method("void", "Insert", &["int", "Cell"]), false),
        (property("Cell", "IsReadOnly"), false),
        indexer(false),
    ];
    let stubs = runtime_interface_stubs(&listed, "", &own);
    let has = |line: &str| stubs.iter().any(|stub| stub == line);
    for filled in [
        "void System.Collections.IList.Clear() => throw null;",
        "void System.Collections.IList.RemoveAt(int index) => throw null;",
        "int System.Collections.ICollection.Count => throw null;",
    ] {
        assert!(!has(filled), "{filled}\n{stubs:#?}");
    }
    for asked in [
        "bool System.Collections.IList.Contains(object value) => throw null;",
        "void System.Collections.IList.Insert(int index, object value) => throw null;",
        "bool System.Collections.IList.IsReadOnly => throw null;",
        "object System.Collections.IList.this[int index] { get => throw null; set => throw null; }",
        "System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() => throw null;",
    ] {
        assert!(has(asked), "{asked}\n{stubs:#?}");
    }
    // One written to fills an indexer read and written.
    let stubs = runtime_interface_stubs(&listed, "", &[indexer(true)]);
    assert!(
        !stubs.iter().any(|stub| stub.contains("this[")),
        "{stubs:#?}"
    );

    // A class whose own members fill every one writes none, and no comment over them.
    let project = Project::default();
    let idisposable = TypeKey(0xBB20_0000_0000_0001);
    let mut names_listed = Names::default();
    names_listed
        .types
        .insert(idisposable.0, "System.IDisposable".to_owned());
    names_listed
        .functions
        .insert(FunctionKey::new(PROGRAM, 0x40), "Dispose".to_owned());
    let mut disposed = class(0x7A, ClassKind::Class);
    disposed.interfaces = vec![idisposable];
    let mut dispose = member(
        Role::Method,
        false,
        function(0x40, 1, Returns::Void, Vec::new()),
    );
    dispose.slot = Some(4);
    disposed.methods = vec![dispose];
    let unit = Unit {
        program: PROGRAM,
        imports: Vec::new(),
        classes: vec![disposed],
        functions: Vec::new(),
        front: None,
    };
    let text = file(&unit, &names_listed, &project, Options::default()).text;
    assert!(text.contains("public virtual void Dispose()"), "{text}");
    assert!(!text.contains("throw null"), "{text}");
    assert!(!text.contains("no functions of the program"), "{text}");
    // Under no name of its own the member fills nothing, and the interface's is written.
    names_listed.functions.clear();
    let text = file(&unit, &names_listed, &project, Options::default()).text;
    assert!(
        text.contains("IDisposable.Dispose() => throw null;"),
        "{text}"
    );
}
