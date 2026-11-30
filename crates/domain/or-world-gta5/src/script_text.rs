//! A position, and a list of named objects with theirs, written as the text a script takes.
//!
//! A form is data: the templates of `script_forms.json`, which holds Lua, JSON and C#, and a file of the same shape adds another
//! with no code ([`ScriptForms::from_json`]). A template is text with `{x}`, `{y}`, `{z}` and `{heading}` where the numbers go,
//! and a list's item has `{name}` and `{place}`, the place being the form's own; any other brace is written as it is. Every
//! number is written with the decimals the caller chose, and [`crate::place::read_pasted`] reads each built-in form back.
//!
//! A form may also hold `hide_model`, the line of a script that hides a model near a position and changes no file: `{x}`, `{y}`,
//! `{z}`, `{radius}` and `{hash}`, the hash of the model's name as a number, with `{name}` where a person is to read which model it is.
//!
//! ⚠ **A heading is one turn about the vertical axis** ([`heading_of`]), which is all a script's heading holds: an object that
//! also leans is written with the Z of the turns the Map screen shows, and a script that sets that heading stands it upright.

use std::collections::BTreeMap;

use glam::Vec3;
use serde::Deserialize;

use or_world::transform::Pose;

/// What the `format` of a file of script forms says.
pub const FORMAT: &str = "openrage-script-forms";
pub const SCHEMA: u32 = 1;

/// How far from the position a line that hides a model reaches when nothing says otherwise, in metres.
pub const HIDE_RADIUS: f32 = 1.0;

/// The most decimals a number is written with: a 32-bit number has no digit past them.
pub const MOST_DECIMALS: usize = (f32::MANTISSA_DIGITS as i32 - f32::MIN_EXP) as usize;

const BUILT_IN: &str = include_str!("script_forms.json");

/// Why a file of script forms was not read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the script forms are not read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the script forms are not read: their format is `{0}`, not `{FORMAT}`")]
    Format(String),
    #[error(
        "the script forms were written by a newer OpenRage (schema {0}) than this one reads (schema {SCHEMA})"
    )]
    Newer(u32),
    #[error("a script form has no id, or two are called `{0}`")]
    Id(String),
    #[error(
        "the script form `{form}` cannot be used: its `{template}` has no `{{{placeholder}}}`"
    )]
    Lacks {
        form: String,
        template: &'static str,
        placeholder: &'static str,
    },
    #[error("the script form `{form}` cannot be used: its `{template}` has a `{{{placeholder}}}` nothing fills")]
    Stray {
        form: String,
        template: &'static str,
        placeholder: &'static str,
    },
    #[error("a position or a heading that is not a finite number is not written")]
    NotFinite,
    #[error("{0} decimals are not written: a 32-bit number has none past {MOST_DECIMALS}")]
    Decimals(usize),
    #[error("the name {0:?} holds a control character and is not written")]
    Name(String),
}

/// One way of writing a place and a list of objects, as templates.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptForm {
    /// What a caller asks for the form by, and what a person's last choice is kept as.
    pub id: String,
    /// What a person reads: the name of the language.
    pub name: String,
    /// A position: `{x}`, `{y}` and `{z}`.
    pub place: String,
    /// A position with `{heading}`.
    pub place_heading: String,
    pub list_open: String,
    /// One object: `{name}` and `{place}`, which is `place` or `place_heading` filled.
    pub list_item: String,
    /// What stands between two items and never after the last.
    pub list_separator: String,
    pub list_close: String,
    /// The line that hides a model: `{x}`, `{y}`, `{z}`, `{radius}` and `{hash}`, and `{name}` where it says which; a form may have none.
    #[serde(default)]
    pub hide_model: Option<String>,
    /// What a character of a name is written as inside the quotes of `list_item`.
    #[serde(default)]
    pub escapes: BTreeMap<char, String>,
}

/// The forms a person chooses among.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptForms {
    pub format: String,
    pub schema: u32,
    pub forms: Vec<ScriptForm>,
}

/// One object of a list: what it is called and where it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptObject {
    pub name: String,
    pub position: Vec3,
    /// In degrees.
    pub heading: Option<f32>,
}

/// The heading a script takes for `pose`, in degrees from 0 up to 360: the turn about Z of the turns the Map screen shows.
pub fn heading_of(pose: &Pose) -> f32 {
    let heading = pose.degrees()[2].rem_euclid(360.0);
    // ⚠ A turn a hair under nought is 360 less that hair, which a 32-bit number rounds to 360 itself.
    if heading >= 360.0 {
        0.0
    } else {
        heading
    }
}

impl ScriptForms {
    /// The forms the tree holds: Lua, JSON and C#.
    pub fn built_in() -> Result<Self, Error> {
        Self::from_json(BUILT_IN)
    }

    /// Read a file of forms, refusing one whose templates could not be filled.
    pub fn from_json(text: &str) -> Result<Self, Error> {
        let forms: Self = serde_json::from_str(text)?;
        if forms.format != FORMAT {
            return Err(Error::Format(forms.format));
        }
        if forms.schema > SCHEMA {
            return Err(Error::Newer(forms.schema));
        }
        for (at, form) in forms.forms.iter().enumerate() {
            if form.id.is_empty() || forms.forms[..at].iter().any(|other| other.id == form.id) {
                return Err(Error::Id(form.id.clone()));
            }
            form.check()?;
        }
        Ok(forms)
    }

    pub fn form(&self, id: &str) -> Option<&ScriptForm> {
        self.forms.iter().find(|form| form.id == id)
    }
}

impl ScriptForm {
    /// Whether every template holds the placeholders it is filled with and no other of them.
    fn check(&self) -> Result<(), Error> {
        let templates: [(&'static str, &str, &[&'static str]); 3] = [
            ("place", &self.place, &["x", "y", "z"]),
            (
                "place_heading",
                &self.place_heading,
                &["x", "y", "z", "heading"],
            ),
            ("list_item", &self.list_item, &["name", "place"]),
        ];
        let hide: Option<(&'static str, &str, &[&'static str])> = (self.hide_model.as_deref())
            .map(|text| ("hide_model", text, &["x", "y", "z", "radius", "hash"][..]));
        for (template, text, filled) in templates.into_iter().chain(hide) {
            for placeholder in ["x", "y", "z", "heading", "name", "place", "radius", "hash"] {
                let held = text.contains(&format!("{{{placeholder}}}"));
                let form = || self.id.clone();
                // A line that hides a model may say its name, and a place has no radius or hash to hold as text.
                let free = match template {
                    "hide_model" => placeholder == "name",
                    _ => matches!(placeholder, "radius" | "hash"),
                };
                match (held, filled.contains(&placeholder)) {
                    _ if free => {}
                    (false, true) => {
                        return Err(Error::Lacks {
                            form: form(),
                            template,
                            placeholder,
                        })
                    }
                    (true, false) => {
                        return Err(Error::Stray {
                            form: form(),
                            template,
                            placeholder,
                        })
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// `position`, with `heading` in degrees where there is one, as this form writes it with `decimals` decimals.
    pub fn place(
        &self,
        position: Vec3,
        heading: Option<f32>,
        decimals: usize,
    ) -> Result<String, Error> {
        if !(position.is_finite() && heading.is_none_or(f32::is_finite)) {
            return Err(Error::NotFinite);
        }
        // ⚠ Formatting panics on a precision past 16 bits, so the decimals are judged before a number is written.
        if decimals > MOST_DECIMALS {
            return Err(Error::Decimals(decimals));
        }
        let [x, y, z] = position.to_array().map(|value| number(value, decimals));
        let mut values = vec![("x", x), ("y", y), ("z", z)];
        Ok(match heading {
            Some(heading) => {
                values.push(("heading", number(heading, decimals)));
                fill(&self.place_heading, &values)
            }
            None => fill(&self.place, &values),
        })
    }

    /// `objects` as the list this form writes, each with its name and its place.
    pub fn objects(&self, objects: &[ScriptObject], decimals: usize) -> Result<String, Error> {
        // ⚠ The items of a list have one shape, which a C# array asks for: headings are written only where every object has one.
        let headed = objects.iter().all(|object| object.heading.is_some());
        let items = objects
            .iter()
            .map(|object| {
                let heading = object.heading.filter(|_| headed);
                let values = [
                    ("name", self.quoted(&object.name)?),
                    ("place", self.place(object.position, heading, decimals)?),
                ];
                Ok(fill(&self.list_item, &values))
            })
            .collect::<Result<Vec<String>, Error>>()?;
        Ok(format!(
            "{}{}{}",
            self.list_open,
            items.join(&self.list_separator),
            self.list_close
        ))
    }

    /// The line that hides the model called `name`, whose hash is `hash`, within `radius` metres of `position`; none when the form has no such line.
    pub fn hide_model(
        &self,
        name: &str,
        hash: u32,
        position: Vec3,
        radius: f32,
        decimals: usize,
    ) -> Result<Option<String>, Error> {
        let Some(template) = &self.hide_model else {
            return Ok(None);
        };
        if !(position.is_finite() && radius.is_finite()) {
            return Err(Error::NotFinite);
        }
        if decimals > MOST_DECIMALS {
            return Err(Error::Decimals(decimals));
        }
        let [x, y, z] = position.to_array().map(|value| number(value, decimals));
        let values = [
            ("x", x),
            ("y", y),
            ("z", z),
            ("radius", number(radius, decimals)),
            ("hash", hash.to_string()),
            ("name", self.quoted(name)?),
        ];
        Ok(Some(fill(template, &values)))
    }

    /// `name` as it stands between the quotes of an item.
    fn quoted(&self, name: &str) -> Result<String, Error> {
        if name.chars().any(char::is_control) {
            return Err(Error::Name(name.to_string()));
        }
        let mut quoted = String::with_capacity(name.len());
        for c in name.chars() {
            match self.escapes.get(&c) {
                Some(escaped) => quoted.push_str(escaped),
                None => quoted.push(c),
            }
        }
        Ok(quoted)
    }
}

/// `value` with `decimals` decimals, and no sign on a nought.
pub fn number(value: f32, decimals: usize) -> String {
    let written = format!("{value:.decimals$}");
    match written.strip_prefix('-') {
        Some(digits) if digits.bytes().all(|b| matches!(b, b'0' | b'.')) => digits.to_string(),
        _ => written,
    }
}

/// `template` with each `{key}` of `values` replaced by its value, in one pass: a value is never read as a template.
pub fn fill(template: &str, values: &[(&str, String)]) -> String {
    let mut filled = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        filled.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let found = values.iter().find_map(|(key, value)| {
            let closed = after.strip_prefix(key)?.strip_prefix('}')?;
            Some((value, closed))
        });
        rest = match found {
            Some((value, closed)) => {
                filled.push_str(value);
                closed
            }
            None => {
                filled.push('{');
                after
            }
        };
    }
    filled.push_str(rest);
    filled
}
