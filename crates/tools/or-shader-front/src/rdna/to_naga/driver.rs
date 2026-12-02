//! Top-level RDNA-to-naga translation driver, control-flow structuring, and entry-point generation.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::num::NonZeroU32;

use naga::{
    BinaryOperator as Bo, Block, Expression as E, Handle, Literal, Scalar, Span, Statement,
    TypeInner, VectorSize,
};

use super::flow::Flow;
use super::{
    ends, flow, geometry, insert, mesh, trace, uniform, vector, wave, writes_float_mode,
    BlockState, Builder, Cx, Done, End, Intersection, Lowered, Lowering, Mesh, NotTranslated,
    Options, Part, Pass, Place, Reg, Registers, ResourceBindings, ResourceKind, StageIo,
    StoredImages, WaveState, AGAIN, ENDED, ENDED_BREAK, ENDED_CONTINUE, ENDED_RETURN, GEOMETRY,
    HIGH_HALVES, INSTANCE, LEAVING, LOADED_AS_FLOATS, LOOPS_LEFT, LOOP_OTHER_LANES,
    LOOP_UNCHANGING, MAX_NESTING, MIXED_NUMBER, PARAM0, POS0, POS1, RAY_TRACING, REBUILT,
    SPREAD_NESTING, SYSTEM_BASE, USER_REGISTERS, VERTEX_HALF, WAVE,
};
use crate::dxil::ShaderKind;
use crate::rdna::cfg::{Cfg, Terminator};
use crate::rdna::decode::{Inst, Operand};
use crate::rdna::sym::{self, State, EXEC};
use crate::rdna::Program;

/// The most statements one block of a long run holds: the run is written as blocks of this
/// many, one after another. naga's Metal writer forgets a block's named values one by one when
/// the block ends, at a cost that grows with the square of how many it named.
const RUN: usize = 64;
/// The most constructs of the structured form one block of a long list holds.
const LIST: usize = 16;

impl Cx<'_> {
    /// The system value a pixel program finds in its `k`th vector register after the barycentric pair:
    /// the position components its signature reads, in order, then the front face: one, or nought
    /// for a back face.
    // ⚠ The game's programs test the facing register as a dword against nought
    // (`v_cmp_lg_u32 0, v`), so a back face must read nought: minus one reads as a front face.
    fn system_input(&mut self, k: u8) -> Option<Handle<E>> {
        let program = self.program;
        let read: Vec<u32> = (0..4)
            .filter(|c| (program.position_read >> c) & 1 != 0)
            .collect();
        if let Some(&component) = read.get(usize::from(k)) {
            let position = self.position();
            let value = self.b.index(position, component);
            return Some(self.b.bits(value));
        }
        if !program.front_face || usize::from(k) != read.len() {
            return None;
        }
        let global = match self.io.front_face {
            Some(global) => global,
            None => {
                let ty = self.ty(TypeInner::Scalar(Scalar::BOOL));
                let global = self.private("front_facing".to_owned(), ty);
                self.io.front_face = Some(global);
                global
            }
        };
        let pointer = self.global(global);
        let front = self.b.load(pointer);
        let (yes, no) = (self.b.u32(1f32.to_bits()), self.b.u32(0));
        Some(self.b.select(front, yes, no))
    }

    /// Ends this lane from the function it began in.
    fn finish_lane(&mut self) {
        self.finish_lane_at(Place::default());
    }

    /// Ends this lane: a pixel lane the program switched off writes nothing. A function
    /// statements were moved to says that the lane ended, for the one that called it to end too.
    fn finish_lane_at(&mut self, place: Place) {
        if self.io.fragment && self.blk.masked {
            let active = self.active();
            let condition = self.b.lnot(active);
            let mut accept = Block::new();
            accept.push(Statement::Kill, Span::UNDEFINED);
            self.b.push(Statement::If {
                condition,
                accept,
                reject: Block::new(),
            });
        }
        if place.moved {
            let ended = self.b.u32(ENDED_RETURN);
            self.put(ENDED, ended);
        }
        self.b.push(Statement::Return { value: None });
    }

    /// The blocks as one loop over a switch on the number of the block to run next, for a graph that
    /// no nest of ifs and loops reproduces.
    fn dispatch(&mut self, ends: &[End], blocks: Vec<Block>) {
        let entry = self.b.u32(0);
        self.put(Reg::Next, entry);
        self.b.open();
        let selector = self.raw(Reg::Next);
        // ⚠ Where the module holds a barrier each block stands under an `if` of its own, one
        // after another, and no `switch`: Direct3D 12's software adapter ends its process on a
        // barrier in an arm of a switch of three ways or more, taken or not. The number was
        // read once, where the round starts, so one block runs a round as one case did.
        let meets = self.wave.shared_wave.meets;
        let count = blocks.len() as u32;
        let mut cases = Vec::with_capacity(blocks.len() + 1);
        for (index, (statements, end)) in blocks.into_iter().zip(ends).enumerate() {
            let this = meets.then(|| {
                let number = self.b.u32(index as u32);
                self.b.bin(Bo::Equal, selector, number)
            });
            self.b.open();
            self.b.push(Statement::Block(statements));
            match *end {
                End::Return => self.finish_lane(),
                End::Jump(to) => {
                    let to = self.b.u32(to);
                    self.put(Reg::Next, to);
                }
                End::Branch { then, otherwise } => {
                    let condition = self.raw(Reg::Cond(index as u32));
                    // Two stores under an if: Direct3D's older compiler stops on a choice
                    // of two values assigned to the variable a switch in a loop reads.
                    let (then, otherwise) = (self.b.u32(then), self.b.u32(otherwise));
                    self.put(Reg::Next, otherwise);
                    self.when(condition, |cx| {
                        cx.put(Reg::Next, then);
                        Ok(())
                    })
                    .unwrap_or(());
                }
            }
            let body = self.b.close();
            match this {
                Some(condition) => self.b.push(Statement::If {
                    condition,
                    accept: body,
                    reject: Block::new(),
                }),
                None => cases.push(naga::SwitchCase {
                    value: naga::SwitchValue::U32(index as u32),
                    body,
                    fall_through: false,
                }),
            }
        }
        // A number of no block ends the thread.
        self.b.open();
        self.b.push(Statement::Return { value: None });
        let none = self.b.close();
        if meets {
            let count = self.b.u32(count);
            let past = self.b.bin(Bo::GreaterEqual, selector, count);
            self.b.push(Statement::If {
                condition: past,
                accept: none,
                reject: Block::new(),
            });
        } else {
            cases.push(naga::SwitchCase {
                value: naga::SwitchValue::Default,
                body: none,
                fall_through: false,
            });
            self.b.push(Statement::Switch { selector, cases });
        }
        let body = self.b.close();
        self.b.push(Statement::Loop {
            body,
            continuing: Block::new(),
            break_if: None,
        });
    }

    /// Lowers one block alone: every value crosses blocks in a local, so its statements stand by themselves.
    fn block(
        &mut self,
        index: u32,
        block: &crate::rdna::cfg::Block,
        state: State,
    ) -> Result<Lowering, NotTranslated> {
        self.blk.index = index;
        self.blk.state = state;
        self.blk.used.clear();
        self.blk.defined.clear();
        self.blk.versions.clear();
        self.blk.permuted.clear();
        self.wave.waved.clear();
        self.wave.chosen.clear();
        self.wave.shared_wave.masks.clear();
        (self.wave.shared_wave.met, self.wave.shared_wave.last) = (false, None);
        self.blk.carry = None;
        self.b.open();
        self.b.open();
        for (pc, inst) in &block.insts {
            self.wave.shared_wave.begin();
            self.inst(*pc, inst)?;
            sym::step_at(&mut self.blk.state, *pc, inst, self.program.wave32);
            // Between two instructions nothing is held but in locals, a sum's carry aside.
            if self.blk.carry.is_none() && self.b.written() >= RUN {
                self.b.close_run();
                self.b.open();
            }
        }
        self.swizzles_past(block);
        self.region_leave(block);
        // A neighbour's value still held where the block ends may be read by another block.
        let left = (self.blk.permuted.keys()).map(|&n| (index, n));
        self.blk.rebuilt.extend(left.filter(|_| self.io.fragment));
        self.b.close_run();
        Ok(Lowering {
            block: self.b.close(),
            used: std::mem::take(&mut self.blk.used),
            defined: std::mem::take(&mut self.blk.defined),
            maybe: std::mem::take(&mut self.blk.maybe),
        })
    }

    /// A statement that leaves or reruns a loop: itself inside a loop of this function, else
    /// the word of it left for the function that called this one.
    fn leave_loop(&mut self, place: Place, statement: Statement, ended: u32) -> Done {
        match (place.loops > 0, place.moved) {
            (true, _) => self.b.push(statement),
            (false, true) => {
                let ended = self.b.u32(ended);
                self.put(ENDED, ended);
                self.b.push(Statement::Return { value: None });
            }
            (false, false) => {
                return Err(NotTranslated::Structure(
                    "a loop is left where none is open".to_owned(),
                ))
            }
        }
        Ok(())
    }

    /// The structured statements of `nodes`, each block's own statements taken from `blocks`;
    /// `parts` holds what the blocks of each function statements were moved to were lowered in.
    fn flow(
        &mut self,
        nodes: &[Flow],
        blocks: &mut [Option<Block>],
        parts: &mut [Part],
        place: Place,
    ) -> Done {
        // A long list is written as blocks one after another, as a long run of a block's own
        // statements is: each construct reads its condition just before itself.
        if nodes.len() <= LIST {
            return self.flow_list(nodes, blocks, parts, place);
        }
        for list in nodes.chunks(LIST) {
            self.b.open();
            let written = self.flow_list(list, blocks, parts, place);
            self.b.close_run();
            written?;
        }
        Ok(())
    }

    fn flow_list(
        &mut self,
        nodes: &[Flow],
        blocks: &mut [Option<Block>],
        parts: &mut [Part],
        place: Place,
    ) -> Done {
        for node in nodes {
            match node {
                Flow::Code(block) => {
                    let statements = (blocks.get_mut(*block as usize))
                        .and_then(Option::take)
                        .ok_or_else(|| {
                            NotTranslated::Structure(format!("block {block} is emitted twice"))
                        })?;
                    self.b.push(Statement::Block(statements));
                }
                Flow::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    let condition = self.raw(Reg::Cond(*cond));
                    let accept = self.nested(then, blocks, parts, place)?;
                    let reject = self.nested(otherwise, blocks, parts, place)?;
                    self.b.push(Statement::If {
                        condition,
                        accept,
                        reject,
                    });
                }
                Flow::Loop(body) => {
                    let inside = Place {
                        loops: place.loops + 1,
                        ..place
                    };
                    let body = self.nested(body, blocks, parts, inside)?;
                    self.b.push(Statement::Loop {
                        body,
                        continuing: Block::new(),
                        break_if: None,
                    });
                }
                Flow::Break => self.leave_loop(place, Statement::Break, ENDED_BREAK)?,
                Flow::Continue => self.leave_loop(place, Statement::Continue, ENDED_CONTINUE)?,
                Flow::Return => self.finish_lane_at(place),
                Flow::Leave(to) => {
                    let to = self.b.u32(to + 1);
                    self.put(LEAVING, to);
                }
                Flow::Arrive(to) => {
                    let (held, this) = (self.raw(LEAVING), self.b.u32(to + 1));
                    let here = self.b.bin(Bo::Equal, held, this);
                    self.when(here, |cx| {
                        let nowhere = cx.b.u32(0);
                        cx.put(LEAVING, nowhere);
                        Ok(())
                    })?;
                }
                Flow::Guard(body) => {
                    let (held, nowhere) = (self.raw(LEAVING), self.b.u32(0));
                    let condition = self.b.bin(Bo::Equal, held, nowhere);
                    let accept = self.nested(body, blocks, parts, place)?;
                    self.b.push(Statement::If {
                        condition,
                        accept,
                        reject: Block::new(),
                    });
                }
                Flow::Unwind(loops) => {
                    let loops = self.b.u32(*loops);
                    self.put(LOOPS_LEFT, loops);
                }
                Flow::Unwound => {
                    let left = self.raw(LOOPS_LEFT);
                    let any = self.b.ne0(left);
                    self.when(any, |cx| {
                        let one = cx.b.u32(1);
                        let fewer = cx.b.bin(Bo::Subtract, left, one);
                        cx.put(LOOPS_LEFT, fewer);
                        cx.leave_loop(place, Statement::Break, ENDED_BREAK)
                    })?;
                }
                Flow::Again => {
                    let one = self.b.u32(1);
                    self.put(AGAIN, one);
                }
                Flow::Resume => {
                    let again = self.raw(AGAIN);
                    let asked = self.b.ne0(again);
                    self.when(asked, |cx| {
                        let zero = cx.b.u32(0);
                        cx.put(AGAIN, zero);
                        cx.leave_loop(place, Statement::Continue, ENDED_CONTINUE)
                    })?;
                }
                Flow::Call(number, body) => self.moved(*number, body, blocks, parts, place)?,
            }
        }
        Ok(())
    }

    /// Statements moved to a function of their own: the function, its call, and after the call
    /// whatever it left for its caller to do, a loop to leave or run again or the lane to end.
    fn moved(
        &mut self,
        number: usize,
        body: &[Flow],
        blocks: &mut [Option<Block>],
        parts: &mut [Part],
        place: Place,
    ) -> Done {
        let missing = || NotTranslated::Structure(format!("function {number} has no blocks"));
        let part = parts.get_mut(number).ok_or_else(missing)?;
        std::mem::swap(&mut self.b, &mut part.0);
        std::mem::swap(&mut self.blk.locals, &mut part.1);
        let inside = Place {
            loops: 0,
            moved: true,
        };
        let written = self.flow(body, blocks, parts, inside);
        let part = parts.get_mut(number).ok_or_else(missing)?;
        let builder = std::mem::replace(&mut self.b, std::mem::take(&mut part.0));
        std::mem::swap(&mut self.blk.locals, &mut part.1);
        written?;
        let mut function = builder.finish();
        function.name = Some(format!("part{number}"));
        let function = self.module.functions.append(function, Span::UNDEFINED);
        self.b.push(Statement::Call {
            function,
            arguments: Vec::new(),
            result: None,
        });
        let ended = self.raw(ENDED);
        if place.loops == 0 {
            // No loop of this function is open: whatever the call left is this one's caller's too.
            let any = self.b.ne0(ended);
            return self.when(any, |cx| {
                cx.b.push(Statement::Return { value: None });
                Ok(())
            });
        }
        for (how, statement) in [
            (ENDED_BREAK, Statement::Break),
            (ENDED_CONTINUE, Statement::Continue),
        ] {
            let how = self.b.u32(how);
            let so = self.b.bin(Bo::Equal, ended, how);
            self.when(so, |cx| {
                let zero = cx.b.u32(0);
                cx.put(ENDED, zero);
                cx.b.push(statement);
                Ok(())
            })?;
        }
        let how = self.b.u32(ENDED_RETURN);
        let so = self.b.bin(Bo::Equal, ended, how);
        self.when(so, |cx| {
            cx.b.push(Statement::Return { value: None });
            Ok(())
        })
    }

    fn nested(
        &mut self,
        nodes: &[Flow],
        blocks: &mut [Option<Block>],
        parts: &mut [Part],
        place: Place,
    ) -> Result<Block, NotTranslated> {
        self.b.open();
        let lowered = self.flow(nodes, blocks, parts, place);
        let block = self.b.close();
        lowered.map(|()| block)
    }

    /// The axis of its group's number a compute program finds in scalar register `r`.
    fn group_axis(&self, r: u8) -> Option<u32> {
        let launch = self.io.launch?;
        let nth = r.checked_sub(launch.user_registers)?;
        (0..3u32)
            .filter(|axis| (launch.group_axes >> axis) & 1 != 0)
            .nth(usize::from(nth))
    }

    /// Gives each register the entry reads before any write its value, or refuses the read.
    /// `handed` are the registers some read finds unwritten on every path: any other one is
    /// unwritten only on paths that switch its lane off, and reads as zero there.
    fn live_ins(&mut self, live: &BTreeMap<Reg, u32>, handed: &BTreeSet<Reg>) -> Done {
        let (one, zero) = (self.b.u32(1), self.b.u32(0));
        match self.wave.shared_wave.threads.filter(|_| self.wave.exact) {
            // The wave kept whole starts with every lane of its width, of which a store to
            // the lane mask keeps those the group has a thread for.
            Some(_) => {
                let lanes = wave::lanes_of(wave::width(self.program));
                let [low, high] = lanes.map(|lanes| self.b.u32(lanes));
                self.put(Reg::S(EXEC), low);
                self.put(Reg::S(EXEC + 1), high);
            }
            None => {
                self.put(Reg::S(EXEC), one);
                self.put(Reg::S(EXEC + 1), zero);
            }
        }
        let given = self.region_take(live);
        for (&reg, &pc) in live {
            if given.contains(&reg) {
                continue;
            }
            if let Some(value) = self.pair_live_in(reg, pc, handed)? {
                self.put(reg, value);
                continue;
            }
            match reg {
                Reg::S(r) if r == EXEC || r == EXEC + 1 => {}
                // A mesh thread's launch number is its group's first plus its own; the wave it is in
                // sits in the top byte of the third scalar register.
                Reg::V(5) | Reg::S(3) if self.io.mesh.is_some() => {
                    let Some(mesh) = self.io.mesh else { continue };
                    let (thread, group) = self.mesh_ids(mesh);
                    let value = match reg {
                        Reg::V(_) => {
                            let threads = self.mesh_threads();
                            let threads = self.b.u32(threads);
                            let first = self.b.bin(Bo::Multiply, group, threads);
                            self.b.bin(Bo::Add, first, thread)
                        }
                        _ => {
                            let (lanes, top) = (self.b.u32(WAVE.trailing_zeros()), self.b.u32(24));
                            let wave = self.b.bin(Bo::ShiftRight, thread, lanes);
                            self.b.bin(Bo::ShiftLeft, wave, top)
                        }
                    };
                    self.put(reg, value);
                }
                // A compute thread's number in its group, an axis a register, and its group's
                // number in the scalar registers after the user's.
                Reg::V(n) if self.io.ids.is_some() && n < 3 => {
                    let value = self.launch_number(0, u32::from(n));
                    self.put(reg, value);
                }
                Reg::S(r) if self.group_axis(r).is_some() => {
                    let axis = self.group_axis(r).unwrap_or(0);
                    let value = self.launch_number(1, axis);
                    self.put(reg, value);
                }
                Reg::S(r) if r < USER_REGISTERS => {
                    let global = match self.io.user_data {
                        Some(global) => global,
                        None => {
                            let inner = self.rows(u32::from(USER_REGISTERS) / 4);
                            let global = self.bound(
                                "user_data".to_owned(),
                                inner,
                                naga::AddressSpace::Uniform,
                                ResourceKind::UserData,
                                None,
                            );
                            self.io.user_data = Some(global);
                            global
                        }
                    };
                    let pointer = self.global(global);
                    let row = self.b.index(pointer, u32::from(r) / 4);
                    let cell = self.b.index(row, u32::from(r) % 4);
                    let value = self.b.load(cell);
                    self.put(reg, value);
                }
                Reg::V(n) if self.io.fragment && n >= SYSTEM_BASE => {
                    let value = match self.system_input(n - SYSTEM_BASE) {
                        Some(value) => value,
                        None if !handed.contains(&reg) => zero,
                        None => {
                            return Err(NotTranslated::LiveIn {
                                pc,
                                register: reg.name(),
                            })
                        }
                    };
                    self.put(reg, value);
                }
                // The pair a pixel interpolates by, read as numbers: its weights of the second
                // and the third vertex of its triangle.
                Reg::V(n) if self.io.fragment && n < SYSTEM_BASE => {
                    let global = match self.io.barycentric {
                        Some(global) => global,
                        None => {
                            let ty = vector(&mut self.module, VectorSize::Tri, Scalar::F32);
                            let global = self.private("barycentric".to_owned(), ty);
                            self.io.barycentric = Some(global);
                            global
                        }
                    };
                    let pointer = self.global(global);
                    let cell = self.b.index(pointer, u32::from(n) + 1);
                    let weight = self.b.load(cell);
                    let value = self.b.bits(weight);
                    self.put(reg, value);
                    self.note(
                        "the pair a pixel interpolates by read as its weights of two vertices",
                    );
                }
                // A vertex program's first and fourth vector registers: the vertex's number and the instance's.
                Reg::V(0 | INSTANCE) if self.io.vertex => {
                    let held = match reg {
                        Reg::V(0) => self.io.vertex_index,
                        _ => self.io.instance_index,
                    };
                    let global = match held {
                        Some(global) => global,
                        None => {
                            let ty = self.ty(TypeInner::Scalar(Scalar::U32));
                            match reg {
                                Reg::V(0) => {
                                    let global = self.private("vertex_index".to_owned(), ty);
                                    self.io.vertex_index = Some(global);
                                    global
                                }
                                _ => {
                                    let global = self.private("instance_index".to_owned(), ty);
                                    self.io.instance_index = Some(global);
                                    global
                                }
                            }
                        }
                    };
                    let pointer = self.global(global);
                    let value = self.b.load(pointer);
                    self.put(reg, value);
                }
                _ if !handed.contains(&reg) => self.put(reg, zero),
                // A compute thread is handed its numbers and nothing else: any other vector
                // register it reads unwritten holds what the hardware left there, such as the
                // components a four-component store names past the ones its buffer keeps.
                Reg::V(_) if self.io.ids.is_some() => self.put(reg, zero),
                _ => {
                    return Err(NotTranslated::LiveIn {
                        pc,
                        register: reg.name(),
                    })
                }
            }
        }
        Ok(())
    }
}

/// A set of the program's registers, a bit each by its place among them.
type Bits = Vec<u64>;

/// Adds to `into` what `from` holds and `without` does not; whether that added anything.
fn add_bits(into: &mut Bits, from: &Bits, without: Option<&Bits>) -> bool {
    let mut changed = false;
    for (k, (slot, &more)) in into.iter_mut().zip(from).enumerate() {
        let new = *slot | (more & !without.map_or(0, |bits| bits[k]));
        changed |= new != *slot;
        *slot = new;
    }
    changed
}

/// Whether a block after `block` reads `reg` as that block left it.
fn read_after(lowered: &[Lowering], successors: &[Vec<usize>], block: usize, reg: Reg) -> bool {
    let mut work: Vec<usize> = successors.get(block).cloned().unwrap_or_default();
    let mut seen = BTreeSet::new();
    while let Some(at) = work.pop() {
        let Some(l) = lowered.get(at).filter(|_| seen.insert(at)) else {
            continue;
        };
        if l.used.contains_key(&reg) {
            return true;
        }
        if !l.defined.contains(&reg) {
            work.extend(successors.get(at).into_iter().flatten());
        }
    }
    false
}

/// What the blocks' sets say of the registers the program is given: `handed` are those some
/// block reads with no write on any path to the read (a read that only some paths leave
/// unwritten is of a lane those paths switched off), and `live` those the entry may read before
/// anything writes them, each with the first word that reads it.
// Each block is taken up again only when a set that reaches it grew, and a set is a word a
// 64 registers: the sets of every block of a long program settle in a pass or two.
fn register_flow(
    lowered: &[Lowering],
    successors: &[Vec<usize>],
) -> (BTreeSet<Reg>, BTreeMap<Reg, u32>) {
    let regs: Vec<Reg> = (lowered.iter())
        .flat_map(|l| l.used.keys().chain(&l.defined).chain(&l.maybe))
        .copied()
        .collect::<BTreeSet<Reg>>()
        .into_iter()
        .collect();
    let bits = |of: &mut dyn Iterator<Item = &Reg>| {
        let mut set: Bits = vec![0; regs.len().div_ceil(64)];
        for reg in of {
            if let Ok(place) = regs.binary_search(reg) {
                set[place / 64] |= 1 << (place % 64);
            }
        }
        set
    };
    let has = |set: &Bits, reg: &Reg| {
        (regs.binary_search(reg)).is_ok_and(|place| set[place / 64] >> (place % 64) & 1 != 0)
    };
    let used: Vec<Bits> = (lowered.iter().map(|l| bits(&mut l.used.keys()))).collect();
    let defined: Vec<Bits> = (lowered.iter().map(|l| bits(&mut l.defined.iter()))).collect();
    let writes: Vec<Bits> = (lowered.iter())
        .map(|l| bits(&mut l.defined.iter().chain(&l.maybe)))
        .collect();

    // What some path to a block's entry wrote.
    let mut written: Vec<Bits> = vec![bits(&mut std::iter::empty()); lowered.len()];
    let mut work: BTreeSet<usize> = (0..lowered.len()).collect();
    while let Some(block) = work.pop_first() {
        let mut out = written[block].clone();
        add_bits(&mut out, &writes[block], None);
        for &next in &successors[block] {
            if add_bits(&mut written[next], &out, None) {
                work.insert(next);
            }
        }
    }
    let handed = (lowered.iter().zip(&written))
        .flat_map(|(l, written)| l.used.keys().filter(move |reg| !has(written, reg)))
        .copied()
        .collect();

    // What a block's entry may read before anything writes it.
    let mut before = vec![Vec::new(); lowered.len()];
    for (block, nexts) in successors.iter().enumerate() {
        for &next in nexts {
            before[next].push(block);
        }
    }
    let mut live = used;
    let mut work: BTreeSet<usize> = (0..lowered.len()).collect();
    while let Some(block) = work.pop_last() {
        let reads = live[block].clone();
        for &from in &before[block] {
            if add_bits(&mut live[from], &reads, Some(&defined[from])) {
                work.insert(from);
            }
        }
    }
    let mut first: BTreeMap<Reg, u32> = BTreeMap::new();
    for l in lowered.iter().rev() {
        for (&reg, &pc) in &l.used {
            if live.first().is_some_and(|entry| has(entry, &reg)) {
                // The earliest block's read names the register.
                first.insert(reg, pc);
            }
        }
    }
    (handed, first)
}

/// Whether any instruction of the graph changes the lane mask.
fn masks_lanes(cfg: &Cfg) -> bool {
    cfg.blocks.values().flat_map(|b| &b.insts).any(|(_, inst)| {
        let name = inst.name();
        let writes_exec = match inst {
            Inst::Sop1 { dst, .. } | Inst::Sop2 { dst, .. } | Inst::Sopk { dst, .. } => {
                matches!(dst, Operand::ExecLo | Operand::ExecHi)
            }
            _ => false,
        };
        writes_exec || name.starts_with("v_cmpx") || name.contains("exec")
    })
}

/// The words of the instructions that take the lanes a pixel program kills out of its live
/// lanes: a mask less the running lanes, then a branch taken, with no lane left, to where
/// the program ends having computed nothing more.
// ⚠ The same instruction before a branch taken while a lane is left is a loop that takes its
// lanes in turns: answered as a kill is, that the wave always holds a lane, it never ends.
fn kills(cfg: &Cfg) -> BTreeSet<u32> {
    let ends = |start: u32| {
        cfg.blocks.get(&start).is_some_and(|block| {
            let scalar =
                |inst: &Inst| matches!(inst, Inst::Exp { .. }) || inst.name().starts_with("s_");
            block.terminator == Terminator::End && block.insts.iter().all(|(_, inst)| scalar(inst))
        })
    };
    (cfg.blocks.values())
        .filter_map(|block| {
            let Terminator::Branch { taken, .. } = block.terminator else {
                return None;
            };
            let [.., (pc, test), (_, branch)] = &block.insts[..] else {
                return None;
            };
            let kill = matches!(test.name(), "s_andn2_b64" | "s_andn2_b32")
                && branch.name() == "s_cbranch_scc0"
                && ends(taken);
            kill.then_some(*pc)
        })
        .collect()
}

/// Every lane of a vector register an instruction of the graph writes a scalar into.
fn spilled(cfg: &Cfg) -> BTreeSet<Reg> {
    (cfg.blocks.values().flat_map(|b| &b.insts))
        .filter_map(|(_, inst)| match inst {
            Inst::Vop3 { dst, srcs, .. } if inst.name() == "v_writelane_b32" => match srcs[1] {
                Operand::Int(lane) => Some(Reg::Spill(*dst, lane as u8)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The deepest nest of ifs and loops a module is given. naga's validator and its writers
/// recurse a frame for each, and a frame of an unoptimized build is tens of kilobytes: 24
/// nested ifs validate on a first thread's megabyte and 32 overflow it.
const MAX_WORDS: usize = 1 << 18;
const TOO_LONG: &str = "a program of more than 262,144 words: longer than any the game ships, \
    and a module of it would take this front end more time and memory than a file is owed";

/// The naga module of a pixel or vertex program that stands alone.
pub fn lower(program: &Program, cfg: &Cfg) -> Result<Lowered, NotTranslated> {
    lower_with(program, cfg, &Options::default())
}

/// The naga module of a pixel or vertex program, told what its neighbours need of it.
pub fn lower_with(
    program: &Program,
    cfg: &Cfg,
    options: &Options,
) -> Result<Lowered, NotTranslated> {
    if program.words.len() > MAX_WORDS {
        return Err(NotTranslated::Pipeline(TOO_LONG));
    }
    // Half of a geometry pair, given the other: the two joined into one program.
    if let Some(joined) = (options.pair.as_deref()).and_then(|pair| geometry::joined(program, pair))
    {
        let (program, split) = joined?;
        let cfg =
            Cfg::build(&program.words).map_err(|why| NotTranslated::Structure(why.to_string()))?;
        return lower_as(&program, &cfg, options, Some(&split), None);
    }
    if let Some(region) = &options.region {
        let walk = trace::cut(cfg, region)?;
        return lower_as(program, &walk.cfg, options, None, Some(&walk));
    }
    lower_as(program, cfg, options, None, None)
}

/// [`lower_with`], of a program that may be the joined halves of a geometry pair.
fn lower_as(
    program: &Program,
    cfg: &Cfg,
    options: &Options,
    split: Option<&geometry::Split>,
    walk: Option<&trace::Cut>,
) -> Result<Lowered, NotTranslated> {
    let (mut told, mut eager, mut shared) = (StoredImages::new(), false, None);
    // What a walk's registers hold where it starts is what the whole program left in them.
    let mut read = walk.map(|walk| Read::of(program, walk.whole));
    // A program that walks structures itself, a lane an invocation where it holds nothing of
    // the wave; whatever stops that lowering, the ones below say what the program is.
    while options.arena && wave::may_be_private(program, cfg) {
        let round = Round {
            told: &told,
            eager,
            shared: None,
            private: true,
        };
        match lower_pass(program, cfg, &mut read, options, round, split, walk) {
            Ok(Pass::Done(lowered, _)) => return Ok(*lowered),
            Ok(Pass::Again(more)) => told.extend(more),
            Err(NotTranslated::Descriptor {
                what: MIXED_NUMBER, ..
            }) if !eager => eager = true,
            Err(_) => break,
        }
    }
    // Such a program whose lanes do hold something of the wave: the wave kept whole in the
    // memory its group shares, which the lowerings below do not come to.
    if options.arena && wave::may_be_private(program, cfg) {
        shared = wave::waves(program);
    } else if options.arena
        && program.kind == ShaderKind::Compute
        && program.launch.is_some()
        && wave::tests_nodes(cfg)
    {
        return Err(NotTranslated::Pipeline(wave::NOT_ONE_WAVE));
    }
    // What the lowering onto the device's subgroup came to, where it stands if the one
    // through shared memory stops: a group of several waves, or one that asked for its wave
    // only to read a first lane.
    let mut alone = None;
    let cut;
    let mut cfg = cfg;
    loop {
        let round = Round {
            told: &told,
            eager,
            shared,
            private: false,
        };
        match lower_pass(program, cfg, &mut read, options, round, split, walk) {
            // A compute group lowered onto its device's subgroup: again, with its waves in
            // the memory the group shares, which every device runs alike.
            Ok(Pass::Done(lowered, wants_wave)) => {
                let wanted = wants_wave && program.words.len() <= FIRST_LANE_WORDS;
                let again = (lowered.subgroups || wanted) && !options.wave && shared.is_none();
                let Some(shape) = wave::waves(program).filter(|_| again) else {
                    return Ok(*lowered);
                };
                shared = Some(shape);
                if shape.1 > 1 || !lowered.subgroups {
                    alone = Some(lowered);
                }
                if shape.1 > 1 {
                    cut = wave::split(cfg);
                    cfg = &cut;
                    read = None;
                    break;
                }
            }
            // Each round names an image no earlier one did, so the rounds end.
            Ok(Pass::Again(more)) => told.extend(more),
            Err(NotTranslated::Descriptor {
                what: MIXED_NUMBER, ..
            }) if !eager => eager = true,
            Err(stopped) => return alone.map_or(Err(stopped), |alone| Ok(*alone)),
        }
    }
    // Waves that take turns, over the graph cut where a wave waits for its group.
    loop {
        let round = Round {
            told: &told,
            eager,
            shared,
            private: false,
        };
        match lower_pass(program, cfg, &mut read, options, round, split, walk) {
            Ok(Pass::Done(lowered, _)) => return Ok(*lowered),
            Ok(Pass::Again(more)) => told.extend(more),
            Err(NotTranslated::Descriptor {
                what: MIXED_NUMBER, ..
            }) if !eager => eager = true,
            Err(stopped) => return alone.map_or(Err(stopped), |alone| Ok(*alone)),
        }
    }
}

/// The longest compute program whose wave is kept in shared memory only to read a first
/// lane. A wave there makes an exchange at every branch and comparison, and its module takes
/// over twice the time to validate and write as the one that reads this lane. A longer
/// program reads this lane, counted.
const FIRST_LANE_WORDS: usize = 1 << 16;

struct Read {
    first_exact: BTreeSet<u32>,
    first_entry: BTreeMap<u32, u8>,
    states: BTreeMap<u32, State>,
}

impl Read {
    fn of(program: &Program, cfg: &Cfg) -> Self {
        Self {
            first_exact: uniform::first_lanes(cfg, program.wave32),
            first_entry: uniform::entry_lanes(cfg),
            states: sym::solve_for(cfg, program.wave32),
        }
    }
}

/// What one lowering is told by the ones before it.
#[derive(Clone, Copy)]
struct Round<'a> {
    /// The images earlier lowerings found the program stores to.
    told: &'a StoredImages,
    /// Whether every table load also reads its words as numbers into its registers.
    eager: bool,
    /// A compute group's wave kept in the memory the group shares, as [`wave::waves`] shapes it.
    shared: Option<(u32, u32)>,
    /// Whether an invocation is one lane with nothing of the others ([`wave::NOT_PRIVATE`]).
    private: bool,
}

impl Round<'_> {
    /// Whether the waves of a group of several take turns, a block of one wave at a time.
    fn turns(&self) -> bool {
        self.shared.is_some_and(|(_, waves)| waves > 1)
    }
}

/// One lowering, which reads the images `round.told` names through the bindings they are stored to.
fn lower_pass(
    program: &Program,
    cfg: &Cfg,
    read: &mut Option<Read>,
    options: &Options,
    round: Round<'_>,
    split: Option<&geometry::Split>,
    walk: Option<&trace::Cut>,
) -> Result<Pass, NotTranslated> {
    let stage = stage_of(program, cfg, options)?;
    let starts: Vec<u32> = cfg.blocks.keys().copied().collect();
    let (successors, ends) = block_ends(program, cfg, &starts)?;
    // A graph with a loop entered at two blocks still runs, block by block, in a dispatch
    // loop, and so do the waves of a group of several, a block of one wave at a time.
    let turns = round.turns();
    let (nodes, unstructured) = match flow::structure(&ends) {
        _ if turns => (None, None),
        Ok(nodes) => (Some(nodes), None),
        Err(why) => (None, Some(why)),
    };
    let spread = nodes
        .as_deref()
        .is_some_and(|nodes| flow::nesting(nodes) > MAX_NESTING);
    let mut cx = Cx::new(program, cfg, options, stage, round, walk, spread);
    cx.declare_state(cfg, split);
    let (nodes, homes, mut parts) = cx.outline(nodes, starts.len());
    let read = &*read.get_or_insert_with(|| Read::of(program, cfg));
    let lowered = cx.lower_blocks(cfg, read, turns, &homes, &mut parts)?;
    let intersections = cx.wave.trace.placed(nodes.as_deref(), &starts);
    let clash = cx.clash();
    if !clash.is_empty() {
        return Ok(Pass::Again(clash));
    }
    cx.settle(&successors, &lowered, &homes, &parts)?;
    cx.hand_registers(&lowered, &successors)?;
    match nodes {
        Some(nodes) => {
            let mut blocks: Vec<Option<Block>> =
                lowered.into_iter().map(|l| Some(l.block)).collect();
            cx.flow(&nodes, &mut blocks, &mut parts, Place::default())?;
        }
        None if turns => {
            let waits: Vec<bool> = cfg.blocks.values().map(wave::waits).collect();
            let blocks = lowered.into_iter().map(|l| l.block).collect();
            cx.dispatch_waves(&ends, &waits, blocks)?;
        }
        None => {
            cx.note(match unstructured {
                Some(flow::Unstructured::Shape) => {
                    "a dispatch loop for a graph nested deeper than a module is given"
                }
                _ => "a dispatch loop for a graph that does not nest",
            });
            cx.dispatch(&ends, lowered.into_iter().map(|l| l.block).collect());
        }
    }
    if stage == naga::ShaderStage::Vertex && !cx.io.exports.contains_key(&POS0) {
        return Err(NotTranslated::NoPosition);
    }
    let region = cx.wave.trace.registers();
    if round.private
        && (cx.wave.wave_ops
            || wave::LANES_AS_THIS
                .iter()
                .any(|read| cx.notes.contains_key(read)))
    {
        return Err(NotTranslated::Pipeline(wave::NOT_PRIVATE));
    }
    cx.declare_atomics();
    cx.size_buffers();
    cx.bind_written();
    let body = cx.main_body();
    cx.entry_point(stage, body);
    Ok(cx.into_pass(intersections, region))
}

/// The stage a program is lowered as, or why it is not lowered.
fn stage_of(
    program: &Program,
    cfg: &Cfg,
    options: &Options,
) -> Result<naga::ShaderStage, NotTranslated> {
    let stage = match program.kind {
        ShaderKind::Pixel => naga::ShaderStage::Fragment,
        // A mesh program runs as a vertex program: its body once for a primitive and once for the
        // vertex at this corner of it, since a thread places one of each.
        ShaderKind::Vertex | ShaderKind::Mesh => naga::ShaderStage::Vertex,
        ShaderKind::Compute if program.launch.is_some_and(|launch| !launch.group_size) => {
            naga::ShaderStage::Compute
        }
        ShaderKind::Geometry => return Err(NotTranslated::Pipeline(GEOMETRY)),
        other => return Err(NotTranslated::Stage(format!("{other:?}").to_lowercase())),
    };
    if !options.arena
        && (cfg.blocks.values().flat_map(|b| &b.insts)).any(|(_, inst)| trace::tests_a_node(inst))
    {
        return Err(NotTranslated::Pipeline(RAY_TRACING));
    }
    Ok(stage)
}

/// How each block hands control on, by block number: the blocks it goes on to, and how.
fn block_ends(
    program: &Program,
    cfg: &Cfg,
    starts: &[u32],
) -> Result<(Vec<Vec<usize>>, Vec<End>), NotTranslated> {
    let place = |start: u32| starts.binary_search(&start).unwrap_or(0) as u32;
    let mut successors = Vec::with_capacity(starts.len());
    let mut ends = Vec::with_capacity(starts.len());
    for block in cfg.blocks.values() {
        let end = match block.terminator {
            Terminator::End => End::Return,
            Terminator::Jump(to) | Terminator::Fall(to) => End::Jump(place(to)),
            Terminator::Branch { taken, fallthrough } => End::Branch {
                then: place(taken),
                otherwise: place(fallthrough),
            },
            // A vertex program ends on a jump through a register only as half of a geometry
            // pair, where the jump is its return.
            Terminator::Indirect if program.kind == ShaderKind::Vertex => {
                return Err(NotTranslated::Pipeline(VERTEX_HALF));
            }
            Terminator::Indirect => {
                let pc = block.insts.last().map_or(block.start, |(pc, _)| *pc);
                return Err(NotTranslated::Indirect { pc });
            }
        };
        successors.push(match end {
            End::Jump(to) => vec![to as usize],
            End::Branch { then, otherwise } => vec![then as usize, otherwise as usize],
            End::Return => Vec::new(),
        });
        ends.push(end);
    }
    Ok((successors, ends))
}

/// The entry point's next argument, by name, type and binding.
fn argument(
    w: &mut Builder,
    arguments: &mut Vec<naga::FunctionArgument>,
    name: String,
    ty: Handle<naga::Type>,
    binding: naga::Binding,
) -> Handle<E> {
    let index = arguments.len() as u32;
    arguments.push(naga::FunctionArgument {
        name: Some(name),
        ty,
        binding: Some(binding),
    });
    w.emit(E::FunctionArgument(index))
}

/// A stage input or output at a location, interpolated unless `flat`.
fn location(location: u32, flat: bool) -> naga::Binding {
    naga::Binding::Location {
        location,
        interpolation: Some(match flat {
            true => naga::Interpolation::Flat,
            false => naga::Interpolation::Perspective,
        }),
        sampling: (!flat).then_some(naga::Sampling::Center),
        blend_src: None,
        per_primitive: false,
    }
}

/// `value` stored to a global where `w` stands.
fn store(w: &mut Builder, global: Handle<naga::GlobalVariable>, value: Handle<E>) {
    let pointer = w.emit(E::GlobalVariable(global));
    w.push(Statement::Store { pointer, value });
}

impl<'a> Cx<'a> {
    /// The context of one lowering, before anything is declared in its module.
    fn new(
        program: &'a Program,
        cfg: &Cfg,
        options: &'a Options,
        stage: naga::ShaderStage,
        round: Round<'a>,
        walk: Option<&trace::Cut>,
        spread: bool,
    ) -> Self {
        let fragment = stage == naga::ShaderStage::Fragment;
        let Round {
            told,
            eager,
            shared,
            private,
        } = round;
        Self {
            program,
            module: naga::Module::default(),
            b: Builder::new(),
            blk: BlockState {
                masked: round.turns() || masks_lanes(cfg),
                kills: match fragment {
                    true => kills(cfg),
                    false => BTreeSet::new(),
                },
                locals: HashMap::new(),
                spread,
                registers: HashMap::new(),
                index: 0,
                state: sym::entry(),
                used: BTreeMap::new(),
                defined: BTreeSet::new(),
                maybe: BTreeSet::new(),
                versions: HashMap::new(),
                permuted: HashMap::new(),
                rebuilt: Vec::new(),
                carry: None,
                half_mode: None,
                eager,
                code: None,
                data_start: (cfg.blocks.values().flat_map(|b| &b.insts))
                    .map(|(pc, _)| pc + 1)
                    .max()
                    .unwrap_or(0),
                reads_code: (cfg.blocks.values().flat_map(|b| &b.insts))
                    .any(|(_, inst)| inst.name() == "s_getpc_b64"),
                spills: spilled(walk.map_or(cfg, |walk| walk.whole)),
            },
            io: StageIo {
                fragment,
                vertex: program.kind == ShaderKind::Vertex,
                mesh: None,
                leftovers: mesh::Leftovers::default(),
                pair: None,
                half_slots: &options.half_slots,
                attributes: BTreeMap::new(),
                halves: BTreeMap::new(),
                frag_coord: None,
                front_face: None,
                barycentric: None,
                fetched: BTreeMap::new(),
                vertex_index: None,
                instance_index: None,
                exports: BTreeMap::new(),
                depth: None,
                user_data: None,
                // A mesh program's launch is its group's, which no compute path reads.
                launch: program
                    .launch
                    .filter(|_| program.kind == ShaderKind::Compute),
                ids: None,
                shared: None,
                shared_atomic: false,
            },
            res: ResourceBindings {
                buffers: BTreeMap::new(),
                textures: BTreeMap::new(),
                kinds: &options.image_kinds,
                samplers: BTreeMap::new(),
                storage: BTreeMap::new(),
                blocks: BTreeMap::new(),
                tables: BTreeMap::new(),
                targets: BTreeMap::new(),
                images_stored: StoredImages::new(),
                restated: StoredImages::new(),
                told,
                formats: &options.storage_formats,
                atomics: BTreeSet::new(),
                stored: BTreeSet::new(),
                resources: Vec::new(),
                sampled: BTreeSet::new(),
                loads_unstated: Vec::new(),
            },
            wave: WaveState {
                subgroups: stage == naga::ShaderStage::Compute || (fragment && options.wave),
                wave_ops: false,
                waved: HashMap::new(),
                chosen: HashMap::new(),
                lane: None,
                shared_wave: wave::Shared::of(shared),
                private_lanes: private,
                exact: options.arena
                    && !private
                    && shared.is_some_and(|(_, waves)| waves == 1)
                    && wave::tests_nodes(cfg),
                trace: trace::Trace::of((options.arena, options.query), cfg, walk),
                first_exact: BTreeSet::new(),
                wants_wave: false,
                first_entry: BTreeMap::new(),
            },
            notes: BTreeMap::new(),
        }
    }

    /// What is declared and planned in the module before its first block is lowered.
    fn declare_state(&mut self, cfg: &Cfg, split: Option<&geometry::Split>) {
        // What a wave kept whole is known by, whether or not its lanes ever meet.
        if self.wave.exact {
            self.wave_cells();
        }
        if (cfg.blocks.values().flat_map(|b| &b.insts)).any(|(_, inst)| writes_float_mode(inst)) {
            let flag = self.ty(TypeInner::Scalar(Scalar::BOOL));
            self.blk.half_mode = Some(self.private("halves_toward_zero".to_owned(), flag));
        }
        if self.program.kind == ShaderKind::Mesh {
            self.wave.shared_wave.plan(cfg);
            let word = self.ty(TypeInner::Scalar(Scalar::U32));
            let flag = self.ty(TypeInner::Scalar(Scalar::BOOL));
            self.io.mesh = Some(Mesh {
                thread: self.private("thread".to_owned(), word),
                group: self.private("group".to_owned(), word),
                prim: self.private("prim".to_owned(), word),
                prim_set: self.private("prim_set".to_owned(), flag),
                pos_set: self.private("pos_set".to_owned(), flag),
            });
        }
        self.plan_leftovers(cfg);
        if let Some(split) = split {
            self.io.pair = Some(self.pair_declare(split));
        }
        if self.io.launch.is_some() {
            let ty = vector(&mut self.module, VectorSize::Tri, Scalar::U32);
            self.io.ids = Some([
                self.private("thread".to_owned(), ty),
                self.private("group".to_owned(), ty),
            ]);
        }
    }

    /// `nodes` spread over functions where they nest too deep, each block's function, and parts.
    fn outline(
        &self,
        nodes: Option<Vec<Flow>>,
        blocks: usize,
    ) -> (Option<Vec<Flow>>, Vec<usize>, Vec<Part>) {
        // A nest deeper than whoever reads the module is sure to follow is spread over functions,
        // none of which nests that deep; each block is lowered in the function it lands in.
        let mut functions = 1;
        let nodes = match self.blk.spread {
            true => nodes.map(|nodes| flow::outlined(nodes, SPREAD_NESTING, 0, &mut functions)),
            false => nodes,
        };
        let mut homes = vec![0usize; blocks];
        flow::homes(nodes.as_deref().unwrap_or_default(), 0, &mut homes);
        let parts: Vec<Part> = (0..functions)
            .map(|_| (Builder::new(), HashMap::new()))
            .collect();
        (nodes, homes, parts)
    }

    /// Each block lowered in the function `homes` gives it, in the graph's order.
    fn lower_blocks(
        &mut self,
        cfg: &Cfg,
        read: &Read,
        turns: bool,
        homes: &[usize],
        parts: &mut [Part],
    ) -> Result<Vec<Lowering>, NotTranslated> {
        self.wave.first_exact.clone_from(&read.first_exact);
        self.wave.first_entry.clone_from(&read.first_entry);
        let mut lowered = Vec::with_capacity(cfg.blocks.len());
        self.take_turns(turns);
        for (index, (start, block)) in cfg.blocks.iter().enumerate() {
            let state = (read.states.get(start).cloned()).unwrap_or_else(sym::entry);
            // The first function is the one the lowering holds; another is swapped in for its
            // blocks.
            let part = parts.get_mut(homes[index]).filter(|_| homes[index] != 0);
            let Some(part) = part else {
                lowered.push(self.block(index as u32, block, state)?);
                continue;
            };
            std::mem::swap(&mut self.b, &mut part.0);
            std::mem::swap(&mut self.blk.locals, &mut part.1);
            let block = self.block(index as u32, block, state);
            std::mem::swap(&mut self.b, &mut part.0);
            std::mem::swap(&mut self.blk.locals, &mut part.1);
            lowered.push(block?);
        }
        Ok(lowered)
    }

    /// The images the next lowering has to read through the bindings they are stored through.
    fn clash(&self) -> StoredImages {
        // An image loaded as a texture that the program also stores to: its loads have to go
        // through the stored binding, which only another lowering can give them.
        (self.res.images_stored.iter())
            .filter(|(at, _)| {
                !self.res.told.contains_key(*at)
                    && self.res.textures.keys().any(|(read, ..)| read == *at)
            })
            .chain(&self.res.restated)
            .map(|(at, atomic)| (at.clone(), *atomic))
            .collect()
    }

    /// What the lowered blocks leave to settle once all of them are, and the loops they count.
    fn settle(
        &mut self,
        successors: &[Vec<usize>],
        lowered: &[Lowering],
        homes: &[usize],
        parts: &[Part],
    ) -> Done {
        self.wave.shared_wave.guarding = false;
        self.settle_swizzles(successors)?;
        for (block, n) in std::mem::take(&mut self.blk.rebuilt) {
            if read_after(lowered, successors, block as usize, Reg::V(n)) {
                self.note(REBUILT);
            }
        }
        let not_shown = {
            let functions: Vec<&naga::Function> = std::iter::once(&self.b.fun)
                .chain(parts.iter().skip(1).map(|part| &part.0.fun))
                .collect();
            let blocks: Vec<(usize, &Block)> = (homes.iter().zip(lowered))
                .map(|(&home, lowering)| (home, &lowering.block))
                .collect();
            ends::not_shown_to_end(&self.module, &functions, &blocks, successors)
        };
        for (name, loops) in [LOOP_OTHER_LANES, LOOP_UNCHANGING]
            .into_iter()
            .zip(not_shown)
        {
            // The lane mask of a wave kept whole holds no lane the module does not run: a store
            // to it keeps the lanes the group has a thread for, and each thread takes its own bit
            // out where the program does.
            if loops > 0 && !(self.wave.exact && name == LOOP_OTHER_LANES) {
                *self.notes.entry(name).or_default() += loops;
            }
        }
        Ok(())
    }

    /// The registers the entry reads before any write given their values, and a mesh run's start.
    fn hand_registers(&mut self, lowered: &[Lowering], successors: &[Vec<usize>]) -> Done {
        let (handed, live) = register_flow(lowered, successors);
        // Nothing in the entry block is written yet, so the stores land before every block's
        // statements.
        self.blk.used.clear();
        self.blk.defined.clear();
        self.live_ins(&live, &handed)?;
        self.mesh_entry();
        Ok(())
    }

    /// The buffers and the shared memory the program updates in one step, as atomic dwords.
    fn declare_atomics(&mut self) {
        // What the program updates in one step holds atomic dwords, which its other reads and
        // stores go through too.
        if !self.res.atomics.is_empty() || self.io.shared_atomic {
            let atomic = insert(&mut self.module, TypeInner::Atomic(Scalar::U32));
            let words = insert(
                &mut self.module,
                TypeInner::Array {
                    base: atomic,
                    size: naga::ArraySize::Dynamic,
                    stride: 4,
                },
            );
            for &global in &self.res.atomics {
                self.module.global_variables[global].ty = words;
            }
            if let (true, Some(global)) = (self.io.shared_atomic, self.io.shared) {
                let dwords = (self.program.launch).map_or(0, |launch| launch.shared_dwords);
                let ty = insert(
                    &mut self.module,
                    TypeInner::Array {
                        base: atomic,
                        size: naga::ArraySize::Constant(
                            NonZeroU32::new(dwords).unwrap_or(NonZeroU32::MIN),
                        ),
                        stride: 4,
                    },
                );
                self.module.global_variables[global].ty = ty;
            }
        }
    }

    /// A constant buffer is declared as long as the furthest row any read of it reaches.
    fn size_buffers(&mut self) {
        for (at, &(global, rows)) in &self.res.buffers {
            let base = vector(&mut self.module, VectorSize::Quad, Scalar::U32);
            let ty = insert(
                &mut self.module,
                TypeInner::Array {
                    base,
                    size: naga::ArraySize::Constant(
                        NonZeroU32::new(rows).unwrap_or(NonZeroU32::MIN),
                    ),
                    stride: 16,
                },
            );
            self.module.global_variables[global].ty = ty;
            for resource in &mut self.res.resources {
                if resource.at.as_ref() == Some(at)
                    && matches!(resource.kind, ResourceKind::ConstantBuffer { .. })
                {
                    resource.kind = ResourceKind::ConstantBuffer { rows };
                }
            }
        }
    }

    /// A buffer the program stores to is bound to be written.
    fn bind_written(&mut self) {
        for &global in &self.res.stored {
            let variable = &mut self.module.global_variables[global];
            variable.space = naga::AddressSpace::Storage {
                access: naga::StorageAccess::LOAD | naga::StorageAccess::STORE,
            };
            let place = variable
                .binding
                .as_ref()
                .map(|binding| binding.binding as usize);
            if let Some(resource) = place.and_then(|place| self.res.resources.get_mut(place)) {
                resource.written = true;
            }
        }
    }

    /// The function the blocks were lowered into, added to the module as `main_body`.
    fn main_body(&mut self) -> Handle<naga::Function> {
        let mut function = std::mem::take(&mut self.b).finish();
        function.name = Some("main_body".into());
        self.module.functions.append(function, Span::UNDEFINED)
    }

    /// The entry point: the stage's inputs into the private variables, the body, then the exports out of theirs.
    fn entry_point(&mut self, stage: naga::ShaderStage, body: Handle<naga::Function>) {
        let vec4 = vector(&mut self.module, VectorSize::Quad, Scalar::F32);
        let mut w = Builder::new();
        let mut arguments = Vec::new();
        self.entry_inputs(&mut w, &mut arguments, vec4);
        self.entry_body(&mut w, &mut arguments, body, vec4);
        let result = self.entry_outputs(&mut w, vec4);
        let mut function = w.finish();
        function.name = Some("main".into());
        function.arguments = arguments;
        function.result = result;
        self.module.entry_points.push(naga::EntryPoint {
            name: "main".into(),
            stage,
            early_depth_test: None,
            workgroup_size: (self.program.launch)
                .filter(|_| stage == naga::ShaderStage::Compute)
                .map_or([0; 3], |launch| launch.threads.map(|n| n.max(1))),
            workgroup_size_overrides: None,
            function,
            mesh_info: None,
            task_payload: None,
            incoming_ray_payload: None,
        });
    }

    /// The stage's inputs, each an argument of the entry point stored into its private variable.
    fn entry_inputs(
        &mut self,
        w: &mut Builder,
        arguments: &mut Vec<naga::FunctionArgument>,
        vec4: Handle<naga::Type>,
    ) {
        for (&slot, &(global, interpolated)) in &self.io.attributes {
            let binding = location(u32::from(slot), !interpolated);
            let value = argument(w, arguments, format!("attr{slot}"), vec4, binding);
            store(w, global, value);
        }
        for (&(slot, high), &global) in &self.io.halves {
            let at = u32::from(slot) + if high { HIGH_HALVES } else { 0 };
            let half = if high { "high" } else { "low" };
            let value = argument(
                w,
                arguments,
                format!("attr{slot}_{half}"),
                vec4,
                location(at, false),
            );
            store(w, global, value);
        }
        if let Some(global) = self.io.frag_coord {
            let binding = naga::Binding::BuiltIn(naga::BuiltIn::Position { invariant: false });
            let value = argument(w, arguments, "frag_coord".to_owned(), vec4, binding);
            store(w, global, value);
        }
        if let Some(global) = self.io.barycentric {
            let ty = vector(&mut self.module, VectorSize::Tri, Scalar::F32);
            let binding = naga::Binding::BuiltIn(naga::BuiltIn::Barycentric { perspective: true });
            let value = argument(w, arguments, "barycentric".to_owned(), ty, binding);
            store(w, global, value);
        }
        if let Some(global) = self.io.front_face {
            let ty = insert(&mut self.module, TypeInner::Scalar(Scalar::BOOL));
            let binding = naga::Binding::BuiltIn(naga::BuiltIn::FrontFacing);
            let value = argument(w, arguments, "front_facing".to_owned(), ty, binding);
            store(w, global, value);
        }
        for (&register, &(global, scalar)) in &self.io.fetched {
            let ty = vector(&mut self.module, VectorSize::Quad, scalar);
            let binding = naga::Binding::Location {
                location: register,
                interpolation: None,
                sampling: None,
                blend_src: None,
                per_primitive: false,
            };
            let value = argument(w, arguments, format!("in{register}"), ty, binding);
            store(w, global, value);
        }
        for (global, name, built_in) in [
            (
                self.io.vertex_index,
                "vertex_index",
                naga::BuiltIn::VertexIndex,
            ),
            (
                self.io.instance_index,
                "instance_index",
                naga::BuiltIn::InstanceIndex,
            ),
        ] {
            let Some(global) = global else { continue };
            let ty = insert(&mut self.module, TypeInner::Scalar(Scalar::U32));
            let binding = naga::Binding::BuiltIn(built_in);
            let value = argument(w, arguments, name.to_owned(), ty, binding);
            store(w, global, value);
        }
        if let Some([thread, group]) = self.io.ids {
            let ty = vector(&mut self.module, VectorSize::Tri, Scalar::U32);
            for (global, name, built_in) in [
                (thread, "thread", naga::BuiltIn::LocalInvocationId),
                (group, "group", naga::BuiltIn::WorkGroupId),
            ] {
                let binding = naga::Binding::BuiltIn(built_in);
                let value = argument(w, arguments, name.to_owned(), ty, binding);
                store(w, global, value);
            }
        }
        if let Some(global) = self.wave.lane {
            let ty = insert(&mut self.module, TypeInner::Scalar(Scalar::U32));
            let value = match self.io.fragment {
                true => {
                    let binding = naga::Binding::BuiltIn(naga::BuiltIn::SubgroupInvocationId);
                    argument(w, arguments, "lane".to_owned(), ty, binding)
                }
                // Every thread of a compute subgroup runs here, so the ones before this one number
                // it; the stage's own number is refused for a group of more than one axis.
                false => {
                    let one = w.u32(1);
                    let result = w.result(E::SubgroupOperationResult { ty });
                    w.push(Statement::SubgroupCollectiveOperation {
                        op: naga::SubgroupOperation::Add,
                        collective_op: naga::CollectiveOperation::ExclusiveScan,
                        argument: one,
                        result,
                    });
                    result
                }
            };
            store(w, global, value);
        }
    }

    /// The entry point's runs of the body: once, as a geometry pair's, or as a mesh thread's.
    fn entry_body(
        &mut self,
        w: &mut Builder,
        arguments: &mut Vec<naga::FunctionArgument>,
        body: Handle<naga::Function>,
        vec4: Handle<naga::Type>,
    ) {
        let call = || Statement::Call {
            function: body,
            arguments: Vec::new(),
            result: None,
        };
        // A mesh thread that reads other threads' values: the body is run for each of them first.
        let (mesh, shared_wave) = (self.io.mesh, &self.wave.shared_wave);
        let others = |w: &mut Builder, thread: Handle<E>| {
            let (Some(mesh), Some((run, none))) = (mesh, shared_wave.swizzle_run()) else {
                return;
            };
            for (which, pattern) in shared_wave.swizzle_runs() {
                let from = wave::swizzled(w, thread, pattern);
                store(w, mesh.thread, from);
                let which = w.u32(which);
                store(w, run, which);
                w.push(call());
            }
            let none = w.u32(none);
            store(w, run, none);
        };
        match mesh {
            None => match &self.io.pair {
                Some(pair) => {
                    let mut input = |w: &mut Builder, name, ty, binding| {
                        argument(w, arguments, name, ty, binding)
                    };
                    pair.entry(&mut self.module, w, &mut input, body, &self.io.exports);
                }
                None => w.push(call()),
            },
            // Instance `g` is group `g`; its vertices come three to a primitive, in the order of
            // the threads that place them.
            Some(mesh) => {
                let word = insert(&mut self.module, TypeInner::Scalar(Scalar::U32));
                let binding = naga::Binding::BuiltIn(naga::BuiltIn::VertexIndex);
                let vertex = argument(w, arguments, "vertex_index".to_owned(), word, binding);
                let binding = naga::Binding::BuiltIn(naga::BuiltIn::InstanceIndex);
                let instance = argument(w, arguments, "instance_index".to_owned(), word, binding);
                store(w, mesh.group, instance);
                mesh::fill(w, &mut self.module, &self.io.leftovers, mesh.thread, call());
                let three = w.u32(3);
                let (primitive, corner) = (
                    w.bin(Bo::Divide, vertex, three),
                    w.bin(Bo::Modulo, vertex, three),
                );
                let no = w.emit(E::Literal(Literal::Bool(false)));
                others(w, primitive);
                store(w, mesh.thread, primitive);
                store(w, mesh.prim_set, no);
                w.push(call());
                // The primitive's dword holds its three vertex numbers ten bits apart and a cull
                // bit on top.
                let pointer = w.emit(E::GlobalVariable(mesh.prim));
                let prim = w.load(pointer);
                let pointer = w.emit(E::GlobalVariable(mesh.prim_set));
                let made = w.load(pointer);
                let (ten, nine_bits, top) = (w.u32(10), w.u32(0x1FF), w.u32(31));
                let by = w.bin(Bo::Multiply, corner, ten);
                let shifted = w.bin(Bo::ShiftRight, prim, by);
                let index = w.bin(Bo::And, shifted, nine_bits);
                let sign = w.bin(Bo::ShiftRight, prim, top);
                let culled = w.ne0(sign);
                others(w, index);
                store(w, mesh.thread, index);
                store(w, mesh.pos_set, no);
                w.push(call());
                // A primitive no thread made, a culled one, or a corner no thread placed: the same
                // point outside the clip volume, so the triangle has no area.
                let pointer = w.emit(E::GlobalVariable(mesh.pos_set));
                let placed = w.load(pointer);
                let (unmade, unplaced) = (w.lnot(made), w.lnot(placed));
                let gone = w.bin(Bo::LogicalOr, unmade, culled);
                let gone = w.bin(Bo::LogicalOr, gone, unplaced);
                if let Some(&position) = self.io.exports.get(&POS0) {
                    let (two, one) = (w.f32(2.0), w.f32(1.0));
                    let outside = w.emit(E::Compose {
                        ty: vec4,
                        components: vec![two, two, two, one],
                    });
                    w.open();
                    store(w, position, outside);
                    let accept = w.close();
                    w.push(Statement::If {
                        condition: gone,
                        accept,
                        reject: Block::new(),
                    });
                }
            }
        }
    }

    /// The exports out of their private variables, as the entry point's result.
    fn entry_outputs(
        &mut self,
        w: &mut Builder,
        vec4: Handle<naga::Type>,
    ) -> Option<naga::FunctionResult> {
        let mut members = Vec::new();
        let mut components = Vec::new();
        let mut offset = 0u32;
        for (&target, &global) in &self.io.exports {
            if target == POS1 && !self.io.fragment {
                // Four clip distances: a component the program did not write is zero, which
                // clips nothing.
                let pointer = w.emit(E::GlobalVariable(global));
                let whole = w.load(pointer);
                let scalar = insert(&mut self.module, TypeInner::Scalar(Scalar::F32));
                let ty = insert(
                    &mut self.module,
                    TypeInner::Array {
                        base: scalar,
                        size: naga::ArraySize::Constant(
                            NonZeroU32::new(4).unwrap_or(NonZeroU32::MIN),
                        ),
                        stride: 4,
                    },
                );
                members.push(naga::StructMember {
                    name: Some("clip_distances".to_owned()),
                    ty,
                    binding: Some(naga::Binding::BuiltIn(naga::BuiltIn::ClipDistance)),
                    offset,
                });
                offset += 16;
                let parts = (0..4).map(|c| w.index(whole, c)).collect();
                components.push(w.emit(E::Compose {
                    ty,
                    components: parts,
                }));
                continue;
            }
            let (name, binding) = match target {
                POS0 => (
                    "position".to_owned(),
                    naga::Binding::BuiltIn(naga::BuiltIn::Position { invariant: false }),
                ),
                _ if self.io.fragment => (
                    format!("mrt{target}"),
                    naga::Binding::Location {
                        location: u32::from(target),
                        interpolation: None,
                        sampling: None,
                        blend_src: None,
                        per_primitive: false,
                    },
                ),
                _ => (
                    format!("param{}", target - PARAM0),
                    location(u32::from(target - PARAM0), false),
                ),
            };
            let pointer = w.emit(E::GlobalVariable(global));
            let whole = w.load(pointer);
            let slot = target.wrapping_sub(PARAM0);
            if self.io.fragment || target < PARAM0 || !self.io.half_slots.contains(&slot) {
                members.push(naga::StructMember {
                    name: Some(name),
                    ty: vec4,
                    binding: Some(binding),
                    offset,
                });
                offset += 16;
                components.push(whole);
                continue;
            }
            // Each component holds two 16-bit floats, which the rasterizer has to interpolate
            // apart.
            let mut sides = [Vec::with_capacity(4), Vec::with_capacity(4)];
            for c in 0..4 {
                let part = w.index(whole, c);
                let bits = w.bits(part);
                let sixteen = w.u32(16);
                let high = w.bin(Bo::ShiftRight, bits, sixteen);
                for (half, parts) in [bits, high].into_iter().zip(sides.iter_mut()) {
                    let wide = w.float_of_half(half);
                    parts.push(w.float(wide));
                }
            }
            for (side, parts) in sides.into_iter().enumerate() {
                let (half, base) = [("low", 0), ("high", HIGH_HALVES)][side];
                members.push(naga::StructMember {
                    name: Some(format!("{name}_{half}")),
                    ty: vec4,
                    binding: Some(location(base + u32::from(slot), false)),
                    offset,
                });
                offset += 16;
                components.push(w.emit(E::Compose {
                    ty: vec4,
                    components: parts,
                }));
            }
        }
        if let Some(global) = self.io.depth {
            let ty = insert(&mut self.module, TypeInner::Scalar(Scalar::F32));
            members.push(naga::StructMember {
                name: Some("depth".to_owned()),
                ty,
                binding: Some(naga::Binding::BuiltIn(naga::BuiltIn::FragDepth)),
                offset,
            });
            offset += 4;
            let pointer = w.emit(E::GlobalVariable(global));
            components.push(w.load(pointer));
        }
        if members.is_empty() {
            w.push(Statement::Return { value: None });
            None
        } else {
            let ty = self.module.types.insert(
                naga::Type {
                    name: Some("Output".into()),
                    inner: TypeInner::Struct {
                        members,
                        span: offset.next_multiple_of(16),
                    },
                },
                Span::UNDEFINED,
            );
            let value = w.emit(E::Compose { ty, components });
            w.push(Statement::Return { value: Some(value) });
            Some(naga::FunctionResult { ty, binding: None })
        }
    }

    /// What this lowering came to, once its entry point is written.
    fn into_pass(self, intersections: Vec<Intersection>, region: Option<Registers>) -> Pass {
        let Cx {
            module,
            mut notes,
            io,
            res,
            wave,
            ..
        } = self;
        let assumed = (res.loads_unstated.iter())
            .filter(|at| !res.sampled.contains(at))
            .count();
        if assumed > 0 {
            *notes.entry(LOADED_AS_FLOATS).or_default() += assumed as u32;
        }
        let lowered = Lowered {
            module,
            resources: res.resources,
            approximations: notes,
            half_slots: io.halves.keys().map(|(slot, _)| *slot).collect(),
            subgroups: wave.wave_ops || wave.lane.is_some(),
            intersections,
            region,
        };
        Pass::Done(Box::new(lowered), wave.wants_wave)
    }
}
