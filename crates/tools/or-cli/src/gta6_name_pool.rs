//! What `rpf scan-open` prints of a body that is a pool of names: printable ASCII names, each
//! ended by a NUL, which an audio configuration body's items point into by offset.

/// The names of `bytes` with their offsets, where every byte is a name's or the NUL that ends it.
fn names(bytes: &[u8]) -> Option<Vec<(usize, &str)>> {
    let body = bytes.strip_suffix(b"\0")?;
    let mut at = 0;
    body.split(|b| *b == 0)
        .map(|name| {
            let start = at;
            at += name.len() + 1;
            let printable = !name.is_empty() && name.iter().all(|b| (0x20..0x7F).contains(b));
            let name = std::str::from_utf8(name).ok().filter(|_| printable)?;
            Some((start, name))
        })
        .collect()
}

/// The names of `bytes` one to a line after their offsets, as `rpf scan-open` lists them; `None` where they are no pool.
pub fn listing(bytes: &[u8]) -> Option<String> {
    let mut out = String::new();
    for (at, name) in names(bytes)? {
        out.push_str(&format!("{at:#08X}  {name}\n"));
    }
    Some(out)
}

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
