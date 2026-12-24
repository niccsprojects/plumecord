use std::collections::HashMap;

use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory, Mnemonic, OpAccess,
    OpKind, Register,
};

use super::binary::{Binary, hashed, immediate_kind, slot_of};

const GRAM: usize = 4;
const TABLE_CAP: usize = 4_000_000;
const STACK_ARGS: i64 = 24;
const FIRST_STACK_ARG: i64 = 0x28;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub ip: u64,
    pub key: u64,
    pub offset: Option<i64>,
    pub number: Option<u64>,
    pub call: Option<u64>,
    pub text: Option<String>,
    pub mnemonic: Mnemonic,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    pub registers: [bool; 4],
    pub floats: [bool; 4],
    pub stack: usize,
}

impl Arguments {
    #[must_use]
    pub fn describe(&self) -> String {
        const NAMES: [&str; 4] = ["first", "second", "third", "fourth"];
        let mut out = (0..4)
            .filter(|&at| self.registers[at] || self.floats[at])
            .map(|at| {
                if self.floats[at] {
                    format!("{} (float)", NAMES[at])
                } else {
                    NAMES[at].to_owned()
                }
            })
            .collect::<Vec<_>>();
        if self.stack > 0 {
            out.push(format!("{} on the stack", self.stack));
        }
        if out.is_empty() {
            "none".to_owned()
        } else {
            out.join(", ")
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Body {
    pub start: u64,
    pub size: u64,
    pub steps: Vec<Step>,
    pub arguments: Arguments,
}

#[derive(Default)]
struct Frame {
    depth: i64,
    probe: Option<i64>,
    base: Option<i64>,
    settled: bool,
}

impl Frame {
    fn observe(&mut self, instruction: &Instruction) {
        if self.settled {
            return;
        }
        let register = instruction.op0_register();
        match instruction.mnemonic() {
            Mnemonic::Push => self.depth += 8,
            Mnemonic::Mov
                if register == Register::EAX && immediate_kind(instruction.op1_kind()) =>
            {
                self.probe = Some(instruction.immediate(1).cast_signed());
            }
            Mnemonic::Sub if register == Register::RSP => {
                if immediate_kind(instruction.op1_kind()) {
                    self.depth += instruction.immediate(1).cast_signed();
                } else {
                    self.depth += self.probe.take().unwrap_or(0);
                }
            }
            Mnemonic::Lea
                if register == Register::RBP && instruction.memory_base() == Register::RSP =>
            {
                self.base = Some(instruction.memory_displacement64().cast_signed() - self.depth);
            }
            Mnemonic::Mov
                if register == Register::RBP && instruction.op1_register() == Register::RSP =>
            {
                self.base = Some(-self.depth);
            }
            Mnemonic::Ret => self.settled = true,
            _ => {
                self.settled |= matches!(
                    instruction.flow_control(),
                    FlowControl::ConditionalBranch | FlowControl::UnconditionalBranch
                ) || instruction.flow_control() == FlowControl::Call
                    && self.probe.is_none();
            }
        }
    }

    const fn probing(&self) -> bool {
        !self.settled && self.probe.is_some()
    }

    const fn holds(&self, register: Register) -> bool {
        matches!(register, Register::RSP)
            || matches!(register, Register::RBP) && self.base.is_some()
    }

    fn entry_offset(&self, base: Register, displacement: i64) -> Option<i64> {
        match base {
            Register::RSP => Some(displacement - self.depth),
            Register::RBP => self.base.map(|base| base + displacement),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Reads {
    arguments: Arguments,
    written: [bool; 4],
    closed: bool,
    stored: Vec<i64>,
}

impl Reads {
    fn observe(
        &mut self,
        instruction: &Instruction,
        frame: &Frame,
        factory: &mut InstructionInfoFactory,
    ) {
        let info = factory.info(instruction);
        for memory in info.used_memory() {
            if memory.index() != Register::None {
                continue;
            }
            let Some(at) = frame.entry_offset(memory.base(), memory.displacement().cast_signed())
            else {
                continue;
            };
            let word = (at - FIRST_STACK_ARG).div_euclid(8);
            if !(0..STACK_ARGS).contains(&word) {
                continue;
            }
            match memory.access() {
                OpAccess::Read | OpAccess::CondRead | OpAccess::ReadWrite
                    if !self.stored.contains(&word) =>
                {
                    let words = usize::try_from(word).unwrap_or(0) + 1;
                    self.arguments.stack = self.arguments.stack.max(words);
                }
                OpAccess::Write | OpAccess::CondWrite => self.stored.push(word),
                _ => {}
            }
        }
        if self.closed {
            return;
        }
        if clears(instruction) {
            if let Some(slot) = slot_of(instruction.op0_register()) {
                self.written[slot] = true;
            }
            return;
        }
        for used in info.used_registers() {
            let Some(slot) = slot_of(used.register()) else {
                continue;
            };
            match used.access() {
                OpAccess::Read
                | OpAccess::CondRead
                | OpAccess::ReadWrite
                | OpAccess::ReadCondWrite
                    if !self.written[slot] =>
                {
                    if used.register().is_vector_register() {
                        self.arguments.floats[slot] = true;
                    } else {
                        self.arguments.registers[slot] = true;
                    }
                }
                OpAccess::Write | OpAccess::CondWrite => self.written[slot] = true,
                _ => {}
            }
        }
        self.closed = matches!(
            instruction.flow_control(),
            FlowControl::Call | FlowControl::IndirectCall | FlowControl::Return
        ) && !frame.probing();
    }
}

fn clears(instruction: &Instruction) -> bool {
    matches!(
        instruction.mnemonic(),
        Mnemonic::Xor | Mnemonic::Xorps | Mnemonic::Pxor | Mnemonic::Xorpd
    ) && instruction.op0_kind() == OpKind::Register
        && instruction.op1_kind() == OpKind::Register
        && instruction.op0_register() == instruction.op1_register()
}

const fn moves(mnemonic: Mnemonic) -> bool {
    matches!(
        mnemonic,
        Mnemonic::Mov
            | Mnemonic::Movaps
            | Mnemonic::Movups
            | Mnemonic::Movapd
            | Mnemonic::Movupd
            | Mnemonic::Movdqa
            | Mnemonic::Movdqu
            | Mnemonic::Movq
            | Mnemonic::Movd
            | Mnemonic::Movss
            | Mnemonic::Movsd
    )
}

const fn family(mnemonic: Mnemonic) -> Mnemonic {
    match mnemonic {
        Mnemonic::Movups
        | Mnemonic::Movapd
        | Mnemonic::Movupd
        | Mnemonic::Movdqa
        | Mnemonic::Movdqu => Mnemonic::Movaps,
        Mnemonic::Test => Mnemonic::Cmp,
        Mnemonic::Pxor | Mnemonic::Xorpd => Mnemonic::Xorps,
        other => other,
    }
}

const fn sized(value: u64) -> bool {
    value >= 0x80 && value <= 0xffff
}

fn step(
    binary: &Binary,
    instruction: &Instruction,
    frame: &Frame,
    own: (u64, u64),
) -> Option<Step> {
    let mnemonic = instruction.mnemonic();
    if matches!(
        mnemonic,
        Mnemonic::Nop | Mnemonic::Push | Mnemonic::Pop | Mnemonic::Int3 | Mnemonic::Ud2
    ) || matches!(
        instruction.flow_control(),
        FlowControl::UnconditionalBranch
            | FlowControl::ConditionalBranch
            | FlowControl::IndirectBranch
            | FlowControl::Return
    ) && !leaves(instruction, own)
        || clears(instruction)
    {
        return None;
    }
    let memory =
        (0..instruction.op_count()).any(|operand| instruction.op_kind(operand) == OpKind::Memory);
    let base = instruction.memory_base();
    let framed = memory && frame.holds(base);
    let immediate = (0..instruction.op_count())
        .find(|&operand| any_immediate(instruction.op_kind(operand)))
        .map(|operand| instruction.immediate(operand));
    if moves(mnemonic) && immediate.is_none() && (framed || !memory)
        || mnemonic == Mnemonic::Lea && framed
        || instruction.op0_kind() == OpKind::Register
            && matches!(instruction.op0_register(), Register::RSP | Register::RBP)
    {
        return None;
    }
    let mut raw = vec![family(mnemonic) as u16, u16::from(memory)];
    let mut out = Step {
        ip: instruction.ip(),
        key: 0,
        offset: None,
        number: None,
        call: None,
        text: None,
        mnemonic,
    };
    if leaves(instruction, own) {
        out.call = Some(instruction.near_branch_target());
        out.mnemonic = Mnemonic::Call;
        out.key = hashed(b'K', b"call");
        return Some(out);
    }
    if memory {
        raw.push(instruction.memory_size() as u16);
        raw.push(u16::from(framed));
        if instruction.is_ip_rel_memory_operand() {
            out.text = binary.text_near(instruction.ip_rel_memory_address());
            raw.push(1);
        } else if !framed {
            raw.push(2);
            raw.push(u16::from(instruction.memory_index() != Register::None));
            out.offset = Some(instruction.memory_displacement64().cast_signed());
        }
    }
    let mut constant = None;
    if let Some(value) = immediate {
        if binary.holds(value) || sized(value) {
            out.number = (!binary.holds(value)).then_some(value);
            raw.push(3);
        } else {
            constant = Some(value);
            out.number = Some(value);
        }
    }
    let mut bytes = raw
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect::<Vec<_>>();
    if let Some(value) = constant {
        bytes.extend(value.to_le_bytes());
    }
    if let Some(text) = &out.text {
        bytes.extend(text.as_bytes());
    }
    out.key = hashed(b'K', &bytes);
    Some(out)
}

fn any_immediate(kind: OpKind) -> bool {
    immediate_kind(kind) || kind == OpKind::Immediate8
}

fn leaves(instruction: &Instruction, own: (u64, u64)) -> bool {
    instruction.op0_kind() == OpKind::NearBranch64
        && match instruction.flow_control() {
            FlowControl::Call => true,
            FlowControl::UnconditionalBranch => {
                !(own.0..own.1).contains(&instruction.near_branch_target())
            }
            _ => false,
        }
}

impl Body {
    #[must_use]
    pub fn read(binary: &Binary, at: u64) -> Option<Self> {
        let ranges = binary.ranges_at(at);
        let (start, _) = *ranges.first()?;
        let own = (
            ranges.iter().map(|range| range.0).min()?,
            ranges.iter().map(|range| range.1).max()?,
        );
        let mut frame = Frame::default();
        let mut reads = Reads::default();
        let mut factory = InstructionInfoFactory::new();
        let mut instruction = Instruction::default();
        let mut steps = Vec::new();
        for (index, &(from, to)) in ranges.iter().enumerate() {
            let code = binary.read(from, usize::try_from(to - from).ok()?)?;
            let mut decoder = Decoder::with_ip(64, code, from, DecoderOptions::NONE);
            while decoder.can_decode() {
                decoder.decode_out(&mut instruction);
                if instruction.is_invalid() {
                    break;
                }
                if index == 0 {
                    frame.observe(&instruction);
                }
                reads.closed |= index > 0;
                reads.observe(&instruction, &frame, &mut factory);
                steps.extend(step(binary, &instruction, &frame, own));
            }
        }
        Some(Self {
            start,
            size: ranges.iter().map(|range| range.1 - range.0).sum(),
            steps,
            arguments: reads.arguments,
        })
    }

    #[must_use]
    pub fn calls(&self, target: u64) -> bool {
        self.steps.iter().any(|step| step.call == Some(target))
    }
}

fn unique<'a, K: std::hash::Hash + Eq + 'a>(
    keys: impl Iterator<Item = K>,
) -> HashMap<K, Option<usize>> {
    let mut seen = HashMap::new();
    for (at, key) in keys.enumerate() {
        seen.entry(key)
            .and_modify(|known| *known = None)
            .or_insert(Some(at));
    }
    seen
}

fn rising(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut tails = Vec::<usize>::new();
    let mut before = vec![None; pairs.len()];
    for (at, &(_, right)) in pairs.iter().enumerate() {
        let place = tails.partition_point(|&tail| pairs[tail].1 < right);
        before[at] = place.checked_sub(1).map(|place| tails[place]);
        if place == tails.len() {
            tails.push(at);
        } else {
            tails[place] = at;
        }
    }
    let mut chain = Vec::new();
    let mut at = tails.last().copied();
    while let Some(index) = at {
        chain.push(pairs[index]);
        at = before[index];
    }
    chain.reverse();
    chain
}

fn anchors(old: &[u64], new: &[u64], width: usize) -> Vec<(usize, usize)> {
    if old.len() < width || new.len() < width {
        return Vec::new();
    }
    let right = unique(new.windows(width));
    let mut pairs = unique(old.windows(width))
        .into_iter()
        .filter_map(|(key, at)| Some((at?, (*right.get(key)?)?)))
        .collect::<Vec<_>>();
    pairs.sort_unstable();
    rising(&pairs)
}

fn table(old: &[u64], new: &[u64], at: (usize, usize), out: &mut Vec<(usize, usize)>) {
    let width = new.len() + 1;
    let mut lengths = vec![0_u16; (old.len() + 1) * width];
    for left in (0..old.len()).rev() {
        for right in (0..new.len()).rev() {
            lengths[left * width + right] = if old[left] == new[right] {
                lengths[(left + 1) * width + right + 1].saturating_add(1)
            } else {
                lengths[(left + 1) * width + right].max(lengths[left * width + right + 1])
            };
        }
    }
    let (mut left, mut right) = (0, 0);
    while left < old.len() && right < new.len() {
        if old[left] == new[right] {
            out.push((at.0 + left, at.1 + right));
            left += 1;
            right += 1;
        } else if lengths[(left + 1) * width + right] >= lengths[left * width + right + 1] {
            left += 1;
        } else {
            right += 1;
        }
    }
}

fn align_in(old: &[u64], new: &[u64], at: (usize, usize), out: &mut Vec<(usize, usize)>) {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    out.extend((0..head).map(|index| (at.0 + index, at.1 + index)));
    let (old, new) = (&old[head..], &new[head..]);
    let at = (at.0 + head, at.1 + head);
    let tail = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (inner_old, inner_new) = (&old[..old.len() - tail], &new[..new.len() - tail]);
    if !inner_old.is_empty() && !inner_new.is_empty() {
        let mut found = anchors(inner_old, inner_new, GRAM);
        if found.is_empty() {
            found = anchors(inner_old, inner_new, 1);
        }
        if found.is_empty() {
            if inner_old.len() * inner_new.len() <= TABLE_CAP {
                table(inner_old, inner_new, at, out);
            }
        } else {
            let mut from = (0, 0);
            for (left, right) in found {
                if left < from.0 || right < from.1 {
                    continue;
                }
                align_in(
                    &inner_old[from.0..left],
                    &inner_new[from.1..right],
                    (at.0 + from.0, at.1 + from.1),
                    out,
                );
                out.push((at.0 + left, at.1 + right));
                from = (left + 1, right + 1);
            }
            align_in(
                &inner_old[from.0..],
                &inner_new[from.1..],
                (at.0 + from.0, at.1 + from.1),
                out,
            );
        }
    }
    out.extend((0..tail).map(|index| {
        (
            at.0 + old.len() - tail + index,
            at.1 + new.len() - tail + index,
        )
    }));
}

#[must_use]
pub fn align(old: &[Step], new: &[Step]) -> Vec<(usize, usize)> {
    let keys = |steps: &[Step]| steps.iter().map(|step| step.key).collect::<Vec<_>>();
    let mut out = Vec::new();
    align_in(&keys(old), &keys(new), (0, 0), &mut out);
    out
}

#[must_use]
pub fn likeness(pairs: usize, old: usize, new: usize) -> f64 {
    let count = |value: usize| f64::from(u32::try_from(value).unwrap_or(u32::MAX));
    if old + new == 0 {
        1.0
    } else {
        2.0 * count(pairs) / count(old + new)
    }
}
