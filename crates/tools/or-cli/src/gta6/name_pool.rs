//! What `rpf scan-open` prints of a body that is a pool of names: printable ASCII names, each
//! ended by a NUL, which an audio configuration body's items point into by offset.

use or_io::gta6::audio::name_pool::names;

/// Prints `bytes` as a name pool, each name at its offset; `false` where they are not one.
pub(crate) fn print(bytes: &[u8]) -> bool {
    let Some(names) = names(bytes) else {
        return false;
    };
    println!(
        "  name pool     {} names in {} bytes, each ended by a NUL: an audio configuration item \
         states the offset of its name in bytes 1 to 3, and the name's hash is its key",
        names.len(),
        bytes.len()
    );
    for (at, name) in names {
        println!("    {at:#08X}  {name}");
    }
    true
}
