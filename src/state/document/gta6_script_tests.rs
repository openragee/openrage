use super::*;

#[test]
fn bytes_that_are_no_program_are_no_script() {
    // Eight zero bytes are where a program starts and are not a program.
    assert!(sniffed(&[0u8; 64]).is_none());
    assert!(sniffed(b"RSC7\0\0\0\0\0\0\0\0").is_none());
    assert!(sniffed(&[]).is_none());
    assert!(open(&[0u8; 64]).is_err());
    assert!(open(&[]).is_err());
}
