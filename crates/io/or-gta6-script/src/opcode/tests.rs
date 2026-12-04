use super::*;

fn named(name: &str) -> &'static Spec {
    let found = table::TABLE.iter().find(|row| row.name == name);
    found.expect("an opcode of that name")
}

#[test]
fn every_number_the_interpreter_dispatches_on_has_a_row() {
    let rows = table::TABLE;
    assert_eq!(rows.len(), usize::from(COUNT));
    for (number, row) in rows.iter().enumerate() {
        assert_eq!(usize::from(row.opcode), number, "{}", row.name);
    }
    // What the interpreter steps over for instructions no program was seen to hold.
    let stepped = [
        ("load_global_i8", 4),
        ("call_virtual_w", 8),
        ("postinc_local", 3),
        ("push_local_w", 4),
        ("call_virtual_ww", 9),
        ("push_virtual_function_w", 8),
        ("alloc_value_w", 5),
        ("load_static_u16", 7),
        ("op_465", 4),
        ("op_469", 2),
        ("load_vector_o24", 3),
        ("tail_call", 14),
        ("nop_508", 7),
        ("nop_510", 8),
        ("nop_514", 4),
        ("nop_515", 2),
        ("drop_523", 6),
        ("op_528", 6),
        ("nop_529", 7),
    ];
    for (name, bytes) in stepped {
        let row = named(name);
        assert_eq!((row.bytes(), row.status), (bytes, Status::Unseen), "{name}");
    }
    // Of five only the length is known, and one is written by the engine alone.
    let unknown = rows.iter().filter(|row| row.act == Act::Unknown);
    assert_eq!(unknown.count(), 5);
    assert_eq!(named("tail_call").act, Act::TailCall);
    assert_eq!(named("postdec_local").act, Act::Unwritten);
}

#[test]
fn a_step_states_the_cells_it_pops_and_pushes() {
    let callee = Callee::Local {
        at: 0x10,
        name: "func_000010".to_owned(),
    };
    let unsized_call = Op::Unsized {
        callee: callee.clone(),
        args: Some(2),
        returns: None,
    };
    let call = Op::Call {
        callee,
        args: 2,
        returns: 3,
    };
    assert_eq!(call.stack(), (2, 3));
    // A count that is not stated is given as none: the sum past such a call is not the depth.
    assert_eq!(unsized_call.stack(), (2, 0));
    assert_eq!(Op::Sink { depth: 3 }.stack(), (3, 3));
    assert_eq!(Op::Raise { depth: 4 }.stack(), (4, 4));
    assert_eq!(Op::AddrOfTop { cells: 2 }.stack(), (0, 1));
    assert_eq!(
        Op::LoadBytes {
            offset: 8,
            bytes: 12
        }
        .stack(),
        (1, 2)
    );
    let stored = Op::StoreBytes {
        offset: 0,
        bytes: 16,
        cells: 2,
    };
    assert_eq!(stored.stack(), (3, 0));
    assert!(Op::Return { cells: 1 }.leaves() && Op::Jump { to: 0 }.leaves());
    assert!(!Op::Branch { to: 0 }.leaves() && !call.leaves() && !unsized_call.leaves());
}
