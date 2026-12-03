use super::*;

#[test]
fn constants_are_written_again_only_when_what_they_were_written_for_changed() {
    let written = Written::default();
    assert!(written.changed([1.0, 2.0]), "nothing was written yet");
    assert!(!written.changed([1.0, 2.0]));
    assert!(!written.changed([1.0, 2.0]));
    assert!(written.changed([1.0, 3.0]));
    assert!(!written.changed([1.0, 3.0]));
    // Buffers made again hold nothing, whatever was written to the old ones
    written.reset();
    assert!(written.changed([1.0, 3.0]));
}
