use naga::valid::{Capabilities, ValidationFlags, Validator};

use super::*;
use crate::dxil::ir::{BasicBlock, Body, Inst, Module, Type, Value};

const VOID: TypeId = TypeId(0);
const FLOAT: TypeId = TypeId(1);
const I32: TypeId = TypeId(2);
const I8: TypeId = TypeId(3);
const ARRAY: TypeId = TypeId(10);
const ARRAY_PTR: TypeId = TypeId(11);

fn module() -> Module {
    let record = |name: &str, fields: Vec<TypeId>| Type::Struct {
        name: Some(name.into()),
        fields,
        packed: false,
    };
    Module {
        types: vec![
            Type::Void,
            Type::Float,
            Type::Int(32),
            Type::Int(8),
            Type::Int(1),
            Type::Int(64),
            record("dx.types.ResBind", vec![I32, I32, I32, I8]),
            record("dx.types.Handle", Vec::new()),
            record("dx.types.ResourceProperties", vec![I32, I32]),
            Type::Int(16),
            Type::Array {
                len: 4,
                elem: FLOAT,
            },
            Type::Pointer {
                pointee: ARRAY,
                space: 0,
            },
            Type::Pointer {
                pointee: FLOAT,
                space: 0,
            },
        ],
        ..Module::default()
    }
}

struct Program {
    values: Vec<Value>,
    blocks: Vec<BasicBlock>,
}

impl Program {
    fn new(blocks: usize) -> Self {
        Self {
            values: Vec::new(),
            blocks: vec![BasicBlock::default(); blocks],
        }
    }

    fn constant(&mut self, ty: TypeId, constant: Constant) -> ValueId {
        self.values.push(Value {
            ty,
            kind: ValueKind::Constant(constant),
            name: None,
        });
        ValueId(self.values.len() as u32 - 1)
    }

    fn int(&mut self, ty: TypeId, value: i64) -> ValueId {
        self.constant(ty, Constant::Int(value))
    }

    fn float(&mut self, value: f32) -> ValueId {
        self.constant(FLOAT, Constant::Float(u64::from(value.to_bits())))
    }

    fn inst(&mut self, block: BlockId, ty: TypeId, op: Op) -> ValueId {
        let id = ValueId(self.values.len() as u32);
        let index = self.blocks[block.index()].insts.len() as u32;
        self.values.push(Value {
            ty,
            kind: ValueKind::Inst { block, index },
            name: None,
        });
        self.blocks[block.index()].insts.push(Inst {
            result: Some(id),
            ty,
            op,
        });
        id
    }

    fn effect(&mut self, block: BlockId, op: Op) {
        self.blocks[block.index()].insts.push(Inst {
            result: None,
            ty: VOID,
            op,
        });
    }

    fn load_input(&mut self, block: BlockId, ty: TypeId, element: i64, column: i64) -> ValueId {
        let args = vec![
            self.int(I32, element),
            self.int(I32, 0),
            self.int(I8, column),
            self.int(I32, 0),
        ];
        self.inst(
            block,
            ty,
            Op::Dx {
                op: DxOp::LOAD_INPUT,
                overload: Some(ty),
                args,
            },
        )
    }

    fn store_output(
        &mut self,
        block: BlockId,
        ty: TypeId,
        element: i64,
        column: i64,
        value: ValueId,
    ) {
        let args = vec![
            self.int(I32, element),
            self.int(I32, 0),
            self.int(I8, column),
            value,
        ];
        self.effect(
            block,
            Op::Dx {
                op: DxOp::STORE_OUTPUT,
                overload: Some(ty),
                args,
            },
        );
    }

    fn body(self) -> Body {
        Body {
            blocks: self.blocks,
            values: self.values,
        }
    }
}

fn sig(
    semantic: &str,
    index: u32,
    system_value: u32,
    component: u32,
    register: u32,
    mask: u8,
) -> SignatureElement {
    SignatureElement {
        semantic: semantic.into(),
        index,
        system_value,
        component_type: component,
        register,
        mask,
    }
}

fn target() -> SignatureElement {
    sig("SV_Target", 0, 64, 3, 0, 0xF)
}

fn lower_in(
    module: &Module,
    kind: ShaderKind,
    inputs: Vec<SignatureElement>,
    outputs: Vec<SignatureElement>,
    program: Program,
    nodes: &[Node],
) -> Result<Lowered, TranslateError> {
    let body = program.body();
    let interface = Interface {
        kind,
        inputs,
        outputs,
        threads: None,
    };
    to_naga(
        module,
        &body,
        nodes,
        &interface,
        &mut BindingPlan::default(),
    )
}

fn lower(
    kind: ShaderKind,
    inputs: Vec<SignatureElement>,
    outputs: Vec<SignatureElement>,
    program: Program,
    nodes: &[Node],
) -> Lowered {
    let lowered = lower_in(&module(), kind, inputs, outputs, program, nodes).unwrap();
    Validator::new(ValidationFlags::all(), Capabilities::default())
        .validate(&lowered.module)
        .unwrap();
    lowered
}

fn location(
    location: u32,
    interpolation: Option<naga::Interpolation>,
    sampling: Option<naga::Sampling>,
) -> Option<naga::Binding> {
    Some(naga::Binding::Location {
        location,
        interpolation,
        sampling,
        blend_src: None,
        per_primitive: false,
    })
}

fn result_bindings(lowered: &Lowered) -> Vec<Option<naga::Binding>> {
    let result = lowered.module.entry_points[0]
        .function
        .result
        .as_ref()
        .unwrap();
    let TypeInner::Struct { members, .. } = &lowered.module.types[result.ty].inner else {
        panic!("the entry point returns no struct");
    };
    members.iter().map(|m| m.binding.clone()).collect()
}

fn argument_bindings(lowered: &Lowered) -> Vec<Option<naga::Binding>> {
    let entry = &lowered.module.entry_points[0];
    entry
        .function
        .arguments
        .iter()
        .map(|a| a.binding.clone())
        .collect()
}

#[test]
fn a_vertex_program_binds_its_location_and_writes_the_position() {
    let mut p = Program::new(1);
    let two = p.float(2.0);
    let b0 = BlockId(0);
    for column in 0..4 {
        let x = p.load_input(b0, FLOAT, 0, column);
        let y = match column {
            0 => p.inst(
                b0,
                FLOAT,
                Op::Binary {
                    op: BinOp::FMul,
                    lhs: x,
                    rhs: two,
                },
            ),
            _ => x,
        };
        p.store_output(b0, FLOAT, 0, column, y);
    }
    p.effect(b0, Op::Ret { value: None });
    let inputs = vec![sig("POSITION", 0, 0, 3, 0, 0xF)];
    let outputs = vec![sig("SV_Position", 0, 1, 3, 0, 0xF)];
    let lowered = lower(
        ShaderKind::Vertex,
        inputs,
        outputs,
        p,
        &[Node::Code(b0), Node::Return(None)],
    );

    assert_eq!(
        lowered.module.entry_points[0].stage,
        naga::ShaderStage::Vertex
    );
    assert_eq!(argument_bindings(&lowered), [location(0, None, None)]);
    let position = naga::Binding::BuiltIn(naga::BuiltIn::Position { invariant: false });
    assert_eq!(result_bindings(&lowered), [Some(position)]);
    assert_eq!(lowered.fidelity, Fidelity::Equivalent);
    assert!(lowered.lowerings.is_empty());
}

#[test]
fn a_long_chain_of_getelementptr_is_refused_and_never_takes_the_stack() {
    let mut p = Program::new(1);
    let one = p.int(I32, 1);
    let zero = p.int(I32, 0);
    let b0 = BlockId(0);
    let mut pointer = p.inst(
        b0,
        ARRAY_PTR,
        Op::Alloca {
            ty: ARRAY,
            count: one,
        },
    );
    for _ in 0..100_000 {
        pointer = p.inst(
            b0,
            ARRAY_PTR,
            Op::Gep {
                inbounds: true,
                base: pointer,
                indices: vec![zero],
            },
        );
    }
    let read = p.inst(b0, FLOAT, Op::Load { ptr: pointer });
    p.store_output(b0, FLOAT, 0, 0, read);
    p.effect(b0, Op::Ret { value: None });
    let nodes = [Node::Code(b0), Node::Return(None)];
    let refused = lower_in(
        &module(),
        ShaderKind::Pixel,
        Vec::new(),
        vec![target()],
        p,
        &nodes,
    );
    assert!(matches!(refused, Err(TranslateError::Inst(_))));
}

#[test]
fn a_literal_keeps_its_width_and_a_float_naga_cannot_spell_keeps_its_bits() {
    assert_eq!(
        literal(Num::Int(16), 0xFFFF_FFFF_FFFF_8001),
        Ok(Literal::U32(0x8001))
    );
    assert_eq!(
        literal(Num::Int(32), (-2i64) as u64),
        Ok(Literal::U32(0xFFFF_FFFE))
    );
    assert_eq!(literal(Num::Bool, u64::MAX), Ok(Literal::Bool(true)));
    assert_eq!(
        literal(Num::Float(32), u64::from(1.5f32.to_bits())),
        Ok(Literal::F32(1.5))
    );
    assert_eq!(literal(Num::Float(32), 0x7FC0_0000), Err(0x7FC0_0000));
    assert_eq!(
        literal(Num::Float(16), 0xFC00),
        Err(f32::NEG_INFINITY.to_bits())
    );
}
