//! Where a closure object's making may stand among labels: what follows it in its list is entered
//! only through it where every jump to a label there comes from there and every jump there goes
//! to a label there.

use super::*;
use crate::gta6::script::tree::Label;

/// The labels a body states and how often it jumps to each, nested statements included; `None` where it holds a point a state machine resumes at, which its dispatch enters from elsewhere.
pub(super) fn jumps_in(body: &[tree::Stmt]) -> Option<(BTreeSet<Label>, BTreeMap<Label, usize>)> {
    let mut labels = BTreeSet::new();
    let mut gotos: BTreeMap<Label, usize> = BTreeMap::new();
    // An explicit stack: a body nests as deep as its listing does.
    let mut work: Vec<&[tree::Stmt]> = vec![body];
    while let Some(list) = work.pop() {
        for stmt in list {
            match stmt {
                tree::Stmt::Label(label) => {
                    labels.insert(*label);
                }
                tree::Stmt::Goto(label) => *gotos.entry(*label).or_default() += 1,
                tree::Stmt::If { then, els, .. } => work.extend([then.as_slice(), els.as_slice()]),
                tree::Stmt::While { body, .. }
                | tree::Stmt::DoWhile { body, .. }
                | tree::Stmt::For { body, .. } => work.push(body.as_slice()),
                tree::Stmt::Switch { cases, .. } => {
                    work.extend(cases.iter().map(|case| case.body.as_slice()));
                }
                tree::Stmt::Sugar(sugar) => match &**sugar {
                    tree::Sugar::Await { .. } | tree::Sugar::Yield { .. } => return None,
                    other => work.extend(other.parts().bodies),
                },
                _ => {}
            }
        }
    }
    Some((labels, gotos))
}

/// Whether `rest`, what follows a making in its list, is entered only through the making, where the whole function jumps to each label as often as `every` says: `Some(true)` where it states labels and is, `Some(false)` where it states none, `None` where it may be entered otherwise.
// ⚠ A jump out of a part that states labels may come back before the making and run it again.
pub(super) fn entered_once(rest: &[tree::Stmt], every: &BTreeMap<Label, usize>) -> Option<bool> {
    let (labels, gotos) = jumps_in(rest)?;
    if labels.is_empty() {
        return Some(false);
    }
    let inside = gotos.keys().all(|label| labels.contains(label));
    let only = (labels.iter()).all(|label| gotos.get(label).copied() == every.get(label).copied());
    (inside && only).then_some(true)
}

/// Whether a statement holds a label or a jump, nested ones included.
pub(super) fn jumps(stmt: &tree::Stmt) -> bool {
    jumps_in(std::slice::from_ref(stmt))
        .is_none_or(|(labels, gotos)| !labels.is_empty() || !gotos.is_empty())
}
