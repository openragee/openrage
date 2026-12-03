//! A height map's one edit: a cell's height set, as the inspector's field sets it, as the byte the
//! file stores.

use crate::state::{AppState, Change, DocPayload, DocumentId};

fn cell_at(p: &mut DocPayload, at: usize) -> Option<&mut u8> {
    match p {
        DocPayload::HeightMap(map) => map.max.get_mut(at),
        _ => None,
    }
}

fn floor_at(p: &mut DocPayload, at: usize) -> Option<&mut u8> {
    match p {
        DocPayload::HeightMap(map) => map.min.get_mut(at),
        _ => None,
    }
}

impl AppState {
    /// Sets the cell at `col`, `row` of the height map `doc` to `height`, recorded as one step.
    pub(crate) fn set_height_map_cell(
        &mut self,
        doc: DocumentId,
        col: u16,
        row: u16,
        height: u8,
    ) -> Result<(), String> {
        let d = self
            .document_mut(doc)
            .ok_or_else(|| tr!("its document is closed"))?;
        let DocPayload::HeightMap(map) = &mut d.payload else {
            return Err(tr!("not a height map").to_string());
        };
        let at = usize::from(row) * usize::from(map.num_cols) + usize::from(col);
        let before = (map.max.get(at).copied(), map.min.get(at).copied());
        map.set_cell(col, row, height).map_err(|e| e.to_string())?;
        // The set refuses a cell either half lacks, so both were read.
        let (Some(max), Some(min)) = before else {
            return Ok(());
        };
        if (map.max[at], map.min[at]) == (max, min) {
            return Ok(());
        }
        let change = Change::part(format!("height map cell {at}"), max, move |p| {
            cell_at(p, at)
        })
        .and_part(min, move |p| floor_at(p, at));
        let label = tr!("Set cell {col}, {row}", col = col, row = row);
        self.record(doc, label, change);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::state::AppState;

    /// A 2 x 2 GTA VI height map, the first of its seven carried bytes set.
    fn pamh() -> Vec<u8> {
        let mut out = b"PAMH\x01\x13\x00\x00\x00\x00\x00\x00".to_vec();
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        for v in [0.0f32, 0.0, -10.0, 512.0, 512.0, 90.0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(2u32 * 8 + 2 * 4).to_le_bytes());
        for row in 0..2u32 {
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&2u16.to_le_bytes());
            out.extend_from_slice(&(row * 2).to_le_bytes());
        }
        out.extend_from_slice(&[40, 50, 60, 70]);
        out.extend_from_slice(&[4, 5, 6, 7]);
        out
    }

    #[test]
    fn a_cell_set_on_a_scanned_height_map_saves_through_its_writer_at_its_length() {
        use crate::state::opening_an_rpf9_archive::{
            row_at, rows, rpf9_head, scanned, settle, written, zlib,
        };
        use std::time::{Duration, Instant};

        let _serial = crate::ui::theme::serial();
        let dir = tempfile::tempdir().expect("a scratch directory");
        let mut bytes = rpf9_head(1, 0x1A0);
        bytes.resize(0x1010, 0);
        bytes.extend(zlib(&pamh()));
        let mut state = AppState::new();
        let scan = scanned(&mut state, written(dir.path(), &bytes));
        state.open_scanned_body(scan, row_at(&rows(&state, scan), 0x1010));
        settle(&mut state);
        let body = (state.active_document)
            .filter(|&d| d != scan)
            .unwrap_or_else(|| panic!("the body: {}", state.error_dialog.message));
        // Column 1 of row 0, which holds 50 over 5.
        state.set_height_map_cell(body, 1, 0, 51).expect("sets");
        let saved = dir.path().join("saved.hmap");
        assert!(state.save_active_document_as(saved.clone()));
        let deadline = Instant::now() + Duration::from_secs(30);
        while state.bg.extract_jobs.is_running() {
            state.poll_extract_job();
            assert!(Instant::now() < deadline, "the save never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        let out = std::fs::read(&saved).expect("the file");
        let mut expected = pamh();
        expected[44 + 16 + 1] = 51;
        assert_eq!(out, expected, "only the cell's byte changes");
    }
}
