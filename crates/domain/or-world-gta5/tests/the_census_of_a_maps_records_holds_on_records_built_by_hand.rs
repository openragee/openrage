//! The judgements the install suite of a map's records makes of its census, run where no install is: over records, maps of far
//! lights and signatures built by hand.
//!
//! ⚠ This is the run that says the suite's own judgements can fail and are seen to. It says nothing of a shipped file, which only
//! the install suite (`what_a_map_holds_besides_entities`) reads.

mod support;

#[path = "support/map_records.rs"]
mod map_records;

use map_records::{key, Census, CAR_GEN, LOD_LIGHT, RECORDS};
use or_io::meta::{MetaInstance, Value};

/// The census of the members over records built here, so the install suite's own judgement is seen to fail.
#[test]
fn the_census_of_a_maps_records_names_one_typed_and_never_stated_and_one_stated_and_not_typed() {
    let mut census = Census::default();
    for (class, (name, typed)) in RECORDS.iter().enumerate() {
        let mut record = MetaInstance::new(*name);
        for member in *typed {
            record.set(*member, Value::UInt(0));
        }
        census.state(class, &record);
    }
    assert_eq!(census.members_that_differ(), Vec::<String>::new());

    census.stated[CAR_GEN].remove(&key("livery"));
    let mut wider = MetaInstance::new("CLODLight");
    wider.set("aMemberNoRecordTypes", Value::UInt(0));
    census.state(LOD_LIGHT, &wider);
    assert_eq!(
        census.members_that_differ(),
        [
            "CCarGen::livery is typed and never stated",
            "CLODLight::aMemberNoRecordTypes is stated and not typed"
        ]
    );
}
