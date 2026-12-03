use super::*;

fn none() -> BTreeSet<String> {
    BTreeSet::new()
}

#[test]
fn this_is_left_out_before_a_field_or_a_method_no_other_thing_is_named_as() {
    let text = "    void Method_2(Cell p1)\n    {\n        this.f_8 = this.Method_0(p1) + this.f_10.f_4;\n        \
                this.func_00ABCD();\n        this.f_18(p1);\n    }\n";
    let bare =
        "    void Method_2(Cell p1)\n    {\n        f_8 = Method_0(p1) + f_10.f_4;\n        \
                func_00ABCD();\n        f_18(p1);\n    }\n";
    assert_eq!(implied_this(text, &none()), bare);
}

#[test]
fn this_stays_where_the_name_means_something_else_too_or_is_no_member_by_offset() {
    // A name the text writes bare anywhere else: its own head, a field of an initialiser, a local.
    let head = "    void func_00ABCD()\n    {\n        this.func_00ABCD();\n    }\n";
    assert_eq!(implied_this(head, &none()), head);
    // A field an initialiser gives a value is the made object's, and names no bare `f_8`.
    let made = "        local_0 = new T { f_8 = this.f_8, f_10 = 1 };\n        local_1 = new T(2) { f_8 = 3 };\n";
    // Its value of the same name keeps `this.`, which would else read as the field given itself.
    assert_eq!(implied_this(made, &none()), made);
    let other =
        "        local_0 = new T { f_10 = this.f_8 };\n        local_1 = new T(2) { f_8 = 3 };\n";
    let bare_other =
        "        local_0 = new T { f_10 = f_8 };\n        local_1 = new T(2) { f_8 = 3 };\n";
    assert_eq!(implied_this(other, &none()), bare_other);
    // A block's first statement is no initialiser's field.
    let block =
        "        if (p1)\n        {\n            f_8 = 1;\n        }\n        this.f_8 = 2;\n";
    assert_eq!(implied_this(block, &none()), block);
    // A method by a name a list gave, a member of something else.
    let kept = "        this.Update(); local_1.this_f = this.GetType();\n";
    assert_eq!(implied_this(kept, &none()), kept);
    // A method group handed as a delegate is the method's own by its name alone too.
    let group = "        Delegate d = this.func_00ABCD; f_8.f_48 += this.Method_19;\n";
    let bare_group = "        Delegate d = func_00ABCD; f_8.f_48 += Method_19;\n";
    assert_eq!(implied_this(group, &none()), bare_group);
    // A static member of that name the file declares, which a nested class may find first.
    let statics = statics("static partial class p\n{\n    static Cell f_8, f_10;\n    internal static int func_00ABCD(Cell p0) // x\n}\n");
    assert_eq!(
        statics,
        ["f_10", "f_8", "func_00ABCD", "p"]
            .map(str::to_owned)
            .into()
    );
    let shadowed = "        this.f_8 = this.func_00ABCD();\n";
    assert_eq!(implied_this(shadowed, &statics), shadowed);
    // Nothing in a string, a character or a comment is touched.
    let quoted = "        Log(\"this.f_8\", 'x'); // this.f_8\n";
    assert_eq!(implied_this(quoted, &none()), quoted);
    // `x->f_8` and `List<Cell> f_8` name no bare `f_8`; `f_8` alone does.
    let arrow = "        this.f_8 = p1->f_8;\n";
    assert_eq!(implied_this(arrow, &none()), "        f_8 = p1->f_8;\n");
    let alone = "        this.f_8 = f_8;\n";
    assert_eq!(implied_this(alone, &none()), alone);
}
