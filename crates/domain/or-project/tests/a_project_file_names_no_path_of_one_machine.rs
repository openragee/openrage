//! What Check before sharing reads from a project file: a path that is a drive, a share or a root, and a path that climbs out of the project folder, each with where in the file it is.

use or_project::check::{machine_paths, MachinePath, MachinePathReason};

fn found(text: &str) -> Vec<MachinePath> {
    machine_paths(text.as_bytes()).expect("a project file")
}

#[test]
fn a_drive_a_share_a_root_and_a_climb_out_of_the_folder_are_each_found_where_they_stand() {
    let text = r#"{
        "documents": [{ "path": "stream/a.ydd" }, { "path": "D:\\Mods\\b.ytd" }],
        "modules": [
            { "id": "files", "kind": "files" },
            { "id": "other", "kind": "files", "link": true, "path": "D:/shared/pack" },
            { "id": "net", "kind": "files", "link": true, "path": "\\\\server\\share\\pack" },
            { "id": "home", "kind": "files", "link": true, "path": "/home/me/pack" },
            { "id": "up", "kind": "files", "link": true, "path": "../pack" }
        ]
    }"#;
    let at_and_why: Vec<(String, String, MachinePathReason)> = found(text)
        .into_iter()
        .map(|m| (m.at, m.path, m.why))
        .collect();
    assert_eq!(
        at_and_why,
        [
            (
                "documents[1].path".to_string(),
                r"D:\Mods\b.ytd".to_string(),
                MachinePathReason::Absolute
            ),
            (
                "modules[1].path".to_string(),
                "D:/shared/pack".to_string(),
                MachinePathReason::Absolute
            ),
            (
                "modules[2].path".to_string(),
                r"\\server\share\pack".to_string(),
                MachinePathReason::Absolute
            ),
            (
                "modules[3].path".to_string(),
                "/home/me/pack".to_string(),
                MachinePathReason::Absolute
            ),
            (
                "modules[4].path".to_string(),
                "../pack".to_string(),
                MachinePathReason::LeavesTheFolder
            ),
        ]
    );
}
