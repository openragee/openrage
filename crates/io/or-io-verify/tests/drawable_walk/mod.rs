//! What the typed API reads of the four types Enhanced changed, filed as the
//! tree files it: the walk the suites of every format that holds a drawable share.

use or_io::decl::{Described, Error, Gen8, Gen9, Plain, Raw, Record, View};
use or_io::desc::Image;
use or_io::gta5::drawable::{gen8, gen9, DrawableTarget, GrmGeometry, RmcDrawable};
use or_io::gta5::RmcLod;
use or_io_verify::gates::Filed;

pub(crate) type E = Error;

pub(crate) fn put<R: Record + Described>(out: &mut Filed, v: &View<'_, R>) {
    out.structs.insert(
        (View::offset(v), R::name()),
        Plain::as_bytes(View::get(v)).to_vec(),
    );
}

pub(crate) fn run<R: Record + Described>(out: &mut Filed, run: or_io::decl::Run<'_, R>) {
    for v in run.views() {
        put(out, &v);
    }
}

/// What each target's typed walk reads of the four types Enhanced changed.
pub(crate) trait Walked: DrawableTarget + Sized {
    fn buffers(g: &View<'_, Raw<GrmGeometry<Self>>>, out: &mut Filed) -> Result<(), E>;
    fn shader(s: &View<'_, Raw<Self::InstanceData>>, out: &mut Filed) -> Result<(), E>;
}

impl Walked for Gen8 {
    fn buffers(g: &View<'_, Raw<GrmGeometry<Gen8>>>, out: &mut Filed) -> Result<(), E> {
        if let Some(vb) = g.vertex_buffer()? {
            put(out, &vb);
            if let Some(fvf) = vb.fvf()? {
                put(out, &fvf);
            }
        }
        if let Some(ib) = g.index_buffer()? {
            put(out, &ib);
        }
        Ok(())
    }

    fn shader(s: &View<'_, Raw<gen8::GrcInstanceData>>, out: &mut Filed) -> Result<(), E> {
        put(out, s);
        Ok(())
    }
}

impl Walked for Gen9 {
    fn buffers(g: &View<'_, Raw<GrmGeometry<Gen9>>>, out: &mut Filed) -> Result<(), E> {
        if let Some(vb) = g.vertex_buffer()? {
            put(out, &vb);
            if let Some(srv) = vb.srv()? {
                put(out, &srv);
            }
            if let Some(info) = vb.info()? {
                put(out, &info);
            }
        }
        if let Some(ib) = g.index_buffer()? {
            put(out, &ib);
            if let Some(srv) = ib.srv()? {
                put(out, &srv);
            }
        }
        Ok(())
    }

    fn shader(s: &View<'_, Raw<gen9::GrcInstanceDataG9>>, out: &mut Filed) -> Result<(), E> {
        put(out, s);
        if let Some(infos) = s.param_infos()? {
            put(out, &infos);
            run(out, infos.params()?);
        }
        Ok(())
    }
}

/// Every non-null level of detail a drawable holds, highest first.
pub(crate) fn lods<'a, G: DrawableTarget>(
    image: Image<'a>,
    d: &View<'a, Raw<RmcDrawable<G>>>,
) -> Result<Vec<View<'a, Raw<RmcLod<G>>>>, E> {
    d.lod_group
        .lods
        .iter()
        .filter(|slot| !slot.is_null())
        .map(|slot| View::at_address(image, slot.raw()))
        .collect()
}
