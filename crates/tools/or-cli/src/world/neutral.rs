//! The world verbs any registered title answers through the world contract: `world index`, `at`,
//! `ground`, `find` and `select` with `--neutral`, each by the capabilities the opened world states,
//! and `world layers`, by the layers it states.
//!
//! ⚠ A weather is the title's own number of it, and an option is asked by the title's number of
//! it: no shared code turns a name a person reads into either.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use glam::Vec3;
use or_job::{Cancel, Progress};
use or_world::caps::Capability;
use or_world::collision::GroundProbe;
use or_world::contract::{Keys, Opening, Worker, WorldInstall, WorldSpec, WorldTitle};
use or_world::driver::{Driver, StreamReason};
use or_world::find::{Asked, FindAsk, FindRow, Found, Group};
use or_world::kept::{self, Report, Verdict};
use or_world::layers::{LayerAsk, LayerKind, Shape};
use or_world::model::{Gate, Index, MapId, Moment, Switched};
use or_world::sentence::Sentence;
use or_world::slots::{Choices, OptionId, OptionKind, OptionValue};
use or_world::streaming::NodeState;

use crate::world::flag_value;

/// The flags of these verbs that take a value.
const VALUED_FLAGS: &[&str] = &[
    "--game",
    "--keys",
    "--option",
    "--hour",
    "--weather",
    "--at",
    "--radius",
    "--layers",
    "--near",
    "--limit",
];

/// The most items of a layer `world layers` prints as lines; its JSON holds every one.
const MOST_LINES: usize = 20;

/// The most rows of a group `world find` prints where `--limit` states none.
const FIND_MOST: usize = 10;

const USAGE: &str = "world <index|at|ground|find|select> <install> [<x,y,z> | <text>] --neutral \
                     [--option <id>=<value>]... [--hour <0-23>] [--weather <number>] [--keys <file>]\n       \
                     world find <install> <text> --neutral [--near <x,y,z>] [--limit <n>] [--placements]\n       \
                     world layers <install> --at <x,y,z> [--radius <m>] [--layers <word>,<word>...] [--json]";

/// A world opened through its title, with its index from the kept file.
pub(super) struct Opened {
    pub install: Arc<dyn WorldInstall>,
    pub index: Arc<Index>,
    pub report: Report,
    /// Where the index is kept.
    pub file: PathBuf,
}

/// Open `world` through `title` with `keys`, its index kept under the configuration folder `config`.
pub(super) fn open(
    title: &dyn WorldTitle,
    world: &WorldSpec,
    keys: Keys<'_>,
    config: &Path,
) -> Result<Opened, String> {
    let (cancel, progress) = (Cancel::new(), Progress::new());
    let opening = Opening {
        config,
        keys,
        cancel: &cancel,
        progress: &progress,
    };
    let install = title.open(world, &opening).map_err(|e| e.to_string())?;
    let file = kept::file_for(config, title.id(), world);
    let (index, report) =
        kept::refresh(title.id(), world, &*install, &file).map_err(|e| e.to_string())?;
    Ok(Opened {
        install,
        index: Arc::new(index),
        report,
        file,
    })
}

fn verdict_in_words(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Absent => "none was kept, so every archive was read".to_string(),
        Verdict::Current => "of the world as it stands, so nothing was read".to_string(),
        Verdict::Changed => {
            "of the world as it was, so each archive that changed was read again".to_string()
        }
        Verdict::Foreign => "of another world, so every archive was read".to_string(),
        Verdict::Refused(why) => format!("refused ({why}), so every archive was read"),
    }
}

/// What a capability is called.
fn capability_name(capability: Capability) -> &'static str {
    match capability {
        Capability::Ground => "a height of the ground",
        Capability::Collision => "a collision query",
        Capability::Placements => "placement rows",
        Capability::WeatherGate => "a weather gate",
        Capability::Edits => "an edit store",
        Capability::Base => "a base to compare with",
        Capability::OwnPrograms => "its own programs",
        Capability::Water => "sheets of water",
        Capability::Pick => "a name for each node a pick meets",
        Capability::Find => "a find of what is typed",
    }
}

/// What `world index --neutral` prints of an opened world.
pub(super) fn index_lines(
    title: &dyn WorldTitle,
    world: &WorldSpec,
    opened: &Opened,
) -> Vec<String> {
    let (maps, report) = (opened.index.maps(), &opened.report);
    let count = |held: fn(&Gate) -> bool| maps.iter().filter(|row| held(&row.gate)).count();
    let caps = opened.install.caps();
    let stated: Vec<&str> = (Capability::ALL.into_iter())
        .filter(|capability| caps.has(*capability))
        .map(capability_name)
        .collect();
    let mut lines = vec![
        format!(
            "World index of {} ({}, {})",
            world.install.display(),
            title.id(),
            world.game.0
        ),
        format!(
            "  kept in {}: {}",
            opened.file.display(),
            verdict_in_words(&report.verdict)
        ),
        format!(
            "  {} archive(s), {} read",
            opened.install.inputs().archives.len(),
            report.read.len()
        ),
        format!(
            "  {} map(s): {} that state no box, {} only a request lets in, {} by the clock or the weather",
            maps.len(),
            maps.iter().filter(|row| row.boxes.is_none()).count(),
            count(|gate| matches!(gate, Gate::Held { .. })),
            count(|gate| matches!(gate, Gate::When { .. })),
        ),
        format!("  it states: {}", match stated.is_empty() {
            true => "no capability".to_string(),
            false => stated.join(", "),
        }),
    ];
    for option in title.options() {
        let choices = match &option.choices {
            Choices::Toggle => "on or off".to_string(),
            Choices::Named => "a name of the install's".to_string(),
            Choices::OneOf(of) => {
                let each = of
                    .iter()
                    .map(|(id, label)| format!("{id} ({})", label.key()));
                each.collect::<Vec<_>>().join(", ")
            }
        };
        lines.push(format!(
            "  option {}  {}: {choices}",
            option.id.0,
            option.label.key()
        ));
    }
    lines
}

/// What lets a map in, in words.
fn gate_in_words(gate: &Gate) -> String {
    match gate {
        Gate::Always => "always".to_string(),
        Gate::Held { .. } => "only when asked for".to_string(),
        Gate::When { hours, weathers } => format!(
            "during the hours {hours:#08x}, under {}",
            match weathers.len() {
                0 => "any weather".to_string(),
                count => format!("{count} weather(s)"),
            }
        ),
    }
}

/// What `world at --neutral` prints: the maps a camera at `at` streams in, each with whether its gate lets it in at `moment`.
pub(super) fn at_lines(opened: &Opened, at: Vec3, moment: &Moment) -> Vec<String> {
    let policy = opened.install.policy();
    let none = Switched::default();
    let rows = (0u32..).map(MapId).zip(opened.index.maps());
    let here: Vec<String> = rows
        .filter(|(_, row)| {
            row.boxes
                .is_some_and(|boxes| (policy.streams_in)(&boxes, at))
        })
        .map(|(id, row)| {
            let lets = match row.gate.admits(id, moment, &none) {
                true => "in",
                false => "held back",
            };
            format!(
                "  map       {}  {} ({lets})",
                row.label,
                gate_in_words(&row.gate)
            )
        })
        .collect();
    let mut lines = vec![format!(
        "At ({}, {}, {}), {} h: {} map(s) stream by their box",
        at.x,
        at.y,
        at.z,
        moment.hour,
        here.len()
    )];
    lines.extend(here);
    lines
}

/// An error where the world of `opened` does not state `capability`, in the words a person reads.
fn stated(opened: &Opened, capability: Capability) -> Result<(), String> {
    match opened.install.caps().has(capability) {
        true => Ok(()),
        false => Err(format!(
            "this world states no {}",
            capability_name(capability)
                .trim_start_matches("a ")
                .trim_start_matches("an ")
        )),
    }
}

/// What `world ground --neutral` prints: the ground under `at`, looked for from `at` down where it states a height and from far above where it states none.
pub(super) fn ground_lines(
    opened: &Opened,
    x: f32,
    y: f32,
    z: Option<f32>,
) -> Result<Vec<String>, String> {
    stated(opened, Capability::Ground)?;
    let probe = GroundProbe {
        max_rise: 0.0,
        max_drop: f32::INFINITY,
        max_slope: std::f32::consts::FRAC_PI_2,
    };
    let from = Vec3::new(x, y, z.unwrap_or(10_000.0));
    let mut worker = Worker::new();
    let found = (opened.install)
        .ground(&opened.index, from, &probe, &mut worker)
        .map_err(|e| e.to_string())?;
    Ok(vec![match found {
        Some(hit) => format!(
            "Ground under ({x}, {y}): {} (the surface faces {}, {}, {})",
            hit.position.z, hit.normal.x, hit.normal.y, hit.normal.z
        ),
        None => format!("Ground under ({x}, {y}): none"),
    }])
}

/// One row of a find as a line: what it is by the word of its group, what it found, and where to look at it from.
fn find_line(word: &str, row: &FindRow) -> String {
    let point = |at: Vec3| format!("({}, {}, {})", at.x, at.y, at.z);
    let named = |name: &Option<String>, hash: u64| match name {
        Some(name) => format!("{name}  {hash:#010x}"),
        None => format!("{hash:#010x}"),
    };
    let found = match &row.found {
        Found::Place(place) => {
            let height = place.z.map_or("no height".to_string(), |z| z.to_string());
            let heading = place.heading.map(|heading| format!("  heading {heading}"));
            format!(
                "({}, {}, {height}){}",
                place.x,
                place.y,
                heading.unwrap_or_default()
            )
        }
        Found::Model { hash, name, placed } => {
            let placed = match placed {
                Some(count) => format!("placed {count}"),
                None => "placements not stated".to_string(),
            };
            format!("{}  {placed}", named(name, *hash))
        }
        Found::Placed {
            model,
            model_name,
            file,
            address,
            heading,
        } => {
            let heading = heading.map(|heading| format!("  heading {heading:.3}"));
            let address = address.as_deref().unwrap_or("no address");
            format!(
                "{}  {file}{}  address `{address}`",
                named(model_name, *model),
                heading.unwrap_or_default()
            )
        }
        Found::Map {
            hash, name, file, ..
        } => format!("{name}  {hash:#010x}  {file}"),
        Found::Own { name, detail } => format!("{name}  {detail}"),
    };
    let look = match row.look {
        Some(look) => format!("look at {} from {} m", point(look.at), look.back),
        None => "nowhere to look".to_string(),
    };
    format!("    {word:<8} {found}  {look}")
}

/// What `world find --neutral` prints: what `text` finds in the world, a group at a time, each cut at `most` rows, and with `placements` the placements of the first model listed, nearest `near` first.
pub(super) fn find_lines(
    opened: &Opened,
    text: &str,
    near: Option<Vec3>,
    most: usize,
    placements: bool,
) -> Result<Vec<String>, String> {
    stated(opened, Capability::Find)?;
    let kinds = opened.install.extras().finds;
    let mut worker = Worker::new();
    let mut ask = FindAsk {
        what: Asked::Typed(text.to_string()),
        near,
        most,
    };
    let typed = (opened.install)
        .find(&opened.index, &ask, &mut worker)
        .map_err(|e| e.to_string())?;
    let mut answers = vec![typed];
    let first = answers[0].group(Group::Models).and_then(|models| {
        let row = models.rows.first()?;
        match row.found {
            Found::Model { hash, .. } => Some(hash),
            _ => None,
        }
    });
    if let Some(model) = first.filter(|_| placements) {
        ask.what = Asked::PlacedOf(model);
        let placed = (opened.install).find(&opened.index, &ask, &mut worker);
        answers.push(placed.map_err(|e| e.to_string())?);
    }
    let mut lines = vec![format!("Find `{text}`")];
    for held in answers.iter().flat_map(|answer| &answer.groups) {
        let kind = kinds.iter().find(|kind| kind.group == held.group);
        let (word, label) = kind.map_or(("row", "Rows"), |kind| (kind.word, kind.label.key()));
        let left_out = match held.left_out {
            0 => String::new(),
            more => format!(", {more} left out"),
        };
        lines.push(format!("  {label}: {}{left_out}", held.rows.len()));
        lines.extend(held.rows.iter().map(|row| find_line(word, row)));
    }
    if lines.len() == 1 {
        lines.push("  nothing answers".to_string());
    }
    Ok(lines)
}

/// What `world select --neutral` prints: what the core's driver streams and selects for a camera at `eye` at `moment`, every model taken as loaded.
pub(super) fn select_lines(opened: &Opened, eye: Vec3, moment: &Moment) -> Vec<String> {
    let mut driver = Driver::new(Arc::clone(&opened.install), Arc::clone(&opened.index));
    let view = (driver.policy()).view(eye, Vec3::ZERO, std::f32::consts::FRAC_PI_4);
    let streamed = driver.stream(&view, moment, &Switched::default(), None, usize::MAX);
    let selected = driver.select(&view, moment, &|_| NodeState::Ready);
    let label = |map: MapId| {
        let row = opened.index.map(map);
        row.map_or_else(|| format!("{map:?}"), |row| row.label.clone())
    };
    let mut lines = vec![format!(
        "View at ({}, {}, {}), {} h, weather {}: {} map(s) wanted, {} that gave no body; {} interior(s) brought in, {} that gave none",
        eye.x,
        eye.y,
        eye.z,
        moment.hour,
        moment.weather,
        streamed.wanted.len(),
        streamed.unread.len(),
        streamed.interiors.len(),
        streamed.interiors_unread.len()
    )];
    for (map, why) in &streamed.wanted {
        let why = match why {
            StreamReason::Own => "the view is within its box".to_string(),
            StreamReason::ParentOf(child) => format!("the parent of {}", label(*child)),
        };
        lines.push(format!("  map       {}  {why}", label(*map)));
    }
    for (map, why) in &streamed.unread {
        lines.push(format!("  unread    {}: {why}", label(*map)));
    }
    for at in &streamed.interiors {
        lines.push(format!(
            "  interior  {:#x}  node {} of {}",
            at.placed.interior,
            at.placed.node,
            label(at.map)
        ));
    }
    for (at, why) in &streamed.interiors_unread {
        lines.push(format!(
            "  interior  {:#x}  node {} of {}: {why}",
            at.placed.interior,
            at.placed.node,
            label(at.map)
        ));
    }
    let of = &selected.instances;
    lines.push(format!(
        "  {} instance(s) selected, every model taken as loaded; {} model(s)",
        of.len(),
        of.models.len()
    ));
    let mut by_level: BTreeMap<u8, usize> = BTreeMap::new();
    for node in &of.node {
        if let Some(node) = driver.node(*node) {
            *by_level.entry(node.level as u8).or_default() += 1;
        }
    }
    let counts: Vec<String> = (by_level.iter())
        .map(|(level, count)| format!("level {level}: {count}"))
        .collect();
    lines.push(format!("    {}", counts.join(", ")));
    for at in 0..of.len() {
        let (key, node) = of.node[at];
        let words = &of.words[at * of.width()..][..of.width()];
        lines.push(format!(
            "    instance  {key:#x}:{node}  model {:#x}  fade {}  at ({}, {}, {})  words {words:x?}",
            of.model_of(at).map_or(0, |model| model.0),
            of.fade[at],
            of.rows[at][0][3],
            of.rows[at][1][3],
            of.rows[at][2][3],
        ));
    }
    lines
}

/// A place as the three numbers of `text`, apart by commas or spaces.
fn place_of(text: &str) -> Result<Vec3, String> {
    let numbers: Vec<f32> = text
        .split([',', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| word.parse::<f32>().ok().filter(|n| n.is_finite()))
        .collect::<Option<_>>()
        .ok_or_else(|| format!("`--at` is a place, x,y,z, not `{text}`"))?;
    match numbers[..] {
        [x, y, z] => Ok(Vec3::new(x, y, z)),
        _ => Err(format!("`--at` is three numbers, x,y,z, not `{text}`")),
    }
}

/// Where `world layers` asks and within what radius, as `args` state them.
fn layers_asked(args: &[String]) -> Result<(Vec3, Option<f32>), String> {
    let at = flag_value(args, "--at").ok_or("`--at <x,y,z>` says where")?;
    let at = place_of(at)?;
    let Some(word) = flag_value(args, "--radius") else {
        return Ok((at, None));
    };
    let radius: f32 =
        (word.parse()).map_err(|_| format!("`--radius` is a number of metres, not `{word}`"))?;
    if !radius.is_finite() || radius < 0.0 {
        return Err("`--radius` is a number of metres, not below nought".to_string());
    }
    Ok((at, Some(radius)))
}

/// What a shape is called and the numbers that place it, as a line states them.
fn shape_words(shape: &Shape) -> (&'static str, Vec<f32>) {
    let of = |points: &[Vec3]| points.iter().flat_map(|p| p.to_array()).collect();
    match shape {
        Shape::Point { at, facing } => match facing {
            Some(facing) => ("point", of(&[*at, *facing])),
            None => ("point", of(&[*at])),
        },
        Shape::Segment { from, to } => ("segment", of(&[*from, *to])),
        Shape::Box { centre, half, turn } => {
            let mut numbers: Vec<f32> = of(&[*centre, *half]);
            numbers.extend(turn.to_array());
            ("box", numbers)
        }
        Shape::Polygon(corners) => ("polygon", of(corners)),
        Shape::Sphere { centre, radius } => {
            let mut numbers: Vec<f32> = of(&[*centre]);
            numbers.push(*radius);
            ("sphere", numbers)
        }
    }
}

/// What `world layers` prints: what the world holds of each layer `words` names, or of every layer it states, within `radius` metres of `at`, or within each layer's own radius; as one JSON value with `json`.
pub(super) fn layers_lines(
    opened: &Opened,
    at: Vec3,
    radius: Option<f32>,
    words: Option<&str>,
    json: bool,
) -> Result<Vec<String>, String> {
    let kinds = opened.install.extras().layers;
    if kinds.is_empty() {
        return Err("this world states no layers".to_string());
    }
    let known = || {
        let words: Vec<&str> = kinds.iter().map(|kind| kind.word).collect();
        words.join(", ")
    };
    let asked: Vec<&LayerKind> = match words {
        None => kinds.iter().collect(),
        Some(words) => (words.split(',').map(str::trim))
            .map(|word| {
                (kinds.iter().find(|kind| kind.word == word)).ok_or_else(|| {
                    format!("`{word}` is no layer of this world: it states {}", known())
                })
            })
            .collect::<Result<_, _>>()?,
    };
    if radius.is_some_and(|radius| !radius.is_finite() || radius < 0.0) {
        return Err("`--radius` is a number of metres, not below nought".to_string());
    }
    let asks: Vec<LayerAsk> = (asked.iter())
        .map(|kind| LayerAsk {
            layer: kind.id,
            radius: radius.unwrap_or(kind.radius as f32),
            most: None,
        })
        .collect();
    let mut worker = Worker::new();
    let answer = (opened.install)
        .layers(&opened.index, at, &asks, &mut worker)
        .map_err(|e| e.to_string())?;
    if json {
        let layers: Vec<serde_json::Value> = (asked.iter().zip(&answer.layers))
            .map(|(kind, layer)| {
                let items: Vec<serde_json::Value> = (layer.items.iter())
                    .map(|item| {
                        let (shape, numbers) = shape_words(&item.shape);
                        serde_json::json!({
                            "address": answer.address(kind.word, item),
                            "category": answer.category(item),
                            "file": answer.files.get(item.file as usize),
                            "shape": shape,
                            "numbers": numbers,
                            "distance": item.distance,
                        })
                    })
                    .collect();
                serde_json::json!({
                    "layer": kind.word,
                    "radius": layer.radius,
                    "most": layer.most,
                    "left_out": layer.left_out,
                    "unsound": layer.unsound,
                    "items": items,
                })
            })
            .collect();
        let unread: Vec<serde_json::Value> = (answer.unread.iter())
            .map(|(file, why)| serde_json::json!({ "file": file, "why": why }))
            .collect();
        let whole = serde_json::json!({
            "at": at.to_array(),
            "layers": layers,
            "opened": answer.opened,
            "reused": answer.reused,
            "unread": unread,
        });
        return Ok(vec![whole.to_string()]);
    }
    let mut lines = vec![format!("Layers about ({}, {}, {}):", at.x, at.y, at.z)];
    for (kind, layer) in asked.iter().zip(&answer.layers) {
        lines.push(format!(
            "  {} within {} m: {} item(s), {} left out past the nearest {}, {} of no sound shape",
            kind.word,
            layer.radius,
            layer.items.len(),
            layer.left_out,
            layer.most,
            layer.unsound
        ));
        for item in layer.items.iter().take(MOST_LINES) {
            let (shape, _) = shape_words(&item.shape);
            let anchor = item.shape.anchor();
            lines.push(format!(
                "    {:.1} m  {shape} at ({:.2}, {:.2}, {:.2})  {}  {}",
                item.distance,
                anchor.x,
                anchor.y,
                anchor.z,
                answer.category(item),
                answer.address(kind.word, item)
            ));
        }
        if layer.items.len() > MOST_LINES {
            lines.push(format!(
                "    and {} more, which --json lists",
                layer.items.len() - MOST_LINES
            ));
        }
    }
    lines.push(format!(
        "Files opened: {}, held from before: {}, not read: {}",
        answer.opened.len(),
        answer.reused,
        answer.unread.len()
    ));
    for (file, why) in &answer.unread {
        lines.push(format!("  not read: {file}: {why}"));
    }
    Ok(lines)
}

/// The options `args` set with `--option <id>=<value>`, each read as its kind among `kinds` takes it: `on` or `off` for a toggle, the number of a choice or its label in any case, and the text as it stands for a name.
fn options_of(
    args: &[String],
    kinds: &[OptionKind],
) -> Result<Vec<(OptionId, OptionValue)>, String> {
    let mut options = Vec::new();
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word != "--option" {
            continue;
        }
        let set = words.next().ok_or("`--option` takes <id>=<value>")?;
        let (id, value) = (set.split_once('='))
            .and_then(|(id, value)| Some((id.parse::<u32>().ok()?, value)))
            .ok_or_else(|| format!("`--option` takes <id>=<value>, not `{set}`"))?;
        let kind = (kinds.iter().find(|kind| kind.id.0 == id))
            .ok_or_else(|| format!("the title has no option {id}"))?;
        // ⚠ By the option's kind, never by what the text looks like: a name may be all digits.
        let value = match (&kind.choices, value) {
            (Choices::Toggle, "on") => OptionValue::On(true),
            (Choices::Toggle, "off") => OptionValue::On(false),
            (Choices::Toggle, other) => {
                return Err(format!("option {id} is `on` or `off`, not `{other}`"))
            }
            (Choices::Named, name) => OptionValue::Named(name.to_string()),
            (Choices::OneOf(of), word) => {
                let labelled =
                    |(_, label): &&(u32, Sentence)| label.key().eq_ignore_ascii_case(word);
                let choice = (word
                    .parse()
                    .ok()
                    .filter(|n| of.iter().any(|(id, _)| id == n)))
                .or_else(|| of.iter().find(labelled).map(|(id, _)| *id))
                .ok_or_else(|| format!("option {id} has no choice `{word}`"))?;
                OptionValue::Choice(choice)
            }
        };
        options.push((kind.id, value));
    }
    Ok(options)
}

/// The moment `args` state with `--hour` and `--weather`: noon under the weather 0 where they state none.
fn moment_of(args: &[String]) -> Result<Moment, String> {
    let hour = match flag_value(args, "--hour") {
        Some(word) => (word.parse::<u8>().ok())
            .filter(|hour| *hour < 24)
            .ok_or_else(|| format!("--hour is an hour of the day, 0 to 23, not `{word}`"))?,
        None => 12,
    };
    let weather = match flag_value(args, "--weather") {
        // In tens, or in sixteens after `0x`, as a hash is written.
        Some(word) => (word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")))
            .map_or_else(
                || word.parse().ok(),
                |hex| u64::from_str_radix(hex, 16).ok(),
            )
            .ok_or_else(|| format!("--weather is the title's number of a weather, not `{word}`"))?,
        None => 0,
    };
    Ok(Moment {
        hour: f32::from(hour),
        weather,
    })
}

/// What the verb `verb` says of `args` through the registry's title for the install they name.
fn said(verb: &str, args: &[String]) -> Result<Vec<String>, String> {
    let known = |arg: &str| {
        VALUED_FLAGS.contains(&arg)
            || arg == "--neutral"
            || (verb == "layers" && arg == "--json")
            || (verb == "find" && arg == "--placements")
    };
    if let Some(flag) = (args.iter()).find(|arg| arg.starts_with("--") && !known(arg)) {
        return Err(format!("`{flag}` is no flag of this verb"));
    }
    if let Some(flag) = (args.last()).filter(|arg| VALUED_FLAGS.contains(&arg.as_str())) {
        return Err(format!("`{flag}` takes a value"));
    }
    // ⚠ Read before the world is opened, which takes minutes on an install: a place mistyped is said at once.
    let layers_asked = (verb == "layers").then(|| layers_asked(args)).transpose()?;
    let (install, rest) = crate::world::index::install_of(args, VALUED_FLAGS)?;
    let root = std::fs::canonicalize(&install).map_err(|e| format!("{install}: {e}"))?;
    let (entry, game) = or_world_registry::of_install(&root)
        .ok_or("no title of this build opens a world of that install")?;
    let world = WorldSpec {
        options: options_of(args, &entry.title.options())?,
        ..WorldSpec::of(game, &root)
    };
    let config =
        or_title::config::config_dir().ok_or("no configuration directory to keep the index in")?;
    // The keys kept for the game where they are, else those of the install's own executable.
    // As `of_install` above: a folder no profile claims is GTA V's.
    let detected = or_title::Game::detect_from_root(&root).unwrap_or(or_title::Game::GtaVLegacy);
    let cache = crate::keys::shared_keys_cache_path_for(detected).filter(|file| file.is_file());
    let executable = detected.find_executable(&root);
    let keys = match (flag_value(args, "--keys"), &cache, &executable) {
        (Some(file), ..) => Keys::Snapshot(Path::new(file)),
        (None, Some(cache), _) => Keys::Snapshot(cache),
        (None, None, Some(executable)) => Keys::Executable(executable),
        (None, None, None) => Keys::None,
    };
    let opened = open(entry.title, &world, keys, &config)?;
    if let Some(e) = &opened.report.not_kept {
        tracing::warn!(error = %e, "the index was not kept");
    }
    let place = || -> Result<Vec3, String> {
        let numbers = crate::world::index::numbers_of(&rest, VALUED_FLAGS)?;
        match numbers[..] {
            [x, y, z] => Ok(Vec3::new(x, y, z)),
            _ => Err(format!(
                "a place is three numbers, x,y,z, and {} were given",
                numbers.len()
            )),
        }
    };
    match verb {
        "index" => Ok(index_lines(entry.title, &world, &opened)),
        "at" => Ok(at_lines(&opened, place()?, &moment_of(args)?)),
        "select" => Ok(select_lines(&opened, place()?, &moment_of(args)?)),
        "ground" => {
            let numbers = crate::world::index::numbers_of(&rest, VALUED_FLAGS)?;
            match numbers[..] {
                [x, y] => ground_lines(&opened, x, y, None),
                [x, y, z] => ground_lines(&opened, x, y, Some(z)),
                _ => Err("a column is two numbers, x,y, and a point three".to_string()),
            }
        }
        "find" => {
            let mut after_flag = false;
            let text = rest.iter().find(|arg| {
                let value =
                    std::mem::replace(&mut after_flag, VALUED_FLAGS.contains(&arg.as_str()));
                !value && !arg.starts_with("--")
            });
            let text = text.ok_or("what to find comes after the install")?;
            let near = flag_value(args, "--near").map(place_of).transpose();
            let near = near.map_err(|why| why.replace("--at", "--near"))?;
            let most = match flag_value(args, "--limit") {
                None => FIND_MOST,
                Some(word) => (word.parse::<usize>())
                    .map_err(|_| format!("--limit is a count of rows, not `{word}`"))?,
            };
            let placements = args.iter().any(|arg| arg == "--placements");
            find_lines(&opened, text, near, most, placements)
        }
        "layers" => {
            let (at, radius) = layers_asked.ok_or("`--at <x,y,z>` says where")?;
            let json = args.iter().any(|arg| arg == "--json");
            let words = flag_value(args, "--layers");
            layers_lines(&opened, at, radius, words, json)
        }
        other => Err(format!("`{other}` is no neutral verb")),
    }
}

pub(crate) fn cmd(verb: &str, args: &[String]) -> ExitCode {
    match said(verb, args) {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {USAGE}: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
#[path = "neutral_tests.rs"]
mod tests;
