//! Which archives the index is built from and which packs register each map, over documents
//! and tables made up here.

use or_title::gta6_mount::Document;

fn document(xml: &str) -> Document {
    Document::parse(xml.as_bytes()).expect("a registration document")
}

/// A level pack of the device `device` whose one set registers `files` as archives, and is a set
/// of the level where `level` says so.
pub(in crate::index) fn pack(device: &str, files: &[&str], level: bool) -> Vec<Document> {
    let files: String = (files.iter())
        .map(|f| format!("<Item><filename>{f}</filename><fileType>RPF_FILE</fileType></Item>"))
        .collect();
    let included = if level { "<Item>town</Item>" } else { "" };
    vec![
        document(&format!(
            "<SSetupData><deviceName>{device}</deviceName><nameHash>{device}</nameHash>\
             <type>EXTRACONTENT_LEVEL_PACK</type></SSetupData>"
        )),
        document(&format!(
            "<CDataFileMgr__ContentChangeSetDef><id>town</id><fileList>{files}</fileList>\
             </CDataFileMgr__ContentChangeSetDef>"
        )),
        document(&format!(
            "<CDataFileMgr__ContentDef><includedSets>{included}</includedSets>\
             </CDataFileMgr__ContentDef>"
        )),
    ]
}
