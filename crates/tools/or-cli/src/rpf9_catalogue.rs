//! `rpf9 catalogue`: every archetype, every clip or every ped character of an install, read from
//! the bodies of its map types, its clip dictionaries or its ped catalogues, one tab-separated
//! line each under a header line.
//!
//! ⚠ Only a clear 20-byte row's body is read, as the dependency reader does; any other is counted.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::process::ExitCode;

use or_io::container::rpf::gta6_kinds::kind_label;
use or_io::container::rpf::{
    read_rpf9_body, Gta6Entry, Gta6Mount, GtaViKeys, NameResolver, Rpf9Sections, RPF9_SLOT,
};
use or_io::gta6::anim::{self, AnimResource, Clip, ClipPlay};
use or_io::gta6::map::{self, Archetype, MapBody};
use or_io::gta6::names::Vocabulary;
use or_io::gta6::ped_catalogue::{self, PedCatalogue, SetKit};
use or_io::meta::binary::hash_index::default_hash_index;

use super::{
    build_archives, load_keys, load_resolver, take_common, usage, Common, CENSUS_MAX_DEPTH,
};

/// The most a body inflates to before it is passed over, counted as unread.
const MOST_BODY: u64 = 64 << 20;

/// What the catalogue lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Archetypes,
    Clips,
    Peds,
}

impl What {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "archetypes" => Some(Self::Archetypes),
            "clips" => Some(Self::Clips),
            "peds" => Some(Self::Peds),
            _ => None,
        }
    }

    /// The kind label of the entries whose bodies hold it.
    fn kind(self) -> &'static str {
        match self {
            Self::Archetypes => "map types",
            Self::Clips => "clip dictionary",
            Self::Peds => "headerless metadata",
        }
    }

    fn header(self) -> &'static str {
        match self {
            Self::Archetypes => "name\tname_word\tclass\tasset_type\tlod_dist\thd_texture_dist\tbb_min\tbb_max\tbs_centre\tbs_radius\tflags\tspecial_attribute\ttexture_dictionary\tmodel\tclip_dictionary\tphysics_dictionary\tsource",
            Self::Clips => "dictionary\tclip\tkey\tplays\tanimation\tstart\tend\trate\tduration\tframes\ttags\tproperties\tsource",
            Self::Peds => "kit\tcharacter\ttags\tparts\tsource",
        }
    }
}

/// How much of the install was read.
#[derive(Debug, Default, PartialEq, Eq)]
struct Tally {
    archives: usize,
    bodies: usize,
    rows: usize,
    /// Bodies of the kind that are enciphered, stored another way, or do not read.
    unread: usize,
    /// Archives and nested tables that do not open.
    refused: usize,
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let mut common = Common::default();
    let mut given: Vec<&str> = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match take_common(&mut common, arg, &mut it) {
            Ok(true) => continue,
            Err(code) => return code,
            Ok(false) => {}
        }
        match arg.as_str() {
            other if other.starts_with("--") => return usage(&format!("unknown option {other}")),
            other => given.push(other),
        }
    }
    let [what, root] = given[..] else {
        return usage("give archetypes, clips or peds, then an install folder");
    };
    let Some(what) = What::parse(what) else {
        return usage(&format!("{what:?} is not archetypes, clips or peds"));
    };
    let keys = match load_keys(common.keys_path.as_deref(), common.exe_path.as_deref()) {
        Ok(keys) => keys,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let resolver = load_resolver(common.names_dir.as_deref());
    let mut out = BufWriter::new(io::stdout().lock());
    match catalogue(Path::new(root), what, &keys, &resolver, &mut out).and_then(|tally| {
        out.flush().map_err(|e| e.to_string())?;
        Ok(tally)
    }) {
        Ok(tally) => {
            eprintln!(
                "{} row(s) from {} {} bod(ies) in {} archive(s); {} bod(ies) not read; {} table(s) could not be opened",
                tally.rows,
                tally.bodies,
                what.kind(),
                tally.archives,
                tally.unread,
                tally.refused
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Write the header and every row of `what` under `root`, one archive or an install folder.
fn catalogue(
    root: &Path,
    what: What,
    keys: &GtaViKeys,
    resolver: &NameResolver,
    out: &mut dyn Write,
) -> Result<Tally, String> {
    let archives = if root.is_file() {
        vec![root.to_path_buf()]
    } else {
        build_archives(root)
    };
    if archives.is_empty() {
        return Err(format!("no .rpf under {}", root.display()));
    }
    writeln!(out, "{}", what.header()).map_err(|e| e.to_string())?;
    let mut tally = Tally {
        archives: archives.len(),
        ..Tally::default()
    };
    for path in &archives {
        let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match Gta6Mount::open_root(&mut file, keys) {
            Ok(mut mount) => {
                mount.archive.resolve_names(resolver);
                let mut walk = Walk {
                    file: &mut file,
                    what,
                    keys,
                    resolver,
                    out: &mut *out,
                    tally: &mut tally,
                };
                walk.mount(&mount, &mut vec![name])?;
            }
            Err(e) => {
                eprintln!("  {}: {e}", path.display());
                tally.refused += 1;
            }
        }
    }
    Ok(tally)
}

/// One archive file's walk, recursing through its nested archives.
struct Walk<'a> {
    file: &'a mut File,
    what: What,
    keys: &'a GtaViKeys,
    resolver: &'a NameResolver,
    out: &'a mut dyn Write,
    tally: &'a mut Tally,
}

impl Walk<'_> {
    fn mount(&mut self, mount: &Gta6Mount, inner: &mut Vec<String>) -> Result<(), String> {
        let extras = mount.archive.entry_extras();
        for (at, entry) in mount.archive.entries.iter().enumerate() {
            let headerless = extras.get(at).and_then(|extra| extra.nested);
            // A 20-byte row holds a headerless resource; only a 24-byte row can hold an archive.
            if headerless.is_none() && entry.class.is_some() {
                match mount.entry_begins_archive(&mut *self.file, entry) {
                    Ok(true) => {
                        self.nested(mount, entry, inner)?;
                        continue;
                    }
                    Ok(false) => {}
                    Err(_) => self.tally.refused += 1,
                }
            }
            if kind_label(entry.class, headerless.map(|row| row.resource_type)) != self.what.kind()
            {
                continue;
            }
            let Some(sections) = self.sections(mount, entry, headerless.is_some()) else {
                self.tally.unread += 1;
                continue;
            };
            let source = format!("{}/{}", inner.join("/"), entry.display_name());
            let lines = match self.what {
                What::Archetypes => archetype_lines(&sections, &source),
                What::Clips => clip_lines(&sections, &entry.display_name(), &source),
                What::Peds => ped_lines(&sections, &entry.display_name(), &source),
            };
            let Some(lines) = lines else {
                self.tally.unread += 1;
                continue;
            };
            self.tally.bodies += 1;
            self.tally.rows += lines.len();
            for line in lines {
                writeln!(self.out, "{line}").map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn nested(
        &mut self,
        mount: &Gta6Mount,
        entry: &Gta6Entry,
        inner: &mut Vec<String>,
    ) -> Result<(), String> {
        if inner.len() > CENSUS_MAX_DEPTH {
            self.tally.refused += 1;
            return Ok(());
        }
        match mount.open_nested(&mut *self.file, entry, self.keys) {
            Ok(mut child) => {
                child.archive.resolve_names(self.resolver);
                inner.push(entry.display_name());
                let walked = self.mount(&child, inner);
                inner.pop();
                walked
            }
            Err(_) => {
                self.tally.refused += 1;
                Ok(())
            }
        }
    }

    /// The two sections of a clear 20-byte row's body; `None` for any other row, and for a body
    /// that does not read within [`MOST_BODY`].
    fn sections(
        &mut self,
        mount: &Gta6Mount,
        entry: &Gta6Entry,
        headerless: bool,
    ) -> Option<Rpf9Sections> {
        if !headerless || entry.cipher.is_some() || entry.stored.is_some() {
            return None;
        }
        let at = mount.absolute_start(entry)? + RPF9_SLOT;
        let (find, bytes) = read_rpf9_body(&mut *self.file, at, MOST_BODY).ok()?;
        Rpf9Sections::of(&find, &bytes)
    }
}

fn triple(v: [f32; 3]) -> String {
    format!("{},{},{}", v[0], v[1], v[2])
}

/// One line per archetype of a map types body; `None` where the body is not one.
fn archetype_lines(sections: &Rpf9Sections, source: &str) -> Option<Vec<String>> {
    match map::open(&sections.virtual_section, &sections.physical) {
        Ok(MapBody::Types(types)) => Some(
            types
                .archetypes
                .iter()
                .map(|archetype| archetype_line(archetype, source))
                .collect(),
        ),
        _ => None,
    }
}

fn archetype_line(a: &Archetype, source: &str) -> String {
    format!(
        "0x{:08X}\t0x{:016X}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t0x{:08X}\t{}\t0x{:016X}\t0x{:016X}\t0x{:08X}\t0x{:08X}\t{source}",
        a.name,
        a.name_word,
        a.class.name(),
        a.asset_type_name(),
        a.lod_dist,
        a.hd_texture_dist,
        triple(a.bb_min),
        triple(a.bb_max),
        triple(a.bs_centre),
        a.bs_radius,
        a.flags,
        a.special_attribute,
        a.texture_dictionary,
        a.model_word(),
        a.clip_dictionary,
        a.physics_dictionary,
    )
}

/// One line per clip of a clip dictionary; `None` where the body does not read as an animation resource.
fn clip_lines(sections: &Rpf9Sections, dictionary: &str, source: &str) -> Option<Vec<String>> {
    let resource = anim::read(&sections.virtual_section).ok()?;
    Some(
        resource
            .clips
            .iter()
            .map(|clip| clip_line(&resource, clip, dictionary, source))
            .collect(),
    )
}

/// A clip's line: what it plays, the window and rate of a single animation with that animation's
/// own duration and frames, or the total of its groups.
fn clip_line(resource: &AnimResource, clip: &Clip, dictionary: &str, source: &str) -> String {
    let blank = String::new;
    let (plays, animation, start, end, rate, duration, frames) = match &clip.play {
        ClipPlay::One {
            animation,
            start,
            end,
            rate,
            ..
        } => {
            let played = resource
                .sets
                .get(animation.set)
                .and_then(|set| set.animations.get(animation.animation));
            (
                "animation",
                played.map_or_else(blank, |a| a.name.clone()),
                start.to_string(),
                end.to_string(),
                rate.to_string(),
                played.map_or_else(blank, |a| a.duration.to_string()),
                played.map_or_else(blank, |a| a.frames.to_string()),
            )
        }
        ClipPlay::Groups { total, .. } => (
            "groups",
            blank(),
            blank(),
            blank(),
            blank(),
            total.to_string(),
            blank(),
        ),
        ClipPlay::Unresolved => (
            "unresolved",
            blank(),
            blank(),
            blank(),
            blank(),
            blank(),
            blank(),
        ),
    };
    format!(
        "{dictionary}\t{}\t0x{:016X}\t{plays}\t{animation}\t{start}\t{end}\t{rate}\t{duration}\t{frames}\t{}\t{}\t{source}",
        clip.name,
        clip.key,
        clip.tags.len(),
        clip.properties.len(),
    )
}

/// One line per character of a ped catalogue; `None` where the body is no ped catalogue.
fn ped_lines(sections: &Rpf9Sections, kit: &str, source: &str) -> Option<Vec<String>> {
    let (v, p) = (&sections.virtual_section[..], &sections.physical[..]);
    if !ped_catalogue::is_ped_catalogue(v) {
        return None;
    }
    let body = ped_catalogue::open(v, p).ok()?;
    let vocabulary = crate::gta6_names::vocabulary();
    Some(
        (body.characters())
            .map(|character| ped_line(&body, character, kit, source, vocabulary))
            .collect(),
    )
}

/// A character's line: its tags as `key=value|value` joined by `;`, and each asset kit it wears
/// as `slot/kit/state/drawable` joined by `,`, each by its name where one is known.
fn ped_line(
    body: &PedCatalogue,
    character: &SetKit,
    kit: &str,
    source: &str,
    vocabulary: &Vocabulary,
) -> String {
    let name = |hash: u32| said32(vocabulary, hash);
    let tags: Vec<String> = (character.tags.iter())
        .map(|(key, values)| {
            let values: Vec<String> = values.iter().map(|v| name(*v)).collect();
            format!("{}={}", name(*key), values.join("|"))
        })
        .collect();
    let parts: Vec<String> = (body.worn(character).into_iter())
        .map(|(worn, state)| {
            let drawable = match body.drawable(worn, state) {
                0 => "none".to_string(),
                word => (vocabulary.name64(word))
                    .map_or_else(|| format!("hash_{word:016X}"), str::to_string),
            };
            let (slot, worn, state) = (name(worn.category), name(worn.id), name(state));
            format!("{slot}/{worn}/{state}/{drawable}")
        })
        .collect();
    format!(
        "{kit}\t{}\t{}\t{}\t{source}",
        name(character.id),
        tags.join(";"),
        parts.join(",")
    )
}

/// A 32-bit hash by the name the vocabulary keeps, else by the one the schema's names give it.
fn said32(vocabulary: &Vocabulary, hash: u32) -> String {
    match (hash, vocabulary.name32(hash)) {
        (0, _) => "none".to_string(),
        (_, Some(name)) => name.to_string(),
        (_, None) => default_hash_index().name_or_literal(hash),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_io::gta6::anim::{AnimAt, AnimSet, Animation, RootKind};

    fn columns(what: What) -> usize {
        what.header().split('\t').count()
    }

    fn resource(clips: Vec<Clip>) -> AnimResource {
        AnimResource {
            root: RootKind::ClipDictionary,
            root_word: 2,
            name: "dict".into(),
            key: 1,
            block_map: None,
            word_at_60: 0,
            word_at_98: None,
            sets: vec![AnimSet {
                name: "dict-0".into(),
                key: 2,
                animations: vec![Animation {
                    name: "walk".into(),
                    duration: 1.5,
                    frames: 46,
                    ..Animation::default()
                }],
            }],
            external_sets: Vec::new(),
            animation_keys: Vec::new(),
            clips,
            motions: Vec::new(),
            matchers: Vec::new(),
            dictionaries: Vec::new(),
            end_region: None,
            sections: None,
            edited: false,
        }
    }

    fn clip(play: ClipPlay) -> Clip {
        Clip {
            name: "walk_clip".into(),
            key: 0xAB,
            play,
            properties: Vec::new(),
            tags: Vec::new(),
        }
    }

    #[test]
    fn a_clip_line_has_the_headers_columns_and_names_the_animation_it_plays() {
        let one = clip(ClipPlay::One {
            animation: AnimAt::default(),
            key: 7,
            start: 0.25,
            end: 1.0,
            rate: 1.0,
        });
        let held = resource(vec![one.clone()]);
        let line = clip_line(&held, &one, "dict", "anim.rpf/dict");
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), columns(What::Clips), "{line}");
        assert_eq!(
            &fields[..10],
            [
                "dict",
                "walk_clip",
                "0x00000000000000AB",
                "animation",
                "walk",
                "0.25",
                "1",
                "1",
                "1.5",
                "46"
            ]
        );

        let groups = clip(ClipPlay::Groups {
            total: 3.0,
            groups: Vec::new(),
        });
        let line = clip_line(&held, &groups, "dict", "anim.rpf/dict");
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), columns(What::Clips), "{line}");
        assert_eq!((fields[3], fields[4], fields[8]), ("groups", "", "3"));

        let line = clip_line(&held, &clip(ClipPlay::Unresolved), "dict", "anim.rpf/dict");
        assert_eq!(line.split('\t').count(), columns(What::Clips), "{line}");
    }

    #[test]
    fn the_two_catalogues_are_named_and_read_the_kinds_that_hold_them() {
        assert_eq!(What::parse("archetypes"), Some(What::Archetypes));
        assert_eq!(What::parse("clips"), Some(What::Clips));
        assert_eq!(What::parse("peds"), Some(What::Peds));
        assert_eq!(What::parse("vehicles"), None);
        assert_eq!(What::Archetypes.kind(), "map types");
        assert_eq!(What::Clips.kind(), "clip dictionary");
        assert_eq!(triple([1.0, -2.5, 0.0]), "1,-2.5,0");
    }
}
