use std::marker::PhantomData;
use std::sync::Arc;

use super::{describe::intern, Error, Record, View};
use crate::desc::{Image, Pack, TypeName, Value};

/// Bytes held at 16-byte alignment, so any declared record can be viewed in place.
#[derive(Clone)]
pub struct Aligned {
    blocks: Vec<Block>,
    len: usize,
}

#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Block([u8; 16]);

impl Aligned {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut blocks = vec![Block([0; 16]); bytes.len().div_ceil(16)];
        for (block, chunk) in blocks.iter_mut().zip(bytes.chunks(16)) {
            block.0[..chunk.len()].copy_from_slice(chunk);
        }
        Self {
            blocks,
            len: bytes.len(),
        }
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `Block` is sixteen `u8`s with no padding, so the blocks are
        // `16 * blocks.len()` initialised bytes and `len` never exceeds that.
        unsafe { std::slice::from_raw_parts(self.blocks.as_ptr().cast::<u8>(), self.len) }
    }
}

/// A canonical save: the image the writer made, held aligned so it can be viewed at once.
pub struct Saved {
    pub bytes: Aligned,
    pub virtual_size: usize,
    pub root: usize,
}

impl Saved {
    pub fn image(&self) -> Image<'_> {
        Image::new(self.bytes.bytes(), self.virtual_size)
    }

    pub fn view<T: Record>(&self) -> Result<View<'_, T>, Error> {
        View::at_offset(self.image(), self.root)
    }
}

fn tree(error: impl std::fmt::Display) -> Error {
    Error::Invalid {
        what: "the record tree".into(),
        why: error.to_string(),
    }
}

/// A resource read as the record tree, rooted at a declared `T`.
pub struct Doc<T: Record> {
    pack: Arc<Pack>,
    root: Value,
    _t: PhantomData<fn() -> T>,
}

impl<T: Record> Doc<T> {
    pub fn read(pack: Arc<Pack>, image: Image<'_>, offset: usize) -> Result<Self, Error> {
        if let Some(only) = T::target() {
            if only != pack.target {
                return Err(tree(format!(
                    "`{}` is a `{only}` declaration and this is a `{}` description",
                    T::name(),
                    pack.target
                )));
            }
        }
        let root = crate::desc::value::read(&pack, TypeName(intern(&T::name())), image, offset)
            .map_err(tree)?;
        Ok(Self {
            pack,
            root,
            _t: PhantomData,
        })
    }

    pub fn pack(&self) -> &Pack {
        &self.pack
    }

    pub fn value(&self) -> &Value {
        &self.root
    }

    pub fn root(&self) -> T {
        self.root
            .record()
            .and_then(|r| T::read_from(r.bytes()))
            .expect("a document's root is a record of its own type")
    }

    /// The canonical form: value-equivalent on the first save, and a fixed point after it.
    pub fn save(&self) -> Result<Saved, Error> {
        let built = crate::write::build(&self.pack, &self.root).map_err(tree)?;
        let virtual_size = built.virtual_data.len();
        let mut bytes = built.virtual_data;
        bytes.extend_from_slice(&built.physical_data);
        let root = built
            .root
            .checked_sub(crate::constants::FIXED_VIRTUAL_BASE)
            .ok_or_else(|| tree(format!("the root landed at {:#x}", built.root)))?
            as usize;
        Ok(Saved {
            bytes: Aligned::from_bytes(&bytes),
            virtual_size,
            root,
        })
    }
}
