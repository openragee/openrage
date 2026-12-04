# GTA VI script decompiler

OpenRage reads a compiled GTA VI script and writes it as C#-like source: classes, methods,
`await`, `foreach` and structured statements where the code proves them, and the lower form
where it does not. The command line, the MCP server and the app all read through
`crates/io/or-gta6-script/src/`, and nothing of a program is ever run.

## What is read

A GTA VI script is a program for a managed virtual machine: 64-bit cells, objects with a type at
their head, arrays, boxing, virtual calls by slot, delegates and compiler-made state machines.
Two front ends give the passes the same form.

| Front end | Input | Code |
|---|---|---|
| Compiled program | a deciphered program, as a file or as an entry of an RPF9 archive | `program.rs` (the container), `opcode.rs` and `decode.rs` (the instruction set), `lift.rs` (stack code to expressions and blocks) |
| Lifted listing | the text another decompiler writes from the bytecode, one statement an instruction | `listing.rs` |

Of a compiled program the reader takes the container (functions, types with their fields and
method records, imports, the functions the engine calls by name) and every instruction of its
code. A string constant prints in the code that uses it, and `--strings` lists the strings the
code pushes. A file that
is not a program and one whose code does not decode are refused with an error, and a function the
lifter cannot settle is written as a comment that says why, with the rest of the program around
it. The container has no exception table, so a program states no exception region and no
`try`, `catch` or `finally` is ever written.

`openrage-cli script compiled` prints a plain instruction listing of the same bytes with none of
the program's tables (`compiled.rs` and `disasm.rs`, which read the one instruction table of
`opcode.rs`), so it lists a body the container reader refuses. It names a native by the address
table the user's listings gave; it lifts nothing.

### Editing a compiled program

`compiled_asm.rs` reads a listing back to the bytes it prints, the exact inverse of the
disassembler: every opcode assembles from its own line to the same bytes. A line's offset column
is its label, so a target that names one goes where that line is laid and any other stays the
code offset it names; a line may also be a mnemonic and operands alone, and `NAME:` labels the
next line. `compiled_edit.rs` lays a function again from such a listing. One no longer than the
function is laid in its place and padded with no-ops, so the body keeps its length and goes into
a patched copy. A longer one is laid after the last function, before the eight zero bytes every
program's code ends with, and the old entry becomes a jump to it: the code grows into the zero
bytes before the next section, or the whole code region is laid again at the body's end, where
the build keeps two programs' code too. Such a body goes into a patched copy only where
`rpf9 fits` says the entry's chunks have room, else into a rebuilt archive, which the game
refuses at mount. A switch's cases are counted from the switch, so their table in the pooled data
is written again, and refused where another switch shares it. A native call is pointed only at a
native the program already calls with the same counts: a row of the program's native table is
enciphered by a rule not decoded, so none can be added. No run of the game was made with an
edited program.

⚠ A compiled program stores **no identifier as text**, only hashes, and calls a native by the
address of its handler. Every name in the output therefore comes from a list the user supplies,
and a hash no list names stays a hash.

## Levels

`--level` says how far the output is taken from the bytecode.

| Level | What is written |
|---|---|
| `lifted` | the front end's own form in a listing's syntax, one class of the program's functions; no pass runs |
| `structured` | functions of `if`, loops and `switch`, with a labelled `goto` only where none fits; no source construct is rebuilt |
| `source` | a `static partial class` named as other programs call the program (`a.b` is the class `b` in the class `a`, each partial, so that the programs `a` and `a.b` compile together) holding the globals and statics the code names and the free functions, the runtime's types by their short names under `using` lines and a negative `int` in hex `unchecked`, all three `file-class`'s, then the types with their members, and every source construct a pass proves |

`script decompile` and `script export` default to `source`. `script lifted` defaults to the four
first passes (`values`, `types`, `structure`, `names`) at `structured`, which is what it printed
before the others existed; `--no <pass>` alone leaves one of those four off, and only `--level`
moves it to another level. Its first lines say which of the two it ran.

## Profiles

At `source`, `--profile` says which readings are written. `source`, the default, also writes the
likely readings: a reading of a value's bits or of its use (`floats`, `tests`, `hash-values`,
`widened-ints`), a parameter's type read from most of its calls (`likely-params`), a slot's name read from its shape or its interface's order (`slot-likely`), a variable's name
derived from what it is handed, given or used as (`role-names`, `native-params`, `stated-roles`,
`across-names`, `shape-names`), a variable of an
iterator's or an `async` method's frame handed whole to calls taken to be filled by them, as the
compiler keeps every variable live across a `yield` or an `await` in a field (`filled-locals`),
and a field of a state machine whose address is handed to a call taken to end where the next
field the function reaches starts, where no type declares it (`field-refs`), and code every jump
out of which goes to one place read as a local function whose calls were copied in (`inlined`), each said where
the words are; the header names them all as every likely reading, or those it leaves out where they are
fewer. `exact` turns every one of them off, so the file holds only
what the code or a list states. `script passes` marks the passes of a likely reading, and a
line of the header names the profile that wrote the file.

## Header and words

A source of true C# opens with at most six comment lines: the program and what it was read from,
the level, the profile and the passes off, the lists by count with the natives called and the
places a natives list's word typed, as many as fit the line or else their count, the functions,
those with no body, the `goto`s left and the slots named, and the imports, as many as fit the line. What the words of the decompile mean (`Cell`, `f_10`, a likely float, a hash
written as its text, and the rest) is said once: an export writes every sentence in
`CONVENTIONS.md` and each source names that file in its last header line, and a source written
alone, by `script decompile`, ends its header with the sentences of the words it uses, read from
its own text.

## Passes

`openrage-cli script passes` prints every pass with the level it belongs to and marks the names
that rebuild nothing yet, and `--no <pass>`
leaves one off, so the code it would have rebuilt stays in the lower form. The rule every
reconstruction follows: it fires only when its whole pattern matches, it keeps a way back to the
form it replaced, and it can be switched off by name. A pass that is unsure leaves the code as it
was.

- **Values and flow**: `values`, `escape`, `forward`, `dead-loads`, `constants`, `coalesce`,
  `interproc`, `aggregates` fold temporaries into their uses, forward stores to loads, merge
  copies and carry signatures across calls. A call through a virtual slot yields the kind every
  function the slot holds down its line of types proves, and none where one of them proves
  nothing. `wide-joins` makes a value of several cells carried to a join in a row of one-cell
  temporaries one variable, where a clear of the row or a read of it as one group shows its
  width. A temporary given a value in each arm of an `if` is one choice `c ? a : b`, whose arms
  may call or choose again, and only the arm taken runs. `repeats` sends a test that repeats the one its block was
  entered by the way that one went.
- **Kinds**: `types`, `kinds`, `signs` give a variable a declared type where every read and write
  agrees; a variable of no proved kind is declared `Cell`, and a 32-bit reading of it is written
  as a cast. A field of one byte that every program only ever stores a truth to and only tests
  for zero is a `bool`, and so is the result of a native that every program only tests, or only
  hands back from a function every call of which only tests it. A pointer, like a reference, is
  compared with `null`. A variable every
  assignment of which makes an array is an array of that element type. A value of two cells that
  the code only takes from natives, compares and hands back to them is declared `Handle`, a word
  the header explains, and so is one copied whole from or into a `Handle`, or compared with one, or
  compared as the runtime compares a `System.Guid`, and a value handed whole to a parameter the
  callee's signature, or a natives list, states a `Handle` or a `Vector3` is of that kind. A value of several cells that an instruction storing, making or unboxing
  the whole value names, a `box<T>` of it, or a method of the value
  type `T` called on its address, or a builtin's constructor handed its address, names is of type
  `T`, and bytes taken out of a whole variable
  are its field, read as the unsigned number they make up. A parameter every call of which, from
  functions that every call names, passes an `int` widened by its sign is read as an `int`;
  where nothing in the function reads it as a kind, `widened-ints` writes it `int`, the likely
  reading of how its cell is filled (a float's four bytes are moved alike), and with the reading
  off it stays a cell. A
  parameter of one cell every call of which hands an object of one line of script types, or
  null, is of the nearest type they all are: an object made, a cast, the receiver of a member,
  a parameter passed on, a result or a field the project types. The project settles these in
  rounds, a parameter typed in one typing what it is passed on to in the next, and leaves
  untyped a function a reference is taken of, one code no part read may call, any cell an
  argument of unstated cells may fill, and every function of a program read from a listing,
  which states no type table. The functions a slot holds down a line of script classes under
  the runtime's object type take one type a cell, from every call through the slot and every
  call by name of any of them, and stay untyped where the runtime may call the slot itself (one
  of its object type's, one of its own interfaces', a class of its own above them), where a
  delegate of the slot is taken, or where a program of the line was not read whole. In the
  same rounds the one cell a function hands back is of the nearest script type every `return`
  of it hands back, where each is one of those or null, whoever calls it; a `return` of what may
  be anything, or of a constant other than null, leaves it untyped. A call through a slot of
  such a kept line hands back the nearest type every function of the line does. The same
  rounds carry plain kinds (switched by `call-kinds`, beside `interproc`): a parameter cell, a
  result or a kept line's result every way into which hands a value of one plain kind (a truth, an
  integer of 8, 16 or 32 bits of one sign, a hash, a float) is of that kind, and its function reads
  it as that kind without a cast. A result or kept line of no single plain kind whose values widen
  their cell alike carries its proved width apart from its return type, so a caller drops the
  matching cast. A value is of a
  plain kind by what its form proves (an operator at that kind, a truth, a runtime call of one
  answer), or as a parameter or a result so typed. A load, a cast or an element read of fewer than
  eight bytes says only how the cell is widened, since a float's four bytes are moved as an
  `int`'s and a truth's byte as a byte's: beside values proved of a kind it is of that kind where
  its widening is the kind's or reads as the same value through it (a byte beside `int`s), and
  alone it types nothing. A constant is a bound, of every kind that holds it, but a truth or a
  plausible float the reader writes as one is of that kind. Two kinds are no kind, never the wider
  one, and a whole cell of eight bytes may be anything. A plain kind is given only to a cell, a
  result or a slot result of no kind before, in every function of its line, and never to a cell
  its own function assigns; only where everything passed on to it is of it too (a parameter no
  call reaches, or one nothing types, may hold any cell); and through a slot only where the type
  called through holds a function of the one line the call runs. `--no interproc` or `--no call-kinds`
  takes every plain kind back, as a project built with it off holds. With `native-types` and a
  natives list that states result types, a native's stated result enters the rounds as the list's
  word, and a field stored only values stated so carries that stated kind apart from proved fields:
  what is typed so is kept apart in the project, named place by place in the header, proves nothing
  of the cell above 32 bits, and goes with `--no native-types`. A
  constant of no proved kind whose bits are those of a round float keeps its bits and has the
  float written beside it as a comment, `0x3F800000 /* 1.0f */`: the bits alone prove no kind.
  `floats` writes such a constant as the float itself, `35.0f` or `0.3f`, where it is assigned,
  stored, passed or returned and is a round float or one that four decimal digits write: a
  reading of the bits and no proof, which the header says and `--no floats` takes back. An
  operand of a comparison or of arithmetic keeps its bits and the comment, since C# would
  compare floats there, and a hash is never read so.
  `in-place` writes an object, an array or a delegate where the statement after it reads it,
  `this.f_10 = new T { f_8 = x };`, `M(x.Name, 1);`, `return new T();`, where that statement
  is its one reader and takes it whole. The text then works that statement's other operands out
  before what is made, so what is made runs no call unless nothing else is worked out, and no
  argument before it calls; a local an address handed out may reach keeps its own statement.
  `tests` writes a test against zero of a call's result of no proved kind with no cast,
  `f(x) != 0`, where the code tests its low 32 bits, and writes the test of the whole cell
  against `0L`, so that the two never read alike; a variable keeps the cast that says how much
  of it is tested.
  `hash-values` writes a number of 32 bits as `Hash("text")` wherever it stands, a case label
  too, where a list holds a text that hashes to it and the number is 65,536 or more and below
  the last 65,536: a reading of the value, which a number may meet by accident, said in the
  header and taken back with `--no hash-values`; without it only a hash a native's listed
  parameter vouches for is written by its text.
  `native-types` writes what a natives list states of a native's parameters and result. The
  list is read at every level by the cells the GTA VI code hands and takes for each type:
  `Vector3`, `Entity`, `Ped`, `Vehicle`, `Object`, `Pickup`, `PersChar` and `PropSet` two cells,
  every other type one, and a call fits the list where each argument fills its parameter's cells,
  a handle of two cells handed whole or a cell at a time. With the pass on, a `Player`, a `Cam`, a
  `Blip`, an `Interior`, a `ScrHandle`, a `Prompt` or an `ItemSet`, which the code holds in one
  cell as a number, is an `int`. The printer then writes a native's stated result as that kind, so
  that no cast says it again, `f(x) != 0` of a stated `BOOL` as `f(x)` and `f(x) == 0` as
  `!f(x)`, and a stated number tested in its 32 bits without the cast; hands as `ref x` the
  address of a variable a stated pointer reaches within; and declares a local by the handle type
  the list states of every value it is given (a native's result, a copy of such a local, or zero),
  `Ped` or `Vehicle`, `Entity` where two of the world's kinds meet. The four bytes a `Vector3`
  variable holds at 0, 4 or 8, or a native's result the list states a `Vector3` of holds there,
  read as a float or given to a float variable are `v.X`, `v.Y` and `v.Z`, and a zero of the kind
  `Hash` is `0`. The list is another title's statement, which the header says, and the code's own
  casts and tests stay in the function, where the checks hold them.
- **Casts**: `implied-casts` leaves out the cast a typed place says in true C#: a value of no
  proved kind, a `Cell`, put in a variable, a field, a parameter or a result of an integer is its
  low bytes as that integer, an integer C# widens unasked goes in bare, and a read of a field the
  text names, as wide as the integer it is declared or of no kind, is that integer. A value whose
  text may be of another kind keeps its cast: a call of a script function is of the result its
  head says, a native's of the result its list states, a global of the kind its program declares
  it, a call of the runtime of the result the runtime gives it where that is known (`int` of
  `Convert.ToInt32`, `GetHashCode` and `CompareTo`), and a read of four bytes where the class
  declares a field of another width or kind is no read of that field; the first bytes of what a
  variable holds, `*p`, name no field. A switch whose every label an `int` holds compares the
  `int` the code compares. The header says the convention, and `--no implied-casts` writes every
  cast.
- **Enums**: `enums` writes a value of an enum as C# writes it where the place that holds it is of
  that enum. A switch, a test `==` or `!=` of 32 bits and a constant stored, on a field the
  program declares of an enum or on a variable of an enum of four bytes, write each value as
  `E.Member` where the enum's declaration names it, as `(E)3` where it does not, and a zero as `0`,
  which C# takes for any enum; a label a narrower field never holds leaves the switch in numbers.
  With `hash-values` on as well, a switch of 32 bits whose labels are two values or more, one of
  them a hash, all of the one enum of the project that holds every one (of several, the one the
  program defines), on an integer of no other kind a type or a list states, never a float or an
  address, is written `switch ((E)x)` where a list names `E` or a label is a member; and a value
  of four bytes no list names a member for is named, in the declaration and wherever it is
  written, by the text a list hashes to it where that text is a name C# takes: readings of the
  values, which the header says and `--profile exact` leaves out. A constant of a proved `int`
  that is the largest one is `int.MaxValue`, of a `uint` `uint.MaxValue`, except as an operand of
  `&`, `|` or `^`, where it is a mask. The read-back reads `E.Member` as the value the declaration
  gives it.
- **Declarations**: `modifiers` writes what C# needs of a declaration to bind: `internal` on a
  member that code of another class or of another program reaches (a call, a delegate made of
  it, a field read, stored or given in an initialiser, a global named; every member another
  program may name where the project does not close that program), `public` on the filler of a
  virtual slot, as an interface's members and every override are, `internal` on a nested class,
  and `unsafe` on a type whose text holds a pointer, `*p`, `&x` or `p->f`; a struct's or an
  interface's slot filler is not `virtual`. `implied-this` writes a member of a method's object
  by its name alone, `f_10`, `Method_3(p1)` and the delegate `Method_3` for `this.f_10`,
  `this.Method_3(p1)` and `this.Method_3`, where the member is a field by its offset or a method
  by its offset or slot and the method's text names nothing else so, nor the file a static member
  so; a value an object initialiser gives a field of the same name keeps its `this.`. The reader
  reads such a name as the receiver's member, unless the function declares a variable of that
  name, and a bare method as the receiver's or the free function of that name, which C# tells by
  what the class declares. `declared-used` declares only the variables the text names: one whose
  every use a construct took in is declared nowhere. `zero-init` gives each variable declared at
  the top the zero it starts as, `Cell local_1 = 0`, `bool b = false`, `void* p = null`, `T t =
  default`, where its first mention is no assignment at the top of the body, as C# reads no
  variable before it is assigned on every way there; the reader takes such a declaration of a
  variable the source level declares at the top for no statement. A switch's sections are one
  block, as C# holds them, and each is entered at its label: a variable two sections mention is
  declared at the top of the function, never in one section.
- **Spellings**: `truth-ops` writes a bitwise operator of two truths, `(a == 0 | b == 0) != 0`,
  as the truth of truths it is, `a == 0 | b == 0`, as C# compares no `bool` with an `int`.
  `unsigned-complement` writes the complement a bitwise operator works into an unsigned place
  with, `x &= ~16U`, as the place's kind; only a bitwise operator as wide as the place or wider.
  `head-lay` lays a function's head on one line where it fits once the runtime's types have their
  short names, puts its offset's comment over it where only the head fits, and lays a function
  with no body's comment at the width.
- **Statements**: `structure`, `gotos`, `switch-on`, `for`, `conditions`, `tails`, `inlined`, `case-bodies`,
  `default-last`. `default-last` moves a switch's `default` section after its cases where it leaves, the
  section before it leaves and the last one is given the `break` it left by, so no way through the switch
  changes. `conditions` writes a
  truth chosen by an `if` as one condition, `x = a && b`, and an `if` alone inside another as
  `if (a && b)`. `tails` writes a `goto` to code of at most three statements with no call that
  then leaves, as a `return`, or as a `break` or `continue` of the construct the `goto` stands
  in, or that runs on to where the `goto` would, as a copy of that code where the `goto` stood: those statements are written more than
  once, which the header says, and code no jump reaches any more is dropped. `inlined` writes the
  jumps that most likely are what a method the compiler copied into its caller left, its `return`s, as the call of a local
  function `inlined_N` declared where the copy stood (a likely reading, which the header says): the copy, from the outermost construct the
  jump leaves to the last statement that jumps, is its body and each jump its `return`, and the
  statements between it and the label run under `if (!inlined_N())`, the call saying whether it
  left early, or under `if (a && !inlined_N())` where the copy is all of the one arm of `if (a)`.
  Only a copy that leaves in no other way is written so: no `break`, `continue` or jump
  of the caller and no label a jump from outside enters, and a `return` of the caller only where
  every one hands back nothing or one constant and the copy runs on to the label, the call then
  saying it returned, `if (inlined_N()) return;`, in a function that does not await; a `continue` of the loop whose body the
  label ends goes where the jump goes, and is one. A copy that jumps into the start of an arm of the
  next `if` is called in its test, `if (inlined_N() || b)`, and copies that jump further into its
  only arm are, with what the arm runs before the label, the call that is the test,
  `if (inlined_N()) { .. }`. Code at a label that leaves the function on every way, which only jumps
  from before it in its list reach, is a local function each jump returns the call of,
  `return inlined_N();`. A switch over tests every such jump of
  which leaves it from no loop inside it is written with those jumps as its `break`s, and a jump to
  the start of another case of the switch it stands in, which nothing outside the switch jumps to,
  is the `goto case` C# writes. The name and
  where the copy began are the decompiler's, which the header says. Where jumps from inside an `if` or
  a `switch` go to one assignment with no call that ends it, that assignment is written at each
  jump, then the local function's `return`, and the `if` is the local function's body (`x = 0;
  return;`): the one statement written more than once, which the header says. A jump
  to the label from outside the copy stays the jump it is. `case-bodies` moves code that only jumps
  reach and that ends by leaving into the body of a case that is a jump to it alone, where every
  jump to it is such a body of one switch, the others then `goto case`, and code a body of a switch
  holds past a statement that leaves, which one other body's only statement jumps to, into that body.
- **Names**: `names`, `hash-text`, `native-params`, `role-names`, `locals`. `locals` names a
  `v_` or `stack_` variable no rewrite took out by its kind, `flag`, `num`, `obj`, `callback`,
  `cell`, `cells`, as the local a source holds such a value in: its address is taken, it holds
  several cells, it is read twice or assigned twice, or it holds a value across statements. The
  header says such a name is the decompiler's. One assigned once and read once by the statement
  after keeps its slot name, and a lambda's takes no name its binder's text holds. `hash-text` writes a constant
  as the text of its hash only in a cell a user's list says holds hashes; a variable handed to
  such a cell holds hashes, so the labels of a switch on it are written as texts too.
  `role-names` names a variable by what a list names: the native or method whose result it
  holds, the native parameter it is passed as, the field it is read from or the one field it is
  only ever stored to, the type of the object it holds, or the script type it is proved to hold
  where a call or a load gives it its one value, or the method a delegate it holds is bound to.
  A native whose listed name starts with `_` is a guess and names nothing. A variable given an
  array's length is `length`, and the element a `foreach` reads is the singular of the field it
  goes through, else `item`. An integer that only the heads of `for` loops write is `i`, `j` or
  `k` by depth, and loops side by side that each declare it in their head share the letter.
  `stated-roles` names a local every value of which is a handle of one type the natives list
  states, its address handed only to natives that write such a handle into a local as wide as
  it, by that type (`vehicle`,
  `entity` for two of the world's kinds, `prop` for an `Object`), however the native is named, one
  handed to parameters of several names by the narrowest handle they take, and a parameter never
  assigned by the script type a list names that it is proved to hold (an interface's without its
  `I`).
  `across-names` carries names between the functions of one program, in one order: a variable's
  own body first, then the parameter of the program's function it is handed to whole, then what
  every call hands a parameter whose address is never taken where every way in to its function
  is a call in sight (nothing outside the program reaches it, it fills no slot and no delegate is
  made of it); a local holding
  a call's result takes the role every `return` of the function hands back, one given only copies
  of variables of one role takes that role, and a constant among a local's values (a reset, a
  start) counts as no other role. An export's first round names each program's functions alone,
  and its second names a call of another program's function by those names.
  `shape-names` names a local given once the element of an array at the index of a counted loop
  it is in that loop's item (the singular of a named field it goes through, else `item`), a number
  given one value that a loop counting from nought up by one stops
  before `count`, a number that indexes an array whole `index`, a flag a loop sets to one
  just before it stops and given no constant but nought and one `found`, the value a swap holds while its place is written `temp`,
  a delegate made of a method no list names `handler`, and letters a loop's counter of no proved
  kind.
  `slot-names` and `slot-likely` name virtual slots no list names, as below; an export writes
  every slot name it used to `slot-names.tsv`, a names list another run reads.
- **Classes**: `fields`, `field-layouts`, `classes`, `receivers`, `constructors`, `operators`.
  `field-layouts` switches the extra project readings over typed variables, chained field folding
  and `&f_X.f_Y` field-address sugar (`--no field-layouts` leaves base `fields` alone). An access through a
  variable the kinds pass proves holds an object of a script type is a field of that type, where
  the bytes lie in the type and no field the layouts state overlaps them; such a field is
  declared in its class with the width every access of it takes and no proved kind. One of
  four bytes, `Bytes4`, is read bare where the read widens its bytes by their sign, as an int's
  are, and under `(uint)` where it widens them with zeroes, and a value stored to it is written
  with no cast: the declaration states the width, and the header says the rule. A
  reference field is of the most derived script type every call on what it holds is made as,
  where every object a store seen puts in it is of that type. Such a field of a generic
  instance that code reaches through past the bytes of that type holds the one argument of the
  instance that is of that type and holds every byte reached: the code casts where its source
  does, so what it reaches with no cast is a member of the field's declared type. With no call,
  a class's reference field holds the nearest type of what every way into it puts, objects of a
  script type or arrays of one, read from no object up until nothing changes: every store, copy
  of bytes and address handed on, in a statement, a test, a switch or a returned value, is read
  with what its base and its value are made of, and a function no pass reads for its fault
  handler, or that does not lift, puts what is not proved wherever it stores or hands on an
  address. A store through a base of no proved type may write that offset of any class: one of
  null changes nothing, one of an object of a proved type adds that type, one of what is not
  proved leaves every field there untyped; so does an address at or below it handed on but to a
  native, and a copy of bytes over it. `script
  export` reads every program's code twice more once the project is settled, each time with
  what the reading before typed, so that the accesses through such variables and through a
  member's receiver add to the layouts too. A reference field no call types that code reaches
  through, itself, through a variable assigned it once, or through a parameter it is handed to,
  holds the least derived type above an object stored in it that holds every byte reached: its
  declared type holds them and lies above every object stored. A store of a value whose type
  the project proves (a call's result, a parameter, a field) counts as one of that type there.
  Two
  whole variables compared byte by byte are compared with `==`. `properties` writes a call of an
  accessor `get_X` or `set_X` on its receiver as `x.X` and `x.X = v`: the runtime's, and with
  `accessors` on a virtual slot's under the name a list or the slot rule gives it, a script's
  method proved on its receiver, and a direct call of a member its class declares as that
  property, but a base's run on `this`; `accessors` also declares the properties and indexers
  below. `get_Item` and `set_Item` are the indexer, `x[i]` and `x[i] = v`, where the
  receiver's type is written, and otherwise the calls they are; a value's accessor handed the
  address of a whole variable of a written type, or of a field, is that place's; a getter whose
  value is dropped is given to the discard, `_ = x.X`. A member declared under an accessor's name
  is declared as the property where it takes nothing and yields a value, or takes one value and
  yields none, and it is the one accessor of that property in its class. An indexer's getter, of
  `Item`, is declared `T this[I i]` where no other getter of its class is written with its index,
  with the one setter written with that index and that type (a pointer and a cell of no proved
  kind taken alike where no setter is written with them exactly), `get` and `set` in one
  declaration; an accessor of `Item` that pairing leaves out stays a method. With
  `fields` on, a field is written `p.f_10` after a variable of one cell, through what it points
  at, and after a variable of several cells, of its own bytes, and an access through an address
  moved by a constant is the field it lands on where the layouts have one there; the bytes of a variable of one
  cell are `(&p)->f_10`, or the variable shifted down, `(byte)(p >> 32)`, and `->` stays after a
  global and after an expression. `runtime` writes a call of the runtime's own library that a
  user's list names, and that a table of the library's public members holds, as C# writes it: a
  method on its receiver (`d.Clear()`), a static property (`Task.CompletedTask`), a construction
  as `new T(a)`; any other stays a call. Before its first function a source declares each global
  and static its code names, of the kind the program or the project states of it, else `Cell`.
  An enum declares a member for each value of it a list names, one value a name, and a value of
  it stored to a field or switched on is written `E.Member` only where that member is declared.
- **Compiler expansions**: `await` reads a kick-off and the step function it calls as one
  method, `async Task<T>` where its state machine gives the task a value, `async Task` where the
  kick-off hands back its builder's task and `async void` otherwise, and writes what is awaited in place, `await f(a)`, where the variable it was kept in
  is used nowhere else; a state machine whose step function is read into its kick-off is left
  out where the project holds the program and nothing else written names the machine, and, in a
  program another imports, only where the project proves no other program reaches its methods
  or its start function or names its type by a name it resolves (code that names a type by an id
  no table resolves writes no name of it; a project written before this proves nothing of the
  kind); a
  start function nothing written calls goes with it; `async-locals` reads more of a state
  machine: a test of the state that runs one way on every way the method runs, as the guard of a
  `finally`'s cleanup, leaves sight, and so does a suspend path's way through it; a second test of
  a state is read where every state the one body holds there leads on; the machine of a call
  made in line inside a loop is no variable of the frame where only that call's set-up stores
  into it. It writes the fields of a method's state machine as its variables, a field a parameter
  is copied into as that parameter and any other as a local past the frame (a field narrower than
  a cell is read as its load reads it, `(byte)p1`, or assigned what its store keeps); writes each
  call of a method whose kick-off the compiler wrote in line where it is called as `M(a, b)`, its
  step function as the `async` method `M` that takes the fields every call copies a value into,
  where every way to the step function in every program is such a call, all copy the same fields
  by as many bytes, each filling its field, and the step writes every other field before it reads
  it (the export reads every program once before it writes any, and the project it writes holds
  what they agree on; a program that does not read, or holds a function that does not lift,
  leaves nothing of what it imports agreed); writes such a call another program makes of a step
  function read into its kick-off as the call of the kick-off, where the kick-off copies only its
  parameters and constants into the machine and every such call copies the same fields by as many
  bytes; writes the call that hands the builder the method's result as `return v;`; and leaves
  out a function only what the compiler wrote out of sight calls, as the builder's code an await
  hands control back through; `iterators` reads the `MoveNext` of a class the names say implements
  `IEnumerator` (its state at 8 tested where it starts, each state's first statement storing the
  running state, each way out handing back `true` after the value and the state are stored, or
  `false`, and nothing else touching the field the value is stored in) as the body of an iterator:
  each yield `yield return v;`, every other way out `yield break;`, the one the body ends in
  unwritten, the states a `try` stores out of sight; where one function, or several alike, only
  makes the enumerator and what each field holds when it first runs is a constant, the maker's
  receiver or one of its parameters (through `GetEnumerator`'s copies, every way of it agreeing),
  that function is written with the body, `IEnumerable<T> M(..) { .. yield return .. }`, the
  fields as its receiver, its parameters and locals the body assigns first, and the class goes where
  no text and no other program names it; `lambdas`, `delegates`, `events`, `foreach`, `using`, `lock`,
  `compound`, `initialisers`, `null-ops`, `concat`, `ref-out`. A `using` is written only of a
  variable disposed, where it is not null, on every way out of the statements after it, and a
  `lock` only of a monitor left on every way out. A `foreach` over an enumerator held in place,
  a value made from the collection and advanced by its own method, is the loop the code runs,
  which disposes of the enumerator in no way where C# would dispose of a disposable one: the
  header says so. So is a list's own enumerator the compiler copied into the loop (the list and
  its version taken, then at the top of each round the version and the count asked, the item
  read and the index stepped), where the body takes the item into a variable at once and names
  nothing else of it, or reads it in place (a variable `item` is made for it); a search's value for
  nothing found, which the body gives only on a way out of the loop and reads nowhere, is given
  before the loop. That list loop is `list-foreach`'s, beside `foreach`. `compound` also writes `place += h` and
  `place -= h` for a call of the runtime's `Delegate.Combine` or `Delegate.Remove`, by the names
  a list gives them, whose first operand is what the place it stores to holds. C# also disposes and leaves where a fault ends
  the block; a program states no exception region, so no fault is caught there and the two read
  alike. A lambda bound outside every loop, or in a loop whose body declares its closure object,
  by a function that jumps nowhere back, is written as `=>` where it is bound, whatever its length,
  and so is a lambda another lambda binds, inside it; one bound at several places (a helper the
  compiler copied) is written at each only where its body is one value or a block of at most
  `COPIED` statements, a branch counted with each statement it holds; any
  other is written by its function's name, and so is one, in a program another imports, that the
  project does not prove unreached from other programs. A closure class every lambda of which is
  written in place, or that has none, and whose object reaches nothing but those lambdas, is left
  out with the classes nested in it (`closure-bodies`, beside `lambdas`, which also switches
  loop-body allocations, multi-site bounded copies and bare method delegates) where the project
  holds the program, and, in a program another imports, only where the project proves no other
  program names its type or reaches its lambdas. A field given once a variable that keeps its value
  reads as that variable; any other field the class states of one cell, of one, two or four bytes
  each store writes whole and each load reads within (and of an int's four bytes, each step steps),
  or of several whole cells, is a local of its own (one of one, two or four bytes of the field's
  kind where that kind is a number of that width, else of the integer a load of that width reads,
  and read as another width by a cast), named as a list names the field, or by a new slot past the
  frame's where no list names it or the name is taken, that the function and its lambdas read and
  write, and whose address goes where the field's went to a function the project bounds to the cell
  and that keeps nothing; a field given the object of the lambda that binds the inner one reads its
  fields as that lambda's binder reads them (or as `this` when the outer class stays written), and
  what the making builds before a field is given it moves with it; `--no lambdas` or
  `--no closure-bodies` writes it. A lambda's variable that would hide its
  binder's object, or a variable it reads in place, is written as its name followed by the
  lambda's offset, `local_0_00277D`. Another program's function bound to an object is written
  `x.func_X` where the project proves it a member its program writes in a class, this program
  imports that program, no list names the function and no function of this program or of another
  it imports stands at that offset, and `new System.Delegate(x, ..)` otherwise. `events`, `concat`, `using` and `lock`
  read a call only by the name a user's list gives it, so without such a list they rebuild
  nothing. An
  address handed to a call is written `ref x` where the callee is proved to reach `x` alone and
  keep no address, `out x` where it is also proved to write every byte of `x` before it reads any,
  on every way through (a variable made zero just before such a call as `F(out var x)`), and `&x`
  otherwise. A head keeps such a parameter a pointer: no caller is seen where a head is written.
  `boxing` writes `object.Equals(box<T>(a), box<T>(b))` as `a == b` for a type whose values are
  equal exactly where their bits are (never a float), and
  `Convert.ToInt32(box<T>(x))` as `(int)x` where no value of `T` lies past an `int`'s range; a box
  of a builtin integer or `bool` is written as the value it boxes only where a user's list names the
  runtime's type. A
  clear of every byte of a variable is written `x = default;`.

These names are accepted and rebuild nothing yet: `wait`,
`local-functions`, `nullable`, `tuples`, `try`. Their constructs print in the lower form; `try`
waits for a front end that states regions, and a compiled program states none.

A few fixes stay active even when every pass above is switched off because they prevent wrong code
rather than reshape valid code: an `async` state machine is kept raw unless every field read at
entry is accounted for (which hoisting undeclared fields through `field-refs` enables), a variable
mentioned in two switch sections is declared at the top of the function so C# scoping holds, and
names that no longer appear in a written body are not declared.

## The project

A type, a field or a signature is often stated by another program than the one that uses it.
`script export` reads every program of a build folder, an archive or a folder of deciphered
programs, and with `-o <folder>` writes:

- `project.json`: what the programs state of each other (types, layouts, signatures, calls),
  never a name;
- one `.cs` per program, decompiled with that project, under the program's name where a list
  gives one, else its hash;
- `scripts.json`: what was read, where each program is, and with which lists, level and passes,
  with each program's classes and the functions it writes with no body;
- `index.md`: a table to read the folder by, a row a program: its source, its hash, its name
  where a list gives one, its functions and classes, and how many functions were not lifted with
  the names their comments give them, or why the program failed; under it the export's last line;
- `CONVENTIONS.md`: what the words of every source mean, the lists each named and what each list
  named, and the project;
- `prelude/Prelude.cs` and `scripts.csproj`: the words, the helpers and every native of the natives
  list as stubs of the shapes the sources use (a native with the signature its list states, a
  native called by its hash with any arguments), and a project file, so that a C# compiler binds
  the whole folder as one project. A stub does nothing; what does not bind is where the decompile
  is not yet C#: a member of a type nothing proves, a type no list names, a native whose list
  disagrees with how the code calls it. `Hash` is the helper `Hash("x")` there, so a native's hash
  is a `uint`.

The export prints a line of counts a program and a total; `--summary` prints in their place the
programs that failed and the total's counts as a table, a count a row.

`--changed-since <folder>` compares each source, as text and nothing else, with the one the
export in that folder wrote of the same program, which its `scripts.json` says: a program is
paired by its hash where each export states it once, any other by the name of its file. With
`-o`, only a source that differs is written, so the folder holds what changed, while `index.md`
and `scripts.json` still list every program, each with how it compares; such a folder lacks the
sources that were the same, so the earlier export compared with is a whole one. The export prints a line
for each source whose code changed, from the first line that differs, each that is new, each whose
earlier copy did not read, each the earlier folder holds and this export writes no more, and then
how many compare each way. A source that differs only in the comments it opens with, which name
the lists, the counts and the passes, is counted and not named, since a list or a pass that
changes changes every header. Nothing of the earlier export is kept, so comparing two builds of
the game or two versions of OpenRage is reading that short list.

`--function` takes a function by its offset or by its name: the one `--functions` prints, or the
one a list gives the method it is, alone or after the name of its class (`Class.Method`), where a
name two functions carry chooses neither. `--class` adds every method with code of one of the
program's own types, named as a list names it or by the `type_` hash a source writes; a type
whose methods hold no code here, and a name two types carry, are refused.

`script decompile <src> --project <file>` decompiles one program with a project an export wrote,
and a `project.json` beside a program file is read without being named unless `--alone` is given.
`--project auto` builds the project in memory first, as an export builds it, of every program of
the folder the program file lies in, or of the archive an `--entry` is read from and the archives
nested in it; stderr says how far each of its three readings is, it reads at most 4 GiB, and it writes
no file. Without a project a program is decompiled alone, and a function that needs what another
program states is written as a comment saying so; the first lines of the source say which it was.
Output is the same bytes from run to run.

An export works on `--threads` threads (8 by default), a program at a time on each, and starts the
largest programs first in each pass, so that none is left to run alone once the rest are done;
the functions of one program are written by one thread.

## Names

A package ships the GTA VI lists of `assets/gta6_script_names` (a natives list, a handler table and
names lists) in a `gta6_script_names` folder beside the executable; the editor and the CLI read
them before the names folder of the configuration directory, where a file of the same name stands
in place of the shipped one; `OPENRAGE_GTA6_SCRIPT_NAMES` names another folder in place of the shipped
one, and `just dev` sets it, with `OPENRAGE_GTA6_NAMES`, to the folders of `assets/`. No project
ships, since one holds for one build of the game: the editor asks once a session, over the first
script of an archive it decompiles with none, whether to build that archive's (the inspector's
button does it later), and a CLI `decompile` or `disasm` with no project named, beside the program
or in the names folder builds one as `--project auto` does and keeps it there. `--alone` reads and
builds none, which is faster.
The first lines of a decompiled source say which lists named things; `disasm` and the facts of a
program consult no list.

| List | Form | Names |
|---|---|---|
| Natives list (`--natives-db`, else `OPENRAGE_NATIVES`, else what `script download-natives` fetched) | JSON, or `0xHASH NAME` text | a native by its 64-bit hash, with its parameters' types and names and its result's type where the JSON states them (`params`, `return_type`); for a compiled program only together with a handler table, and silently not otherwise |
| Names list (`--names`) | one `0xHASH name` a line, or a tab-separated table under a row of column names | types, programs, modules, methods, fields, and the text of hash constants |
| Word list (`--names`) | one word a line with no hash | candidates: a word names a type, a field or a module only where its own hash is the one the program holds, and a method only while the list is short enough that a chance match of a 32-bit hash is unlikely |
| Handler table (`--names`) | a table whose first columns are `hash` and `rva` | the hash of the native at each handler address, which is how a natives list reaches a compiled program |
| Function rows (`--names`) | one `program:offset Name` a line; the program as a hash of up to eight digits, as `program_` and its eight digits, or by its name; the offset in hex after `0x` or `func_` | a function, on trust |
| Enum members (`--names`) | a table under the columns `enum_type_hash64`, `member` and `value` | a value of an enum, under either reading of its sign |
| Enum texts (`--names`) | a table of texts with an `enum_type_hash64` column | a value of an enum by the text its hash is of, where the text is a name and no member row names the value |
| Likely texts (`--names`) | a table of texts with a `likely` column | the text of a 32-bit hash constant that a hash may meet by accident: written only under `hash-values`, so never by the `exact` profile, nor where a native's parameter vouches for the hash alone; a header lists such a table as likely texts, guesses, and says whether it wrote any |
| Labels (`--labels`) | one `0xHASH _LABEL` a line (`NS::_LABEL` allowed), or a table whose columns name `hash` and `label` | guesses: a native no natives list names, written by its label, which opens with an underscore, with no parameter or result |

A row whose hash is the hash of its name proves itself and names whatever that hash function
names; any other row is the user's own label. A type's record hashes its full runtime name, so a
proved type name is written in C#'s spelling: a nested type after a `.` in place of `+`, and an
instance of a generic type as that type and its arguments, the arity mark dropped and the
arguments of a nested type given to the generic type it is in (`Map<K, V>.Keys`); a name of any
other mark is counted and not written. A class the program holds of a generic instance is declared
under a name C# takes, the last parts of the instance's names joined by `_` (an instance of
`Dictionary<long, Delegate>` is declared as Dictionary_Int64_Delegate), with the instance said in
a comment over its head; a name C# reserves takes an `@`. In true C# a runtime type is written by
its last part, with a `using` of its namespace, where no other type a list or the file names and
no name the code starts with has that part, and a primitive by its keyword.

Without `--names`, the command line reads the `gta6_script_names` folder of the configuration
directory, its files in the order of their names: a file whose name starts with `natives` is a
natives list where it reads as one and a names list
otherwise, any other file a names list where it reads as one and a natives list otherwise, and a
file that reads as neither is said on stderr and passed over. A file whose name starts with a dot
and `project.json` are no lists. A file whose name holds `candidate` holds guesses, whose rows a
loader cannot tell from proved ones, so the folder passes it over and says so; `--names` reads it.
A file whose name holds `labels` holds native labels, which are guesses too: the folder passes it
over and says so, and only `--labels` reads one. A label must open with `_` and be one name, or
the file is refused, and of several labels files a later one's label stands in place of an
earlier one's. A source's first lines say how many natives each labels file labelled, and its
natives line counts the calls written by a label apart from those a list names. A label names no
variable, and a native written by one never counts as named.
A list every row of which proves itself by its hash is read before every other list of the
folder, so that where a label given on trust and a proof name one hash differently, the label's
list is the one refused. The first lines of a source name each list read with how many hashes,
cells, indices, functions or words it named that no list before it did. A builtin's name a later
list gives stands in place of the one an earlier list gave, and the source's names line says how
many each list replaced; one list that names a builtin twice is refused. The app reads the same folder by the same rules,
except that it also tries a file that holds JSON as a natives list first, it takes a
`project.json` from that folder where none lies beside the script, and it reads the folder's
labels files only while **Label natives from the labels files (guesses)** is on in the inspector,
which is off at every start.

## What cannot be recovered

- The names of locals, parameters, and of every type, member and native no list holds. They print
  by offset, slot or hash: `local_3`, `p0.f_10`, `Method_4`, `func_000100`.
  Under `slot-names`, a virtual slot no list names takes the name of any slot it is one method
  with: the slot of the base that declares it, the interface slot it fills, the same slot of every
  instance of its generic type laid out as it is (as many slots, its interfaces from the same
  slots), and a runtime method a vtable holds, named by a builtins list; an interface of the
  runtime a list names holds as many slots as it has members. Under `slot-likely`, a slot of a
  standard library collection interface a list names (`IDictionary<K, V>`, `ICollection<T>`,
  `IList<T>`, the one-method ones and the runtime's own) takes the one member whose count of
  arguments and whether it returns a value every function filling the slot has, where each type
  argument takes one cell; twins of one shape are told apart by what the project proves their
  functions return (an object against an integer or a truth, or a type named as the key or the
  value collection). A slot no name reaches takes the name of another slot of its type that holds
  the same function, where every such slot has one name and no two slots of one interface would
  end with one name; the one slot left of twins whose others are so named takes the one member
  left; and where nothing more is named so, the slots left of a standard interface at least half
  of whose slots are named, each where the order it was measured to hold its members in (accessors
  first, then methods as Mono declares them; the runtime's own interfaces in the ordinal order of
  their members' names) puts it, take that order's members. A name read so is
  a likely reading, since folded code can put two methods in one function and an order holds only
  as far as it was seen, and the source's `slots:` line counts such names apart. A
  slot whose line two names meet in, or whose line holds two slots of one type, keeps its number.
  A label `--labels` gives a native is a guess, not a recovered name, and is written as one, opening
  with an underscore.
- Comments, formatting, and the choice between source forms that compile to the same code.
- The initial values of globals and statics: the container holds none.
- A construct whose expansion a pass does not prove. A state machine whose entry does more than
  load its fields, or whose frame variable is written on the way to an `await` and read after it,
  stays a state machine; the machine of a call made in line, set up again before each call, is no
  such variable, nor is a variable whose address is only ever handed whole to script functions the
  project proves write all of it before they read any (`out x`), or to any call under the likely
  reading `filled-locals`, nor one the entry sets from fields nothing in the function writes (a
  call handed a field's address writes that field, as its type declares it or, under
  `field-refs`, up to the next field the function reaches; an address into the builder, the
  builder). An enumerator whose iterator method is compiled into its caller
  keeps its class, its `MoveNext` written with `yield`.
- Nothing of an exception region: the container states none.

## How it is checked

- `exec_tests.rs` runs a function's blocks on made-up inputs before the passes and after each of
  them and compares every call, every write through a pointer and what is returned, over
  hand-written functions. ⚠ It does not check the printer, and a statement in a block no input
  reaches is compared by nothing. ⚠ With `escape` on, the passes and the check both take an
  address handed to a call to reach the variable it is the address of and no local the code
  proves to be another variable: both runs are made on that premise, so the check does not test
  it. A temporary handed out is known in the events by the order it was first handed out, as an
  object is, so two forms that name their temporaries apart compare alike. A parameter the
  project proves an `int` is made up as one, and a call that hands such a parameter another cell
  fails the check.
- `exec_corpus_tests.rs` (slow tier) runs that check over every function of the folder of
  listings `OPENRAGE_LIFTED_LISTINGS` names, and lifts every compiled program of the folder
  `OPENRAGE_GTA6_SCRIPTS` names and holds each function to what its listing does; it also counts
  the sites of three opcodes that only this suite checks by what holding their function came to. Over the listings and the project
  `OPENRAGE_LIFTED_PROJECT` names it holds the premise above to an independent measure: the
  project states, for each parameter cell of each function, how many bytes from an address handed
  in that cell the function and the functions it hands it on to may touch, and every address of a
  local handed to a function is held to the width the passes take it to reach. An `async`
  method made of a kick-off and its step function is read back into the two, and each is held to
  the function it was made of; each method `async-locals` writes, of the unit of every listing and
  of every compiled program, is written back from what is written and held to the function it was
  written from, and what is written is read back.
- `reparse.rs` reads printed source back to the tree it was printed from, over hand-written
  functions, with a bound on the statements and operands of one function.
  `every_function_written_reads_back_as_the_function` in `exec_corpus_tests.rs` (slow tier) reads
  back every function of the folder `OPENRAGE_LIFTED_LISTINGS` names four ways: the readable form
  after the four first passes; the readable form after every pass, each construct written as the
  statements it holds; the source level's own text, read with the project the printer had; and a
  function with the lambdas it binds written in place. It fails on a function whose text reads
  back as another. ⚠ A form the reader does not read yet is counted by its name and compared no
  further, a function past the bound is counted and compared by nothing, and the source level's
  own text is printed a function at a time, so neither a function whose closure class the export
  leaves out nor an `async` method is read as the export writes it. ⚠ The reader takes the
  printer's own decision of which boxes compare and convert as `==` and `(int)`, so it does not
  test that decision: its unit tests do.
- `crates/io/or-gta6-script/tests/gta6_script_refuses_hostile_input.rs` holds the readers to an error,
  in bounded time and memory, on truncated and corrupted programs and on valid containers whose
  code is hostile.

## Command line

`openrage-cli script --help` has the full usage. A source is a deciphered program file, told by
its first bytes, or an archive and one entry of it (`<archive.rpf> [inner/path] --entry <e>`,
with the key snapshot `rpf9` takes).

| Command | Does |
|---|---|
| `script <src> [--functions\|--natives\|--strings] [--json] [--offset <n> --limit <n>]` | the facts of one program; `--functions` by pages |
| `script disasm <src> [--function <f>] [--class <c>]` | an instruction listing with targets resolved |
| `script decompile <src> [--function <f>] [--class <c>] [--level <l>] [--profile <p>] [--no <pass>] [--project <file>\|auto\|--alone] [--names <file>]... [--natives-db <file>]... [--labels <file>] [--with-classes]` | source; with `--function` or `--class`, the types that hold no code of what is asked are left out unless `--with-classes` |
| `script check <file-or-folder>` | decodes each program and fails on one that does not |
| `script list <archive.rpf>` | the programs an archive holds |
| `script export <build\|archive\|folder> [-o <folder>] [--level <l>] [--profile <p>] [--no <pass>] [--threads <n>] [--names <file>]... [--natives-db <file>]... [--labels <file>] [--summary] [--changed-since <folder>]` | every program, with its project and an index; with `--changed-since`, only the sources that differ from an earlier export's, and a list of them |
| `script passes` | the passes and their levels |
| `script names-search <program\|folder>... [--words <file>]... [-o <file>]` | a names list of the type, field and program names a word search proves, each by two hashes of the name |
| `script names-rank <export-folder> [--programs <folder>] [--project <file>] [--names <file>]... [--natives-db <file>]... [--threads <n>] [-o <file>]` | every id an export still writes as a number (a type, a native, a function, a program, a slot, a field), by kind and by how many places use it; with `--programs`, each slot no list names by the type that declares it and each method record no list names |
| `script names-texts <export-folder> [--by-place] [--threads <n>] [-o <file>]` | every constant of eight hex digits an export writes that may be a name's hash (not below 65,536, not from `0xFFFF0000`, not four set bits or fewer, not four runs of equal bits or fewer, not a float's bits), by uses and by the places it stands in (a native's argument by position, under a cast or as a branch of a choice too, a case of a switch, `goto case` too, a comparison, a store, an element, a return); with `--by-place`, the places by those uses, with the uses each writes as `Hash("..")` already |
| `script natives --unnamed <program\|folder>... [--names <file>]... [--natives-db <file>]... [--project <file>] [--threads <n>] [--json] [-o <file>]` | each native no list names, with its calls and the kinds of their arguments, so that a list can be written where it names most |
| `script lifted <listing.ysc.cs>` | source from a lifted listing |
| `script compiled <file>` | the instruction listing read with none of the program's tables |
| `script compiled <file> --disasm-function <f>` and `--replace-function <f> --from <listing> --out <new>` | one function as a listing, and a listing assembled in its place; see [Editing a compiled program](#editing-a-compiled-program) |
| `script compiled <file> --set-native-call <offset> <native> --out <new>` | one native call pointed at another native the program calls with the same counts |

[MCP_Server.md](../reference/MCP_Server.md) says how an agent reads a script a function at a
time through the `cli` tool.

## In the app

A compiled script opens read-only as a **GTA VI Script** document, from an archive entry of the
Files tree, decompiled on the load worker, or from a deciphered file, at the source level until
another level is chosen in the inspector, which the next script then opens at. It is decompiled
with the `project.json` beside the file, else the one in the names folder, else alone, and the
inspector says which. A program with more than a mebibyte of code opens with its `main` alone
decompiled: picking another function in the outline decompiles it, and the inspector offers every
function. A decompile asked again, at another level or with more functions, runs on a thread of
its own: the inspector counts the functions written, and **Stop decompiling** stops it after the
one it is writing, the script keeping the source it had. A decompile another one replaces, or
whose script is closed, is stopped too.

Over the first script read from an archive and decompiled alone, the editor asks once a session
whether to build that archive's project. A build is the script's job: on a thread of its own it
reads every program of that archive and of the archives nested in it, builds their project as
`script export` does with the natives lists of the names folder, writes it as the names folder's
`project.json` in place of the one there, derives slot names into `slot-names.tsv` beside it, and decompiles the script again with them. The inspector counts the programs found and read, and
**Stop building the project** stops it before anything is written. Once the answer was to build,
a script of another archive decompiled alone has that archive's project built the same way; after
**Not now** nothing is built until **Build project from this archive** is pressed. One build runs
at a time, a script of another archive waiting for it, and an archive is built once a session: a
script of it opened once the build is done is decompiled with the project written, and the
button builds it again, after a build that was stopped or failed or for a script opened while it
ran. A function picked in the outline while the project is being built is not decompiled: pick it
again once the build is done.

The text editor shows the source with highlighting, and **Go to definition** and **Find
references** follow the name under the caret within the script. The outline lists the source's
types, each with its members under it, before its free functions and the functions written with
no body; a head laid over several lines is one row at its first, and the offset a function's
comment notes, at the end of its head or on the line over it, is its own. A click on a row puts the
caret on its head and scrolls the source to it. The inspector states the program's facts, the lists that named things, the level, and
the instructions of the function picked. **Open names folder** opens the folder the lists are
read from. A body the container reader refuses opens as the plain instruction listing where that
reader takes it.
