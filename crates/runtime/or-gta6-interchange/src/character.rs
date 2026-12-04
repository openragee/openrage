//! A GTA VI character's parts: each part's drawable read from its body, and the parts' scenes
//! merged onto one skeleton by bone name.

use std::fs::File;

use or_interchange::{Bone, Object, Scene};
use or_io::container::rpf::{read_rpf9_body, Rpf9BodyKind, Rpf9ZlibRun};
use or_io::gta6::headerless::{self, Entry, Resource, Skeleton};

/// The most bytes a part's body is read to.
const MOST_BODY: u64 = 256 << 20;

/// The drawable the GTA VI body at `offset` of `file` is, or the first its dictionary holds, with
/// the skeleton it is skinned to.
pub fn read_part_drawable(file: &File, offset: u64) -> Option<(Option<Skeleton>, Resource)> {
    let (find, bytes) = read_rpf9_body(file, offset, MOST_BODY).ok()?;
    let Rpf9BodyKind::Zlib(Rpf9ZlibRun {
        resource: Some(resource),
        signature: Some(signature),
        ..
    }) = find.kind
    else {
        return None;
    };
    let (virtual_section, physical) = resource.sections(&bytes);
    match headerless::read(signature, virtual_section, Some(physical)).ok()? {
        Resource::Dictionary(dictionary) => {
            let skeletons =
                headerless::read_dictionary_skeletons(virtual_section).unwrap_or_default();
            (dictionary.entries.into_iter()).find_map(|(code, entry)| match entry {
                Ok(Entry::Drawable(mut drawable)) => {
                    let skeleton =
                        (skeletons.iter()).find_map(|(c, s)| (*c == code).then(|| s.clone()));
                    if let Some(skeleton) = &skeleton {
                        drawable.extra_skeletons.insert(0, skeleton.clone());
                    }
                    Some((skeleton, Resource::Drawable(*drawable)))
                }
                _ => None,
            })
        }
        Resource::Drawable(mut drawable) => {
            let skeleton = headerless::read_skeleton(virtual_section, false)
                .ok()
                .flatten();
            if let Some(skeleton) = &skeleton {
                drawable.extra_skeletons.insert(0, skeleton.clone());
            }
            Some((skeleton, Resource::Drawable(drawable)))
        }
        _ => None,
    }
}

/// `parts`, each a part's scene, as one scene named `stem`: one object whose skeleton holds every
/// bone of the parts' skeletons once, by name, each vertex's joints moved onto it, and the parts'
/// materials and images pooled.
pub fn merge_scenes(parts: Vec<Scene>, stem: &str) -> Scene {
    let mut out = Scene {
        name: stem.to_string(),
        ..Scene::default()
    };
    let mut bones: Vec<Bone> = Vec::new();
    let mut meshes = Vec::new();
    for part in parts {
        let (materials_before, images_before) = (out.materials.len(), out.images.len());
        let own = (part.objects.first()).map_or_else(String::new, |o| o.name.clone());
        for mut material in part.materials {
            material.name = format!("{own}_{}", material.name);
            material.base_colour = material.base_colour.map(|i| i + images_before);
            material.normal = material.normal.map(|i| i + images_before);
            for binding in &mut material.textures {
                binding.image = binding.image.map(|i| i + images_before);
            }
            out.materials.push(material);
        }
        out.images.extend(part.images);
        for object in part.objects {
            // Each bone of the part's skeleton, by its index there, at its index in the merged one.
            let mut moved: Vec<usize> = Vec::with_capacity(object.bones.len());
            for bone in &object.bones {
                let at = match bones.iter().position(|b| b.name == bone.name) {
                    Some(at) => at,
                    None => {
                        bones.push(Bone {
                            parent: bone.parent.and_then(|p| moved.get(p).copied()),
                            ..bone.clone()
                        });
                        bones.len() - 1
                    }
                };
                moved.push(at);
            }
            for mut mesh in object.meshes {
                for primitive in &mut mesh.primitives {
                    primitive.material = primitive.material.map(|i| i + materials_before);
                    for joints in &mut primitive.joints {
                        for joint in joints.iter_mut() {
                            let to = moved.get(usize::from(*joint)).copied().unwrap_or(0);
                            *joint = u16::try_from(to).unwrap_or(0);
                        }
                    }
                }
                meshes.push(mesh);
            }
        }
        let report = part.report;
        out.report.geometries += report.geometries;
        out.report.geometries_without_positions += report.geometries_without_positions;
        out.report.influences_outside_the_palette += report.influences_outside_the_palette;
        (out.report.textures_not_carried).extend(report.textures_not_carried);
        (out.report.textures_not_decoded).extend(report.textures_not_decoded);
    }
    out.report.textures_not_carried.sort();
    out.report.textures_not_carried.dedup();
    out.objects = vec![Object {
        name: stem.to_string(),
        meshes,
        bones,
    }];
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use or_interchange::{Mesh, Primitive};

    fn bone(name: &str, parent: Option<usize>) -> Bone {
        Bone {
            name: name.into(),
            parent,
            ..Bone::default()
        }
    }

    fn part(bones: Vec<Bone>, joint: u16) -> Scene {
        Scene {
            objects: vec![Object {
                name: "part".into(),
                meshes: vec![Mesh {
                    name: "m".into(),
                    lod: Default::default(),
                    primitives: vec![Primitive {
                        material: Some(0),
                        joints: vec![[joint, 0, 0, 0]],
                        ..Primitive::default()
                    }],
                }],
                bones,
            }],
            materials: vec![Default::default()],
            ..Scene::default()
        }
    }

    #[test]
    fn merged_parts_share_one_skeleton_by_bone_name() {
        let head = part(vec![bone("root", None), bone("neck", Some(0))], 1);
        let feet = part(
            vec![
                bone("root", None),
                bone("foot", Some(0)),
                bone("neck", Some(0)),
            ],
            2,
        );

        let merged = merge_scenes(vec![head, feet], "character");

        let object = &merged.objects[0];
        let names: Vec<&str> = object.bones.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["root", "neck", "foot"]);
        assert_eq!(object.bones[2].parent, Some(0));
        let joints: Vec<u16> = (object.meshes.iter())
            .map(|m| m.primitives[0].joints[0][0])
            .collect();
        assert_eq!(joints, [1, 1], "both parts' neck is the one neck bone");
        let materials: Vec<Option<usize>> = (object.meshes.iter())
            .map(|m| m.primitives[0].material)
            .collect();
        assert_eq!(materials, [Some(0), Some(1)]);
    }
}
