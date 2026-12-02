//! `worldblanket.dat`: a square grid of 16-bit cells with no header, read
//! little-endian.
//!
//! ⚠ Nothing in the file states its side, its orientation or what a cell
//! means, and the one shipped file (in the `stripped` level, whose data file
//! list does not name it) holds only 0 and 1, so the cells stay stated values.
//! Little-endian is measured: a set cell's bytes are `01 00`.

use crate::error::{Error, Result};

/// One world blanket: its cells, row by row as stored.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorldBlanket {
    pub cells: Vec<u16>,
}

impl WorldBlanket {
    /// Reads a whole file, refusing a length that is not a square of two-byte cells.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let cells = bytes.len() / 2;
        let side = cells.isqrt();
        if cells == 0 || !bytes.len().is_multiple_of(2) || side * side != cells {
            return Err(Error::Invalid {
                what: "Invalid data".into(),
                why: format!(
                    "worldblanket: {} bytes is not a square grid of two-byte cells",
                    bytes.len()
                ),
            });
        }
        Ok(Self {
            cells: bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect(),
        })
    }

    /// Writes the cells back as stored, refusing a cell count that is not a non-empty square.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let cells = self.cells.len();
        let side = cells.isqrt();
        if cells == 0 || side * side != cells {
            return Err(Error::Invalid {
                what: "Invalid data".into(),
                why: format!("worldblanket: {cells} cells is not a square grid"),
            });
        }
        Ok(self.cells.iter().flat_map(|c| c.to_le_bytes()).collect())
    }

    /// The grid's side; a cell count that is not square rounds down.
    pub fn side(&self) -> usize {
        self.cells.len().isqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_square_grid_round_trips_and_anything_else_is_refused() {
        let blanket = WorldBlanket {
            cells: vec![0, 1, 0, 0, 0, 0, 1, 0, 0],
        };
        let bytes = blanket.to_bytes().expect("saves");
        assert_eq!(&bytes[2..4], &[1, 0]);
        let reopened = WorldBlanket::from_bytes(&bytes).expect("reopens");
        assert_eq!((reopened.side(), &reopened), (3, &blanket));
        for bad in [&bytes[..17], &bytes[..16], &[][..]] {
            assert!(
                WorldBlanket::from_bytes(bad).is_err(),
                "{} bytes",
                bad.len()
            );
        }
        assert!(WorldBlanket::default().to_bytes().is_err());
        assert!(WorldBlanket {
            cells: vec![0, 1, 2],
        }
        .to_bytes()
        .is_err());
    }
}
