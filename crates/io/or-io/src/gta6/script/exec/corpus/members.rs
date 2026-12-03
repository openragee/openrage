//! The properties and the indexers the source level reads and declares, with the slot names the
//! export proved: each function that uses one, and each accessor a program's file declares, read
//! back.
//!
//! ⚠ The suite's own run has no list of slot names, so it reads and declares no property of a
//! slot: this check runs the passes again with the names the export wrote beside its project.

use std::sync::OnceLock;

use super::*;
use crate::gta6::script::ir::{Expr, ExprSugar};

/// The table of slot names the export writes beside its project.
const SLOTS: &str = "slot-names.tsv";

/// The natives list the suite runs with and the slot names beside the project [`PROJECT`] names; `None` without that table.
fn slot_named() -> Option<&'static Names> {
    static NAMED: OnceLock<Option<Names>> = OnceLock::new();
    let named = NAMED.get_or_init(|| {
        let project = std::env::var_os(PROJECT)?;
        let table = Path::new(&project).parent()?.join(SLOTS);
        let text = std::fs::read_to_string(&table).ok()?;
        let mut names = natives_named();
        let label = table.display().to_string();
        names
            .read_list(&label, &text)
            .unwrap_or_else(|why| panic!("{label}: {why}"));
        Some(names)
    });
    named.as_ref()
}

/// Whether `body` holds a use of a property.
fn uses_property(body: &[tree::Stmt]) -> bool {
    let mut found = false;
    tree::each_expr(body, &mut |top| {
        top.walk(&mut |e| {
            found |= matches!(
                e,
                Expr::Sugar {
                    kind: ExprSugar::Property,
                    ..
                }
            );
        });
    });
    found
}

/// Counts one read back as `what`, or what it came to.
fn counted(found: &mut Found, what: &'static str, at: &str, read: Result<(), ReparseError>) {
    match read {
        Ok(()) => found.count(what, 1),
        Err(ReparseError::TooLarge { .. }) => found.count("too large to read back", 1),
        Err(ReparseError::Unread { .. }) => found.count("with a form not read back yet", 1),
        Err(why) => found.wrong("properties read as another", at, &why.to_string()),
    }
}

/// Reads back, with the export's slot names, each function of a listing that uses a property, before and after its unit reads a direct call of an accessor as one, and each accessor its program's file declares.
pub(super) fn read_named(stem: &str, listing: &Listing<'_>, project: &Project, found: &mut Found) {
    let Some(names) = slot_named() else {
        return;
    };
    let cx = Context::new(names, project, Options::default());
    let mut finished = Vec::new();
    for f in listing.functions().flatten() {
        if let Ok(done) = function_in(f, &cx, &mut Stats::default()) {
            finished.push(done);
        }
    }
    let each = |f: &tree::Function, found: &mut Found, what: &'static str| {
        if !uses_property(&f.body) {
            return;
        }
        let mut text = String::new();
        print::function_in(&mut text, f, &cx);
        let read = reparse::agrees_source_named(f, &text, cx.options, project, names);
        counted(found, what, &format!("{stem}: {}", f.head.name), read);
    };
    for f in &finished {
        each(f, found, "functions with a property read back");
    }
    let (functions, steps) = passes::async_await::joined_steps(finished, &cx);
    let mut unit = passes::classes::unit(listing.program, listing.imports.clone(), functions, &cx);
    crate::gta6::script::machines_hidden(&mut unit, &steps, &cx);
    let mut methods: Vec<&class::Method> = unit.functions.iter().collect();
    let mut open: Vec<&class::Class> = unit.classes.iter().collect();
    while let Some(class) = open.pop() {
        methods.extend(&class.methods);
        open.extend(&class.nested);
    }
    for method in methods.iter().filter(|method| !method.is_async) {
        each(&method.function, found, "members with a property read back");
    }
    let files = crate::gta6::script::emit::unit(&unit, &cx, &Stats::default());
    let Some(file) = files.first() else {
        return;
    };
    let accessors = print::declared_accessors(&unit.classes, &cx);
    let read = reparse::agrees_members(&file.text, &accessors, names, cx.options, project);
    for ((f, _), result) in accessors.iter().zip(read) {
        let at = format!("{stem}: {}", f.head.name);
        counted(found, "accessors of a file read back", &at, result);
    }
}
