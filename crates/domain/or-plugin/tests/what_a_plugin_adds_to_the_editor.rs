//! A guest that stays loaded registers a panel, a command and a setting, describes
//! widgets each frame, draws over the viewport and is told what the user did, each
//! through the capability that buys it and nothing else.
//!
//! ⚠ The sample guest is built with its `surface` feature by a nested `cargo
//! build` for wasm32-unknown-unknown into this target's scratch directory, so
//! that target must be installed; a failure to build fails the suite rather
//! than skipping it.

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, OnceLock};

use or_plugin::{
    AcceptsAnything, AlwaysWritable, Because, Call, Capability, CommandSpec, Grants, HostError,
    Limits, NeverWritable, PanelSpec, Primitive, SaveCheck, Session, SettingValue, Status,
    WouldBeInvalid,
};

const WASM32: &str = "wasm32-unknown-unknown";

fn wasm(wat: &str) -> Vec<u8> {
    wat::parse_str(wat).expect("the fixture must be valid WAT")
}

fn sample_guest() -> &'static [u8] {
    static BUILT: OnceLock<Vec<u8>> = OnceLock::new();
    BUILT.get_or_init(|| {
        let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins");
        let target_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("plugins-surface");
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status = Command::new(cargo)
            .current_dir(&plugins)
            .args([
                "build",
                "--locked",
                "--release",
                "-p",
                "or-plugin-sample",
                "--features",
                "surface",
                "--target",
                WASM32,
            ])
            .arg("--target-dir")
            .arg(&target_dir)
            .status()
            .expect("cargo runs");
        assert!(
            status.success(),
            "the sample guest did not build for {WASM32}; if the target is missing, \
             `rustup target add {WASM32}`"
        );
        std::fs::read(
            target_dir
                .join(WASM32)
                .join("release/or_plugin_sample.wasm"),
        )
        .expect("the build wrote the module")
    })
}

const SURFACE: [Capability; 4] = [
    Capability::AddPanels,
    Capability::AddCommands,
    Capability::AddSettings,
    Capability::DrawOverlays,
];

fn surface() -> Grants {
    SURFACE
        .into_iter()
        .fold(Grants::none(), |grants, c| grants.granting(c))
}

fn opened() -> Session {
    Session::open(sample_guest(), surface(), Limits::default()).expect("the sample registers")
}

fn nothing() -> Call {
    Call::without_a_document()
}

#[test]
fn a_command_runs_in_the_guest_which_reads_its_setting_and_draws_an_overlay() {
    let mut session = opened();
    session.run_command(0, nothing()).expect("the command runs");
    let epoch = session.overlay_epoch();
    let Some(Primitive::Point { at, .. }) = session.overlay().last() else {
        panic!("{:?}", session.overlay());
    };
    assert_eq!(at, &[1.0, 0.0, 0.0], "the default scale");

    assert_eq!(
        session.set_setting("scale", SettingValue::Number(3.0)),
        Some(&SettingValue::Number(3.0))
    );
    session.run_command(0, nothing()).expect("it runs again");
    let Some(Primitive::Point { at, .. }) = session.overlay().last() else {
        panic!("{:?}", session.overlay());
    };
    assert_eq!(at, &[3.0, 0.0, 0.0], "the guest read what the user chose");
    assert!(session.overlay_epoch() > epoch);

    let epoch = session.overlay_epoch();
    session
        .run_command(0, nothing())
        .expect("it runs a third time");
    assert_eq!(
        session.overlay_epoch(),
        epoch,
        "an overlay the guest draws again as it was is not a change"
    );

    assert_eq!(
        session.set_setting("scale", SettingValue::Number(99.0)),
        Some(&SettingValue::Number(10.0)),
        "kept to the range the guest declared"
    );
    assert_eq!(session.set_setting("scale", SettingValue::Bool(true)), None);
    assert_eq!(session.set_setting("nope", SettingValue::Bool(true)), None);
    assert!(
        session.run_command(1, nothing()).is_err(),
        "no command is registered at 1"
    );
}

/// `bytes` as a WAT data segment at `at`.
fn data(at: usize, bytes: &[u8]) -> String {
    let escaped: String = bytes.iter().map(|b| format!("\\{b:02x}")).collect();
    format!("(data (i32.const {at}) \"{escaped}\")")
}

#[test]
fn a_guest_that_traps_ends_its_session_and_not_the_host() {
    let panel = PanelSpec {
        id: "a".into(),
        title: "A".into(),
    }
    .encode();
    let guest = wasm(&format!(
        r#"(module
  (import "openrage" "register_panel" (func $register_panel (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  {panel}
  (func (export "register") (drop (call $register_panel (i32.const 0) (i32.const {lp}))))
  (func (export "draw_panel") (param i32) unreachable))"#,
        panel = data(0, &panel),
        lp = panel.len(),
    ));
    let mut session = Session::open(
        &guest,
        Grants::none().granting(Capability::AddPanels),
        Limits::default(),
    )
    .expect("it started");

    let trapped = session
        .draw_panel(0, nothing())
        .expect_err("a guest trap arrives as an error with the host intact");
    assert!(matches!(trapped, HostError::Guest(_)), "{trapped}");
    assert!(session.stopped().is_some());

    let after = session
        .draw_panel(0, nothing())
        .expect_err("a trapped guest's memory is not run again");
    assert!(after.to_string().contains("stopped earlier"), "{after}");
}

/// A command that reads the open file's first byte and writes back `NEW` and that byte.
fn rewriting_guest() -> Vec<u8> {
    let command = CommandSpec {
        id: "rewrite".into(),
        label: "Rewrite".into(),
        shortcut: None,
    }
    .encode();
    wasm(&format!(
        r#"(module
  (import "openrage" "register_command" (func $register_command (param i32 i32) (result i32)))
  (import "openrage" "file_size" (func $file_size (param i32) (result i32)))
  (import "openrage" "read_file" (func $read_file (param i32 i32 i32) (result i32)))
  (import "openrage" "write_file"
    (func $write_file (param i32 i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  {command}
  (func (export "register")
    (drop (call $register_command (i32.const 0) (i32.const {len}))))
  (func (export "run_command") (param i32)
    (if (i32.eqz (call $file_size (i32.const 600)))
      (then
        (drop (call $read_file (i32.const 0) (i32.const 703) (i32.const 1)))
        (i32.store8 (i32.const 700) (i32.const 78))
        (i32.store8 (i32.const 701) (i32.const 69))
        (i32.store8 (i32.const 702) (i32.const 87))
        (drop (call $write_file (i32.const 700) (i32.const 4)
                 (i32.const 800) (i32.const 128) (i32.const 640)))))))"#,
        command = data(0, &command),
        len = command.len(),
    ))
}

fn files() -> Grants {
    Grants::none()
        .granting(Capability::AddCommands)
        .granting(Capability::ReadFileBytes)
        .granting(Capability::WriteFileBytes)
}

fn serving(gate: impl or_plugin::WriteGate + 'static, check: impl SaveCheck + 'static) -> Call {
    Call::new(gate, check).with_file(Arc::new(b"OLDFILE".to_vec()))
}

#[test]
fn a_write_the_gate_or_the_check_refuses_changes_nothing_and_says_why() {
    let mut session =
        Session::open(&rewriting_guest(), files(), Limits::default()).expect("it started");

    let outcome = session
        .run_command(
            0,
            serving(
                NeverWritable("the editor is read-only".into()),
                AcceptsAnything,
            ),
        )
        .expect("it runs");
    assert_eq!(outcome.replaced, None, "{outcome:?}");
    assert!(
        matches!(
            outcome.refused.as_slice(),
            [refused] if refused.capability == Capability::WriteFileBytes
                && refused.because == Because::EmbedderRefusesWrites("the editor is read-only".into())
        ),
        "the refusal names the capability and the editor's own sentence: {:?}",
        outcome.refused
    );
    assert!(outcome
        .failures
        .iter()
        .any(|f| f.function == "write_file" && f.status == Status::NotWritable));

    let outcome = session
        .run_command(
            0,
            serving(AlwaysWritable, WouldBeInvalid("it would not load".into())),
        )
        .expect("it runs");
    assert_eq!(outcome.replaced, None);
    assert!(
        outcome.failures.iter().any(|f| f.function == "write_file"
            && f.status == Status::Refused
            && f.because.as_deref() == Some("the file was not replaced: it would not load")),
        "{:?}",
        outcome.failures
    );
}
