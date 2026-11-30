use super::*;
use crate::gta6::headerless::bytes::sections;

/// A virtual section of 16-aligned records, its first 0x100 bytes a fragment's root.
struct Image(Vec<u8>);

impl Image {
    fn new() -> Self {
        Self(vec![0; 0x100])
    }
    fn alloc(&mut self, len: usize) -> usize {
        let at = self.0.len().next_multiple_of(16);
        self.0.resize(at + len, 0);
        at
    }
    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }
}

fn read<T>(img: &Image, f: impl FnOnce(Bytes<'_>) -> Result<T>) -> Result<T> {
    sections(&img.0, None, |v, _| f(v))
}

/// A window of `child` whose header states `width` and the length its `rows` encode to.
fn window(child: u16, width: u16, rows: Vec<GlassRow>) -> GlassWindow {
    let mut bytes = Vec::new();
    rows.iter().for_each(|r| r.write(&mut bytes));
    let mut header = [0u8; WINDOW];
    header[..4].copy_from_slice(&0.25f32.to_le_bytes());
    header[0x40..0x44].copy_from_slice(b"CWGV");
    header[0x44..0x46].copy_from_slice(&child.to_le_bytes());
    header[0x46] = 7;
    header[0x48..0x4A].copy_from_slice(&width.to_le_bytes());
    header[0x4A..0x4C].copy_from_slice(&(rows.len() as u16).to_le_bytes());
    let map = (2 * rows.len() + bytes.len()) as u16;
    header[0x4C..0x4E].copy_from_slice(&map.to_le_bytes());
    GlassWindow { header, rows }
}

fn glass() -> VehicleGlass {
    let runs = GlassRow::Runs {
        start1: 2,
        data1: vec![0xF0, 0x80, 0x11],
        start2: 9,
        data2: vec![0x40, 0x22],
    };
    let one = GlassRow::Runs {
        start1: 0,
        data1: vec![0x33],
        start2: NO_RUN,
        data2: Vec::new(),
    };
    let rows = vec![GlassRow::Blank, runs, GlassRow::Empty { start: 5 }, one];
    let wide = vec![
        GlassRow::Raw(vec![5, 0x76, 1, 2, 3]),
        GlassRow::Raw(vec![0xFF]),
    ];
    VehicleGlass {
        stride: 0x70,
        after_offsets: 0,
        windows: vec![
            window(3, 12, rows),
            window(6, 300, wide),
            window(9, 4, Vec::new()),
        ],
    }
}

/// The section with `block` at its own record, and where that is.
fn image_of(block: &[u8]) -> (Image, usize) {
    let mut img = Image::new();
    let at = img.alloc(block.len());
    img.put(at, block);
    (img, at)
}

#[test]
fn a_vehicle_glass_block_reads_each_row_form_and_encodes_to_its_bytes() {
    let glass = glass();
    let block = glass.encode();
    // Three windows take four table slots, the last (0, 0); the first window follows the word
    // after the table.
    assert_eq!(&block[..4], b"HWGV");
    assert_eq!(u32_at(&block, 8) as usize, block.len());
    let first = 12 + 8 * 4 + 4;
    assert_eq!((u32_at(&block, 12), u32_at(&block, 16)), (3, first as u32));
    assert_eq!((u32_at(&block, 36), u32_at(&block, 40)), (0, 0));
    assert_eq!(&block[first + 0x40..first + 0x44], b"CWGV");
    // The rows' offsets run from the end of the table: one byte, then 2 + 3 + 1 + 1 + 2, then 2.
    let table = first + WINDOW;
    let offsets: Vec<u16> = (0..4).map(|i| le16(&block, table + 2 * i)).collect();
    assert_eq!(offsets, [0, 1, 1 + 9, 1 + 9 + 2]);
    assert_eq!(block.len() % 16, 0);

    let (img, at) = image_of(&block);
    let read = read(&img, |v| vehicle_glass(v, at, 10)).expect("the block reads");
    assert_eq!(read, glass);
    assert_eq!(
        read.windows
            .iter()
            .map(GlassWindow::child)
            .collect::<Vec<_>>(),
        [3, 6, 9]
    );
}

#[test]
fn a_vehicle_glass_block_that_is_not_what_its_windows_encode_to_is_refused() {
    let block = glass().encode();
    let refused = |block: &[u8], children: usize| {
        let (img, at) = image_of(block);
        read(&img, |v| vehicle_glass(v, at, children)).is_err()
    };
    assert!(!refused(&block, 10));
    // A child the fragment lacks.
    assert!(refused(&block, 9));
    // A table entry that is not its window's place.
    let mut moved = block.clone();
    moved[16] += 0x10;
    assert!(refused(&moved, 10));
    // A byte of the padding after the first window's 4 offsets and 16 bytes of rows set.
    let mut padded = block.clone();
    let end = 12 + 8 * 4 + 4 + WINDOW + 2 * 4 + 16;
    assert_ne!(end % 16, 0);
    padded[end] = 1;
    assert!(refused(&padded, 10));
    // A window without its magic.
    let mut magic = block.clone();
    magic[12 + 8 * 4 + 4 + 0x40] = b'X';
    assert!(refused(&magic, 10));
    // A total length past the block.
    let mut long = block.clone();
    long[8..12].copy_from_slice(&(block.len() as u32 + 0x10).to_le_bytes());
    assert!(refused(&long, 10));
    // Windows whose children do not ascend.
    let mut glass = glass();
    glass.windows.swap(0, 1);
    assert!(refused(&glass.encode(), 10));
}
