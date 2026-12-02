//! What a build hands `or_project` so it can cook the `.src` folders of a project: what each cooks to.
//!
//! `or-project` knows no kind of source, so the editor says what each folder cooks to and hands in
//! `or_source::cook::cook_source`, the cook the live recook runs, to make the file in a scratch folder.

use std::path::{Path, PathBuf};

use or_project::links::linked_sources;
use or_project::{find_sources, Container, Cooks, SourceFolder};
use or_source::cook::{cook_source, describe, sentences};

/// The cook a build hands each source folder to, its problems as the lines a build reports.
pub fn build_cook(dir: &Path, scratch: &Path) -> Result<PathBuf, Vec<String>> {
    cook_source(dir, scratch).map_err(sentences)
}

/// What each of `folders` cooks to, or why this build cannot cook it.
pub fn describe_all(folders: &[PathBuf]) -> Vec<SourceFolder> {
    folders
        .iter()
        .map(|folder| SourceFolder {
            folder: folder.clone(),
            cooks: describe(folder)
                .map(|said| Cooks {
                    kind: said.kind.as_str().to_string(),
                    name: said.name,
                    extension: said.extension,
                    bytes: said.bytes,
                    game: said.game,
                })
                .map_err(|p| p.to_string()),
        })
        .collect()
}

/// The `.src` folders of the project at `folder` and in `members`, and of the projects whose Files content `container` links, each with what it cooks to.
///
/// ⚠ The walk is the scan's. A walk a bound cut is an error: a build that left a source out
/// without saying so would ship less than the project holds.
pub fn source_folders(
    container: &Container,
    folder: &Path,
    members: &[PathBuf],
) -> Result<Vec<SourceFolder>, String> {
    let (mut found, mut cut) = find_sources(folder, members);
    let (linked, linked_cut) = linked_sources(container, folder);
    found.extend(linked);
    cut |= linked_cut;
    if cut {
        return Err(format!(
            "{} holds more folders than a search for sources reads, so a build cannot tell which sources it has: build from a smaller project folder",
            folder.display()
        ));
    }
    Ok(describe_all(&found))
}
