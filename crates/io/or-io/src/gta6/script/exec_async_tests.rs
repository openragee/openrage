//! The methods the source level writes as `async` methods: each written back from what is
//! written does what the function it was written from did, and what is written reads back.

use super::*;
use crate::gta6::script::listing::Import;

/// The unit of `finished` as the export makes it, and what `write_unit` wrote of it.
fn written(
    program: u32,
    imports: Vec<Import>,
    finished: &[tree::Function],
    cx: &Context<'_>,
) -> Vec<passes::async_await::Written> {
    let (functions, steps) = passes::async_await::joined_steps(finished.to_vec(), cx);
    let mut unit = passes::classes::unit(program, imports, functions, cx);
    passes::async_await::write_unit(&mut unit, &steps, cx)
}

/// Holds each method written as an `async` method of a listing's program against the function it was written from, by running the two.
pub(super) fn given_back(
    stem: &str,
    program: u32,
    imports: Vec<Import>,
    finished: &[tree::Function],
    cx: &Context<'_>,
    found: &mut Found,
) {
    let Some(made) = caught(|| written(program, imports, finished, cx)) else {
        found.wrong("panics", stem, "writing the async methods panicked");
        return;
    };
    for w in made {
        let at = format!("{stem}: {}", w.original.head.name);
        found.count("async methods written", 1);
        let held = caught(|| -> Result<crate::gta6::script::exec::Agreed, String> {
            let back = w.back().ok_or("the method does not go back")?;
            let back =
                cfg::lower(back).map_err(|e| format!("given back, it does not lower: {e}"))?;
            let was = cfg::lower(w.original.clone()).map_err(|e| format!("does not lower: {e}"))?;
            agree(&back, &was, Limits::CORPUS, cx.project)
        });
        match held {
            Some(Ok(agreed)) if agreed.skipped => {
                found.count("async methods the oracle does not run", 1)
            }
            Some(Ok(_)) => {
                found.count("async methods given back as what they were written from", 1)
            }
            Some(Err(why)) => found.wrong("async methods given back as another", &at, &why),
            None => found.wrong("panics", &at, "the way back or the oracle panicked"),
        }
    }
}

/// Reads back each method written as an `async` method of a listing's program, as the source level writes it with the names `read`.
pub(super) fn read_back(
    stem: &str,
    program: u32,
    imports: Vec<Import>,
    finished: &[tree::Function],
    (cx, read): (&Context<'_>, &Names),
    found: &mut Found,
) {
    let Some(made) = caught(|| written(program, imports, finished, cx)) else {
        found.wrong("panics", stem, "writing the async methods panicked");
        return;
    };
    for w in made {
        let at = format!("{stem}: {}", w.original.head.name);
        let read = caught(|| {
            let mut text = String::new();
            print::function_in(
                &mut text,
                &w.whole,
                &Context::new(read, cx.project, cx.options),
            );
            Some(reparse::agrees_source_named(
                &w.whole, &text, cx.options, cx.project, read,
            ))
        });
        found.read_back(&at, read);
    }
}

/// Holds each method written as an `async` method of a compiled program's unit, as the export makes it of the functions `lifted` gives, against the function it was written from, and reads it back.
pub(super) fn compiled(
    stem: &str,
    program: &crate::gta6::script::program::Program,
    lifted: &[Result<lift::Lifted, LiftError>],
    cx: &Context<'_>,
    found: &mut Found,
) {
    let imports: Vec<Import> = (program.imports.iter().zip(1..))
        .map(|(import, index)| Import {
            index,
            program: import.program,
            types: import.types.clone(),
        })
        .collect();
    let finished: Option<Vec<tree::Function>> = caught(|| {
        (lifted.iter())
            .filter_map(|one| one.as_ref().ok())
            .filter(|one| one.regions.is_empty())
            .map(|one| {
                crate::gta6::script::blocks_in(one.function.clone(), cx, &mut Stats::default())
            })
            .collect()
    });
    let Some(finished) = finished else {
        found.wrong("panics", stem, "the passes panicked");
        return;
    };
    given_back(stem, program.program, imports.clone(), &finished, cx, found);
    // ⚠ The reader holds a natives list's names and no other list's: the text is written with none.
    let none = Names::default();
    read_back(
        stem,
        program.program,
        imports,
        &finished,
        (cx, &none),
        found,
    );
}
