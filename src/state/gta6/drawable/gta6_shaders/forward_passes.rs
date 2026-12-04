//! A GTA VI forward pass in its technique: the state the engine draws that technique's list with,
//! and the technique's later passes, which draw the same geometry after it in their order.

use std::sync::Arc;

use or_gta6_shaders::shading_pass::Gta6ShadingPass;
use or_io::gta5::shaders::sgd5::{Sgd5Program, Sgd5Table};

use super::translator::Translate;

/// A technique's name and the two programs of each of its passes, in their order.
pub(super) type Technique<'f> = (String, Vec<(&'f Sgd5Program, &'f Sgd5Program)>);

/// The technique of `techniques` whose first pass is the two programs at `at`.
pub(super) fn technique_at<'t, 'f>(
    techniques: &'t [Technique<'f>],
    at: (usize, usize),
) -> Option<&'t Technique<'f>> {
    (techniques.iter()).find(|(_, passes)| {
        (passes.first()).is_some_and(|(first, pixel)| (first.at, pixel.at) == at)
    })
}

/// `pass`, the first of `technique`, laid on as that technique's list is, with the technique's
/// later passes translated after it; `inflated` gives a program's container. A pass that is no
/// forward one is left as it is. `Err` says why the renderer cannot be handed it.
pub(super) fn in_technique<T: Translate>(
    translate: &T,
    pass: Gta6ShadingPass,
    technique: &Technique<'_>,
    parameters: &Sgd5Table,
    inflated: &mut dyn FnMut(&Sgd5Program) -> Result<Vec<u8>, String>,
) -> Result<Gta6ShadingPass, String> {
    let (name, passes) = technique;
    let (Some(_), Some((_, pixel))) = (pass.forward, passes.first()) else {
        return Ok(pass);
    };
    let placed = |pass: Gta6ShadingPass, pixel: &Sgd5Program| {
        or_gta6_shaders::shading_pass::in_technique(pass, name, &pixel.name)
    };
    // Made from the last, so that each holds the one after it.
    let mut later = None;
    for (first, pixel) in passes.iter().skip(1).rev() {
        let (mesh, fragment) = (inflated(first)?, inflated(pixel)?);
        let stage = translate.pixel(&fragment, &pixel.variables, parameters)?;
        let next = translate.mesh(&mesh, &first.variables, parameters, &stage)?;
        let mut next = placed(next, pixel)?;
        next.then = later;
        later = Some(Arc::new(next));
    }
    let mut pass = placed(pass, pixel)?;
    pass.then = later;
    Ok(pass)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use or_gta6_shaders::rdna_bind::forward::Blend as Gta6Blend;
    use or_gta6_shaders::rdna_bind::forward::Faces as Gta6Faces;
    use or_gta6_shaders::rdna_bind::forward::Factor as Gta6Factor;

    use super::*;

    /// A lit pass's blend, as the translator gives it before its technique is known.
    const LIT: Gta6Blend = Gta6Blend {
        colour: [Gta6Factor::One, Gta6Factor::SecondColour],
        alpha: [Gta6Factor::One, Gta6Factor::SecondAlpha],
        writes: 0b1111,
        faces: Gta6Faces::Front,
    };

    /// A stand-in whose every pass is a lit forward one.
    struct Lit;

    fn lit_pass() -> Gta6ShadingPass {
        let stage = || or_gta6_shaders::rdna_bind::shading::Stage {
            approximations: Default::default(),
            module: Arc::new(wgpu::naga::Module::default()),
            feeds: Vec::new(),
            textures: Vec::new(),
            streams: BTreeSet::new(),
            rows: Vec::new(),
        };
        Gta6ShadingPass {
            mesh: stage(),
            pixel: stage(),
            linked: Default::default(),
            forward: Some(LIT),
            merged: Vec::new(),
            then: None,
        }
    }

    impl Translate for Lit {
        type Pixel = ();

        fn shades(&self, _: &[u8], _: &[u8]) -> bool {
            false
        }

        fn streams(&self, _: &[u8], _: &Sgd5Table, _: &Sgd5Table) -> Result<BTreeSet<u32>, String> {
            Ok(BTreeSet::new())
        }

        fn pixel(&self, _: &[u8], _: &Sgd5Table, _: &Sgd5Table) -> Result<(), String> {
            Ok(())
        }

        fn mesh(
            &self,
            _: &[u8],
            _: &Sgd5Table,
            _: &Sgd5Table,
            _: &(),
        ) -> Result<Gta6ShadingPass, String> {
            Ok(lit_pass())
        }
    }

    fn program(name: &str, at: usize) -> Sgd5Program {
        Sgd5Program {
            bank: None,
            index: None,
            name: name.to_owned(),
            kind: 0,
            key: 0,
            at,
            stream: 0..0,
            inflated_len: 0,
            variables: Sgd5Table::default(),
        }
    }

    #[test]
    fn a_lit_pass_of_a_list_whose_state_is_not_read_is_refused() {
        let (mesh, pixel) = (program("MS", 1), program("PS", 2));
        let technique = (
            "alphaPrepass_drawmeshlets".to_owned(),
            vec![(&mesh, &pixel)],
        );
        let table = Sgd5Table::default();
        let mut inflated = |_: &Sgd5Program| -> Result<Vec<u8>, String> { Ok(Vec::new()) };
        let refused = in_technique(&Lit, lit_pass(), &technique, &table, &mut inflated);
        assert!(refused.is_err());
        // A deferred pass is no forward one, and is left as it is.
        let deferred = Gta6ShadingPass {
            forward: None,
            ..lit_pass()
        };
        let left = in_technique(&Lit, deferred, &technique, &table, &mut inflated);
        assert!(left.is_ok_and(|pass| pass.forward.is_none() && pass.then.is_none()));
    }
}
