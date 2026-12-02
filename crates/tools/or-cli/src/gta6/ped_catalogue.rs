//! GTA VI's ped catalogues on the command line: `rpf scan-open` on one prints its kits, their
//! states and the assets each names, by the names kept where they hold one. Nothing is written.

use std::collections::HashSet;

use or_io::gta6::names::Vocabulary;
use or_io::gta6::ped_catalogue::{self, PedCatalogue};
use or_io::gta6::texture_names::{self, Named};

/// The kits of each kind `scan-open` lists of a catalogue before it counts the rest.
const ROWS: usize = 8;

/// Print the ped catalogue a headerless resource's sections hold, or say why its reader refuses it.
pub(crate) fn print_body(virtual_section: &[u8], physical: &[u8]) -> Result<(), String> {
    if !ped_catalogue::is_ped_catalogue(virtual_section) {
        return Ok(());
    }
    let body = ped_catalogue::open(virtual_section, physical)
        .map_err(|e| format!("GTA VI's ped-catalogue reader refuses this body: {e}"))?;
    let vocabulary = crate::gta6::names::vocabulary();
    (lines(&body, vocabulary, ROWS).iter()).for_each(|l| println!("{l}"));
    Ok(())
}

fn said32(vocabulary: &Vocabulary, hash: u32) -> String {
    match (hash, vocabulary.name32(hash)) {
        (0, _) => "none".to_string(),
        (_, Some(name)) => name.to_string(),
        (_, None) => format!("hash_{hash:08X}"),
    }
}

/// A 64-bit name word by the name kept for it, else by the one the texture naming rules give it
/// from a drawable of the catalogue, else by its digits.
fn said64(vocabulary: &Vocabulary, ruled: &Named, word: u64) -> String {
    match (word, vocabulary.name64(word), ruled.get(&word)) {
        (0, ..) => "none".to_string(),
        (_, Some(name), _) => name.to_string(),
        (_, None, Some((name, rule))) => format!("{name} (by rule {})", rule.label()),
        (_, None, None) => format!("hash_{word:016X}"),
    }
}

/// What a catalogue states, with at most `rows` kits of each kind listed.
fn lines(body: &PedCatalogue, vocabulary: &Vocabulary, rows: usize) -> Vec<String> {
    let states = || body.asset_kits().flat_map(|kit| &kit.states);
    let members: usize = body.set_kits().map(|kit| kit.members.len()).sum();
    let words: Vec<u64> = states()
        .flat_map(|s| [s.drawable, s.albedo, s.normal, s.material])
        .filter(|word| *word != 0)
        .collect();
    let named = words.iter().filter(|w| vocabulary.name64(**w).is_some());
    // A ped's maps are named as a model's textures are: by the rules, from its drawable's name.
    let unnamed: HashSet<u64> = (words.iter().copied())
        .filter(|word| vocabulary.name64(*word).is_none())
        .collect();
    let drawables = states().filter_map(|s| vocabulary.name64(s.drawable));
    let ruled = texture_names::name_keys(drawables, &unnamed);
    let by_rule = words.iter().filter(|w| ruled.contains_key(w)).count();
    let mut out = vec![
        format!(
            "  ped catalogue {} list(s) of {} asset kits with {} states; {} list(s) of {} set kits with {} members, {} of them a kit and a state of this catalogue",
            body.asset_lists.len(),
            body.asset_kits().count(),
            states().count(),
            body.set_lists.len(),
            body.set_kits().count(),
            members,
            body.members_resolved()
        ),
        format!(
            "  assets        {} drawable, albedo, normal and material words stated, {} of them named by the names kept and {by_rule} more by the texture naming rules from a drawable's name",
            words.len(),
            named.count()
        ),
    ];
    for (k, kit) in body.asset_kits().enumerate().take(rows) {
        out.push(format!(
            "    asset kit {k}  {}, category {}, template {}, {} states",
            said32(vocabulary, kit.id),
            said32(vocabulary, kit.category),
            said32(vocabulary, kit.template_name),
            kit.states.len()
        ));
        for state in kit.states.iter().take(rows) {
            out.push(format!(
                "      state {}: drawable {}, albedo {}, normal {}, material {}; {} more assets",
                said32(vocabulary, state.name),
                said64(vocabulary, &ruled, state.drawable),
                said64(vocabulary, &ruled, state.albedo),
                said64(vocabulary, &ruled, state.normal),
                said64(vocabulary, &ruled, state.material),
                state.more.len()
            ));
        }
    }
    for (k, kit) in body.set_kits().enumerate().take(rows) {
        let members: Vec<String> = (kit.members.iter().take(rows))
            .map(|m| {
                format!(
                    "{}/{}",
                    said32(vocabulary, m.kit),
                    said32(vocabulary, m.state)
                )
            })
            .collect();
        out.push(format!(
            "    set kit {k}  {}, scale {}, {} members: {}",
            said32(vocabulary, kit.id),
            kit.scale,
            kit.members.len(),
            members.join(", ")
        ));
    }
    out
}
