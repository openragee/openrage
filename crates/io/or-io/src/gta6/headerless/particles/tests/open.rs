//! The parts of a particle list read beyond its records' fields: evolved keyframes, shader words,
//! texture slots, frames and the behaviours labelled by id, place and size.

use super::*;

/// The section offset the pointer word at `at` addresses.
fn target(v: &[u8], at: usize) -> usize {
    let word = u64::from_le_bytes(std::array::from_fn(|i| v[at + i]));
    (word & 0x0FFF_FFFF) as usize
}

type Keys<'a> = &'a [([f32; 4], [f32; 4])];

const LATE: [([f32; 4], [f32; 4]); 2] = [
    ([0.0; 4], [1.0, 2.0, 3.0, 4.0]),
    ([1.0, 1.0, 0.0, 0.0], [5.0, 6.0, 7.0, 8.0]),
];

fn entries(keys: Keys) -> Vec<KfpEntry> {
    (keys.iter())
        .map(|&(time, value)| KfpEntry { time, value })
        .collect()
}

/// The body with its effect's evolutions named `names` and its one evolved value's keyframes,
/// each (evolution index, kind, flags, keys); the value's place and each keyframe's.
fn evolved(names: &[&str], keyframes: &[(u32, u8, [u8; 2], Keys)]) -> (Vec<u8>, usize, Vec<usize>) {
    let (v, _) = body();
    let effect = read_list(&v).expect("it reads").effects[0].at as usize;
    let mut b = Body { v };
    let list = target(&b.v, effect + 0x48);
    let evolutions = b.alloc(0x18 * names.len());
    for (i, name) in names.iter().enumerate() {
        let text = b.text(name);
        b.ptr(evolutions + 0x18 * i, text);
        b.u32(evolutions + 0x18 * i + 8, hash(name));
    }
    let n = names.len() as u16;
    b.array(list, evolutions, n, n);
    let prop = target(&b.v, list + 0x10);
    let records = b.alloc(0x30 * keyframes.len());
    let mut places = Vec::new();
    for (k, (index, kind, flags, keys)) in keyframes.iter().enumerate() {
        let e = records + 0x30 * k;
        // Its keys' array sits where a keyframed value's does at +0x08; the ids written go below.
        b.kfp(e - 8, 0, 0, keys);
        b.u32(e + 0x20, *index);
        b.put(e + 0x24, &[*kind, flags[0], flags[1]]);
        places.push(e);
    }
    let count = keyframes.len() as u16;
    b.array(prop, records, count, count);
    (b.v, prop, places)
}

#[test]
fn an_evolved_value_reads_its_keyframe_for_each_evolution() {
    let (v, _, _) = evolved(
        &["camTopView", "LOD"],
        &[(0, 3, [1, 0], &LATE[..]), (1, 1, [0, 1], &LATE[..1])],
    );
    let list = read_list(&v).expect("it reads");
    let evolved = list.effects[0].evolution_list.as_ref().expect("a list");
    assert_eq!(
        evolved.props[0].keyframes,
        [
            EvolvedKeyframe {
                entries: entries(&LATE),
                evolution: 0,
                kind: 3,
                flags: [1, 0],
            },
            EvolvedKeyframe {
                entries: entries(&LATE[..1]),
                evolution: 1,
                kind: 1,
                flags: [0, 1],
            },
        ]
    );
}

/// The body with behaviours of the given sizes and class bits, each above Size's, listed after
/// its rule's own, and their places.
fn listing(sized: &[(usize, u8)]) -> (Body, Vec<usize>) {
    let (v, at) = body();
    let list = read_list(&v).expect("it reads");
    let held: Vec<usize> = (list.particles[0].behaviours.iter())
        .map(|&b| list.behaviours[b].at as usize)
        .collect();
    let mut b = Body { v };
    let listed = b.alloc(8 * (held.len() + sized.len()));
    let added: Vec<usize> = sized.iter().map(|&(s, _)| b.alloc(s)).collect();
    for (i, place) in held.iter().chain(&added).enumerate() {
        b.ptr(listed + 8 * i, *place);
    }
    let n = (held.len() + added.len()) as u16;
    b.array(at.particle + 0x188, listed, n, n);
    let bits = (sized.iter()).fold(AGE_AND_SIZE, |word, &(_, bit)| word | (1 << bit));
    class_words(&mut b.v, at.particle, bits);
    (b, added)
}

fn behaviour_at(list: &ParticleEffects, at: usize) -> &Behaviour {
    (list.behaviours.iter())
        .find(|b| b.at as usize == at)
        .expect("listed")
}

#[test]
fn an_edited_flip_chance_and_zcull_mode_are_written_in_place_and_read_back() {
    let (mut b, added) = listing(&[(0xA0, 12), (0x50, 27)]);
    let [zcull, sprite] = added[..] else {
        panic!("two behaviours added");
    };
    let height = hash("ptxu_ZCull:m_heightKFP");
    b.kfp(zcull + 8, height, height, &[]);
    b.u32(zcull + 0x94, 1);
    b.f32(sprite + 8, 0.5);
    b.f32(sprite + 0xC, 0.25);
    let mut list = read_list(&b.v).expect("it reads");
    for held in &mut list.behaviours {
        match &mut held.fields {
            BehaviourFields::Sprite { flip_chance, .. } => *flip_chance = [0.125, 1.0],
            BehaviourFields::ZCull { mode, .. } => *mode = 4,
            _ => {}
        }
    }
    let mut v = b.v.clone();
    write_particle_effects(&mut v, &list).expect("it writes");
    let back = read_list(&v).expect("it reads back");
    let drawn = BehaviourFields::Sprite {
        flip_chance: [0.125, 1.0],
        alignment: 0,
        bytes: [0; 16],
    };
    assert_eq!(behaviour_at(&back, sprite).fields, drawn);
    let culled = BehaviourFields::ZCull {
        mode: 4,
        reference_space: 0,
    };
    assert_eq!(behaviour_at(&back, zcull).fields, culled);

    // A mode no file holds is refused, writing nothing.
    let mut wrong = back.clone();
    for held in &mut wrong.behaviours {
        if let BehaviourFields::ZCull { mode, .. } = &mut held.fields {
            *mode = 9;
        }
    }
    let before = v.clone();
    assert!(write_particle_effects(&mut v, &wrong).is_err());
    assert_eq!(v, before);
}
