//! Where a first entry whose end its bytes do not state stops: at the next body a scan from the
//! file's start lists after it, or at the file's end where none follows.

use std::io::{Read, Seek};

use super::rpf9_scan::{Rpf9BodyKind, Rpf9Scan, Rpf9ScanError};

/// The end of the first entry of unstated end at `offset` of `source`; `None` where no scan lists one there.
// ⚠ It scans from the file's start, as the headers before the entry place it.
pub fn rpf9_first_entry_end<R: Read + Seek>(
    source: R,
    offset: u64,
) -> Result<Option<u64>, Rpf9ScanError> {
    let mut scan = Rpf9Scan::new(source, 0..u64::MAX)?;
    let file_len = scan.file_len();
    let mut entry = false;
    for find in scan.by_ref() {
        let find = find?;
        if find.offset > offset {
            return Ok(entry.then_some(find.offset));
        }
        entry = find.offset == offset
            && matches!(find.kind, Rpf9BodyKind::FirstEntry { .. })
            && find.stored_len.is_none();
    }
    Ok(entry.then_some(file_len))
}
