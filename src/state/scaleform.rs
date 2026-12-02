//! A `.gfx` Scaleform movie as a document: its tags listed, exported to a
//! standard SWF and replaced by one imported back.

use or_io::gfx::GfxMovie;

use super::{AppState, Change, DocPayload, DocumentId};

impl AppState {
    pub fn gfx_movie(&self, doc: DocumentId) -> Result<&GfxMovie, String> {
        match self.document(doc).map(|d| &d.payload) {
            Some(DocPayload::Gfx(movie)) => Ok(movie),
            _ => Err("not a .gfx document".to_string()),
        }
    }

    /// The movie as an SWF file's bytes.
    pub fn gfx_swf(&self, doc: DocumentId) -> Result<Vec<u8>, String> {
        self.gfx_movie(doc)?.save_swf().map_err(|e| e.to_string())
    }

    /// Write the movie's SWF bytes to a picker-chosen `path`, gated by the edit gate.
    pub fn export_gfx_swf(
        &mut self,
        swf: &[u8],
        path: &std::path::Path,
    ) -> Result<Option<String>, String> {
        match self.gate_permits(Some(path)) {
            super::GateOutcome::Proceed => {}
            super::GateOutcome::Refused => return Ok(None),
            super::GateOutcome::Confirm(_) => {
                return Err(super::gta6_modding::mod_package::in_game_folder(path));
            }
        }
        std::fs::write(path, swf).map_err(|e| format!("Export failed: {e}"))?;
        Ok(Some(format!("Wrote {}", path.display())))
    }

    /// Replace the movie with the one an SWF file's bytes hold; a refused SWF changes nothing.
    pub fn gfx_import_swf(&mut self, doc: DocumentId, swf: &[u8]) -> Result<(), String> {
        let imported = GfxMovie::from_bytes(swf).map_err(|e| e.to_string())?;
        let Some(document) = self.document_mut(doc) else {
            return Err("not a .gfx document".to_string());
        };
        let DocPayload::Gfx(movie) = &mut document.payload else {
            return Err("not a .gfx document".to_string());
        };
        let before = std::mem::replace(movie, imported);
        let change = Change::part("movie", before, |p| match p {
            DocPayload::Gfx(movie) => Some(movie),
            _ => None,
        });
        self.record(doc, "Replace the movie from an SWF", change);
        Ok(())
    }
}
