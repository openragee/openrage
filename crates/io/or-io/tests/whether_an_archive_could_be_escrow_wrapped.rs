//! If an escrow-wrapped resource ever arrives, does anything notice?
//!
//! # ⚠ The row is struck, and this is what survives it
//!
//! U-203 asked for escrow detection. R14 struck it on the grounds that the word
//! appears nowhere in this tree and no staged fixture carries one — an argument
//! from the **corpus**, which R11 established is usually the wrong denominator.
//!
//! So it was asked of two shipped installs instead, with
//! `openrage-cli archives --game <root>`:
//!
//! | install | archives read | entries | unknown archive mode | unknown entry marker |
//! |---|---:|---:|---:|---:|
//! | Legacy | 5,067 | 383,939 | **0** | **0** |
//! | Enhanced | 5,075 | 382,754 | **0** | **0** |
//!
//! Zero archives unreadable in either. Every archive is NG, AES or OPEN; every
//! binary entry's high word is 0 or 1. **There is no example on this machine to
//! write a detector against**, across 10,142 archives and 766,693 entries — a
//! denominator two orders of magnitude past any corpus, and the reason the row
//! is struck rather than deferred.
//!
//! (Measured at the revision this landed, on retail Legacy and Enhanced. A
//! figure over an install stays prose per `docs/guides/Documentation_Standard.md`; what is
//! asserted below is the *mechanism*, which is what a future example would meet.)
//!
//! # What is asserted instead
//!
//! Not the zero — a test cannot reach an install. What it can hold is that the
//! two places an escrow marker would appear **surface it rather than swallow
//! it**, so the day a title update ships one the tool says so instead of
//! guessing. That is worth more than a detector written against nothing, and it
//! is the part that would otherwise rot: both are one-line behaviours that a
//! well-meaning simplification could remove.

use or_io::container::rpf::RpfEncryption;

/// An unknown encryption mode stays unknown, carrying its raw value.
///
/// ⚠ Collapsing the `Other` arm into a default — treating an unrecognised magic
/// as OPEN, or as an error with the value discarded — would make an escrow
/// archive indistinguishable from a corrupt one.
#[test]
fn an_unrecognised_encryption_mode_keeps_its_raw_value() {
    // Not any of the three, and not zero.
    const UNKNOWN: u32 = 0x0E5C_0000;

    let mode = RpfEncryption::from_raw(UNKNOWN);
    assert_eq!(
        mode,
        RpfEncryption::Other(UNKNOWN),
        "an unknown mode must be `Other`, not folded into a known one"
    );
    assert_eq!(
        mode.to_raw(),
        UNKNOWN,
        "and it must round-trip, or the evidence is gone by the time anybody \
         reads the report"
    );
    assert!(
        mode.needs_crypto(),
        "an unknown mode must be assumed to need a key. Treating it as \
         plaintext would hand a caller encrypted bytes and call them content."
    );

    for known in [
        RpfEncryption::None,
        RpfEncryption::Open,
        RpfEncryption::Aes,
        RpfEncryption::Ng,
    ] {
        assert_ne!(
            RpfEncryption::from_raw(known.to_raw()),
            RpfEncryption::Other(known.to_raw()),
            "{known:?} must not read as unknown, or every archive is a candidate \
             and the census says nothing"
        );
    }
}
