//! The ABI has a version number, and a plugin built for an older one still loads and runs as it was
//! built. What interface 0 had is frozen here by name, so a change to it fails this suite rather
//! than a plugin somebody already installed. A plugin built for a newer interface is refused with a
//! sentence, and one that declares an older interface may not want what only a newer one has.

use or_io::desc::Pack;
use or_plugin::{
    AlwaysWritable, Capability, Limits, Manifest, Rejected, Runtime, Subject, ABI_VERSION,
};

fn wasm(wat: &str) -> Vec<u8> {
    wat::parse_str(wat).expect("the fixture must be valid WAT")
}

#[test]
fn a_guest_built_for_interface_0_runs_under_this_host_as_it_was_built() {
    let guest = wasm(
        r#"(module
  (import "openrage" "root_type" (func $root_type (param i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "go")
    (if (i32.ne (call $root_type (i32.const 64) (i32.const 32) (i32.const 0)) (i32.const 0))
      (then unreachable))
    (if (i32.ne (i32.load (i32.const 0)) (i32.const 4)) (then unreachable))
    (if (i32.ne (i32.load (i32.const 64)) (i32.const 0x746f6f52)) (then unreachable))))"#,
    );
    let manifest = Manifest {
        id: "old".into(),
        name: "Old".into(),
        abi: 0,
        wants: vec![Capability::ReadOpenDocument],
    };
    assert_eq!(manifest.accept(), Ok(()));
    assert!(manifest.is_older());

    let pack = Pack::new("probe", "gen8");
    Runtime::new(Limits::default())
        .run(
            &guest,
            "go",
            Subject::describing(&pack, "Root"),
            manifest.requested(),
            AlwaysWritable,
            &or_plugin::WouldBeInvalid("read only".into()),
        )
        .expect("the guest found `Root` in its memory");
}

#[test]
fn a_plugin_built_for_a_newer_interface_than_the_host_knows_is_refused_with_a_sentence() {
    let later = Manifest {
        id: "later".into(),
        name: "Later".into(),
        abi: ABI_VERSION + 1,
        wants: vec![Capability::ReadOpenDocument],
    };
    let refused = later.accept().expect_err("a newer interface is not run");
    assert_eq!(
        refused,
        Rejected::Newer {
            declared: ABI_VERSION + 1,
            known: ABI_VERSION
        }
    );
    let said = refused.to_string();
    assert!(
        said.contains("update OpenRage") && said.contains("interface"),
        "{said}"
    );

    // How the host that knew only interface 0 answered a plugin built for 1: the same refusal, in the same words.
    let current = Manifest {
        abi: ABI_VERSION,
        ..later
    };
    let from_before = current
        .accept_up_to(0)
        .expect_err("an older host refuses a plugin built later");
    assert!(
        from_before.to_string().contains("update OpenRage"),
        "{from_before}"
    );
}
