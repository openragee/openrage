//! Where a module's content is, and the names and ids and files a kind of content keeps in it.

use std::path::{Path, PathBuf};

use crate::container::{Container, Module};
use crate::paths::is_component;

/// Why the folder of a module could not be resolved, edited, or started.
#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    #[error("the folder of content `{module}` is {why}")]
    Folder { module: String, why: String },
    #[error("{0}")]
    Linked(#[from] crate::links::LinkError),
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Write(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// The folder `module`'s content is in: inside `project_folder`, or where its link leads.
///
/// `what` names the kind in the sentence that says it has no `path` ("a clothing module").
pub fn module_folder(
    project_folder: &Path,
    module: &Module,
    what: &str,
) -> Result<PathBuf, FolderError> {
    let fail = |why: &str| FolderError::Folder {
        module: module.id.clone(),
        why: why.to_string(),
    };
    if module.is_link() {
        let folder = crate::links::folder_of(module, project_folder)?;
        return if folder.is_dir() {
            Ok(folder)
        } else {
            Err(fail(&format!(
                "a link to {}, which is not there",
                folder.display()
            )))
        };
    }
    let path = module
        .path()
        .ok_or_else(|| fail(&format!("not stated: {what} has a `path`")))?;
    if path == "." {
        return Ok(project_folder.to_path_buf());
    }
    if !path.split('/').all(is_component) {
        return Err(fail("not a path inside the project's folder"));
    }
    Ok(project_folder.join(path.replace('/', std::path::MAIN_SEPARATOR_STR)))
}

/// The folder `module` is edited in: [`module_folder`], except that a link is refused.
///
/// ⚠ The project that holds a linked folder is the only one that writes it, so anything that edits
/// the model kept as `file` asks here for the folder to write.
pub fn module_folder_to_edit(
    project: &Path,
    container: &Container,
    module: &Module,
    what: &str,
    file: &str,
) -> Result<PathBuf, FolderError> {
    let folder = module_folder(&crate::project_folder(project), module, what)?;
    crate::links::refuse_write(container, project, &folder.join(file))?;
    Ok(folder)
}

/// Make the folder of `module`, and an empty model in it with `write_empty` unless its file `file` is there.
pub fn start_folder<E: std::error::Error + Send + Sync + 'static>(
    project_folder: &Path,
    module: &Module,
    what: &str,
    file: &str,
    write_empty: impl FnOnce(&Path) -> Result<(), E>,
) -> Result<(), FolderError> {
    let folder = module_folder(project_folder, module, what)?;
    std::fs::create_dir_all(&folder).map_err(|source| FolderError::Io {
        path: folder.clone(),
        source,
    })?;
    if folder.join(file).exists() {
        return Ok(());
    }
    write_empty(&folder).map_err(|e| FolderError::Write(Box::new(e)))
}

/// A new stable id: 16 random bytes in hex.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system has random bytes");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `text` is a name the game resolves a thing by and a file can carry: lower case letters,
/// digits and `_`, from a letter.
///
/// ⚠ The game hashes a name without regard to case and a file name carries it, so a name that is only
/// lower case never meets two spellings of itself.
pub fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Write `text` as `path`, through a hidden file beside it that replaces it, so a failure leaves the file that was there.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let temp = path.with_file_name(format!(".{name}.new"));
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, path)
}

/// Schema and diagnostic labels for a canonical JSON content model file.
#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    pub file: &'static str,
    pub format: &'static str,
    pub schema: u32,
    /// Phrase used in errors, e.g. `"an addon ped file"`.
    pub noun: &'static str,
    /// Item kind whose ids must be plain file names, e.g. `"ped"`.
    pub item: &'static str,
}

/// Why reading, parsing, validating, or writing a content model file failed.
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("{path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} is not {noun}: {source}")]
    Json {
        path: String,
        noun: &'static str,
        #[source]
        source: serde_json::Error,
    },
    #[error("{path} is not {noun}: its format is `{found}`, not `{expected}`")]
    Format {
        path: String,
        noun: &'static str,
        found: String,
        expected: &'static str,
    },
    #[error(
        "{path} was written by a newer OpenRage (schema {found}) than this one reads (schema {supported})"
    )]
    Newer {
        path: String,
        found: u32,
        supported: u32,
    },
    #[error("{path} is not {noun}: the {item} id {id:?} is not one plain file name")]
    Id {
        path: String,
        noun: &'static str,
        item: &'static str,
        id: String,
    },
}

/// Serialise a content model in canonical JSON form: keys sorted, two-space indent, trailing LF.
pub fn to_canonical_json<T: serde::Serialize>(model: &T) -> String {
    let value = serde_json::to_value(model).expect("content model is JSON");
    let mut text = serde_json::to_string_pretty(&value).expect("JSON value serialises");
    text.push('\n');
    text
}

/// Parse, validate format/schema/ids, and optionally migrate a content model JSON blob.
pub fn from_model_json<T>(
    bytes: &[u8],
    shown: &str,
    spec: ModelSpec,
    migrate: impl FnOnce(&mut serde_json::Value),
    visit_ids: impl FnOnce(&T, &mut dyn FnMut(&str)),
) -> Result<T, ModelError>
where
    T: serde::de::DeserializeOwned,
{
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|source| ModelError::Json {
            path: shown.to_string(),
            noun: spec.noun,
            source,
        })?;
    if let Some(format) = value["format"].as_str().filter(|f| *f != spec.format) {
        return Err(ModelError::Format {
            path: shown.to_string(),
            noun: spec.noun,
            found: format.to_string(),
            expected: spec.format,
        });
    }
    if let Some(schema) = value["schema"]
        .as_u64()
        .filter(|s| *s > u64::from(spec.schema))
    {
        return Err(ModelError::Newer {
            path: shown.to_string(),
            found: u32::try_from(schema).unwrap_or(u32::MAX),
            supported: spec.schema,
        });
    }
    migrate(&mut value);
    let model: T = serde_json::from_value(value).map_err(|source| ModelError::Json {
        path: shown.to_string(),
        noun: spec.noun,
        source,
    })?;
    let mut bad_id: Option<String> = None;
    visit_ids(&model, &mut |id| {
        if bad_id.is_none() && !is_component(id) {
            bad_id = Some(id.to_string());
        }
    });
    if let Some(id) = bad_id {
        return Err(ModelError::Id {
            path: shown.to_string(),
            noun: spec.noun,
            item: spec.item,
            id,
        });
    }
    Ok(model)
}

/// Read a content model file from `folder` using `from_json`.
pub fn read_model<T>(
    folder: &Path,
    file: &str,
    from_json: impl FnOnce(&[u8], &str) -> Result<T, ModelError>,
) -> Result<T, ModelError> {
    let path = folder.join(file);
    let shown = path.display().to_string();
    let bytes = std::fs::read(&path).map_err(|source| ModelError::Io {
        path: shown.clone(),
        source,
    })?;
    from_json(&bytes, &shown)
}

/// Write a content model file atomically into `folder`.
pub fn write_model<T: serde::Serialize>(
    model: &T,
    folder: &Path,
    file: &str,
) -> Result<(), ModelError> {
    let path = folder.join(file);
    let shown = path.display().to_string();
    write_atomic(&path, &to_canonical_json(model)).map_err(|source| ModelError::Io {
        path: shown,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_started_folder_gets_an_empty_model_once_and_keeps_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let module = Module::maps("m", "modules/m");
        let empty = |folder: &Path| std::fs::write(folder.join("m.json"), "{}");
        start_folder(dir.path(), &module, "a thing module", "m.json", empty).unwrap();
        let file = dir.path().join("modules").join("m").join("m.json");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
        std::fs::write(&file, "edited").unwrap();
        start_folder(dir.path(), &module, "a thing module", "m.json", empty).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "edited");
    }

    #[test]
    fn a_file_is_replaced_whole_and_no_temporary_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        write_atomic(&path, "one").unwrap();
        write_atomic(&path, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
