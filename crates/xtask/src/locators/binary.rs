use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::resume_unwind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use iced_x86::{
    Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory, OpAccess, OpKind,
    Register,
};
use memchr::memmem;

const EXECUTABLE: u32 = 0x2000_0000;
const CHAINED: u8 = 4;
const POSTING_CAP: usize = 256;
const TEXT_CAP: usize = 64;
const LEADING: usize = 12;
const THREADS: usize = 8;
const ARITY_STEPS: usize = 64;
const PATTERN_STEPS: usize = 48;
const ARG_SLOTS: [[Register; 2]; 4] = [
    [Register::RCX, Register::ZMM0],
    [Register::RDX, Register::ZMM1],
    [Register::R8, Register::ZMM2],
    [Register::R9, Register::ZMM3],
];

#[derive(Clone, Copy)]
struct Section {
    va: u64,
    end: u64,
    raw: usize,
    exec: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Func {
    pub start: u64,
    pub size: u64,
}

#[derive(Default)]
pub struct Csr {
    offsets: Vec<usize>,
    items: Vec<u32>,
}

impl Csr {
    fn from_lists(lists: &[Vec<u32>]) -> Self {
        let mut offsets = Vec::with_capacity(lists.len() + 1);
        let mut items = Vec::with_capacity(lists.iter().map(Vec::len).sum());
        offsets.push(0);
        for list in lists {
            items.extend_from_slice(list);
            offsets.push(items.len());
        }
        Self { offsets, items }
    }

    #[must_use]
    pub fn get(&self, at: u32) -> &[u32] {
        let at = at as usize;
        self.offsets
            .get(at..=at + 1)
            .map_or(&[], |range| &self.items[range[0]..range[1]])
    }
}

#[derive(Default, Clone)]
pub struct Posting {
    pub count: u32,
    pub funcs: Vec<u32>,
}

impl Posting {
    fn add(&mut self, func: u32) {
        self.count += 1;
        if self.count as usize <= POSTING_CAP {
            self.funcs.push(func);
        } else {
            self.funcs = Vec::new();
        }
    }

    #[must_use]
    pub fn listed(&self) -> &[u32] {
        if self.count as usize > POSTING_CAP {
            &[]
        } else {
            &self.funcs
        }
    }
}

#[derive(Default)]
pub struct Features {
    pub calls: Vec<u32>,
    pub targets: Vec<u64>,
    pub strings: Vec<(u64, String)>,
    pub consts: Vec<u64>,
    pub offsets: Vec<u64>,
    pub grams: Vec<u64>,
    pub arity: usize,
    pub size: u64,
}

#[derive(Default)]
struct Walk {
    features: Features,
    full: bool,
    pending: Option<(u64, u8)>,
    recent: Option<(usize, u8)>,
    window: [u16; 2],
    steps: usize,
    arity_open: bool,
    depth: Option<i64>,
    written: [bool; 4],
    read: usize,
    stack_words: usize,
}

pub struct Binary {
    bytes: Vec<u8>,
    pub base: u64,
    end: u64,
    sections: Vec<Section>,
    pub funcs: Vec<Func>,
    parts: Vec<(u64, u64, u32)>,
    func_parts: Csr,
    pub calls: Csr,
    pub callers: Csr,
    pub strings: HashMap<u64, Posting>,
    pub consts: HashMap<u64, Posting>,
}

pub fn parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = thread::available_parallelism()
        .map_or(4, usize::from)
        .min(THREADS)
        .min(items.len().max(1));
    let mut done = thread::scope(|scope| {
        let handles = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(at) else {
                            break done;
                        };
                        done.push((at, work(item)));
                    }
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap_or_else(|panic| resume_unwind(panic)))
            .collect::<Vec<_>>()
    });
    done.sort_unstable_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

#[must_use]
pub fn hashed(kind: u8, bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    kind.hash(&mut hasher);
    bytes.hash(&mut hasher);
    hasher.finish()
}

fn small_len(instruction: &Instruction) -> Option<usize> {
    if instruction.mnemonic() != iced_x86::Mnemonic::Mov
        || instruction.op0_kind() != OpKind::Register
        || !matches!(
            instruction.op1_kind(),
            OpKind::Immediate32 | OpKind::Immediate32to64 | OpKind::Immediate64
        )
    {
        return None;
    }
    usize::try_from(instruction.immediate(1))
        .ok()
        .filter(|len| (3..=TEXT_CAP).contains(len))
}

pub(super) const fn immediate_kind(kind: OpKind) -> bool {
    matches!(
        kind,
        OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate64
            | OpKind::Immediate8to16
            | OpKind::Immediate8to32
            | OpKind::Immediate8to64
            | OpKind::Immediate32to64
    )
}

pub(super) fn slot_of(register: Register) -> Option<usize> {
    let full = register.full_register();
    ARG_SLOTS.iter().position(|slot| slot.contains(&full))
}

impl Binary {
    pub fn parse(bytes: Vec<u8>) -> Result<Self, String> {
        let pe = read_u32(&bytes, 0x3c).ok_or("no DOS header")? as usize;
        if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
            return Err("not a PE file".to_owned());
        }
        let coff = pe + 4;
        let count = read_u16(&bytes, coff + 2).ok_or("no COFF header")?;
        let optional_size = read_u16(&bytes, coff + 16).ok_or("no COFF header")?;
        let optional = coff + 20;
        if read_u16(&bytes, optional) != Some(0x20b) {
            return Err("not a PE32+ image".to_owned());
        }
        let base = read_u64(&bytes, optional + 24).ok_or("no image base")?;
        let image_size = read_u32(&bytes, optional + 56).ok_or("no image size")?;
        let exception = read_u32(&bytes, optional + 112 + 3 * 8).unwrap_or(0);
        let exception_size = read_u32(&bytes, optional + 112 + 3 * 8 + 4).unwrap_or(0);
        let table = optional + usize::from(optional_size);
        let sections = (0..usize::from(count))
            .filter_map(|index| {
                let at = table + index * 40;
                let virtual_size = read_u32(&bytes, at + 8)?;
                let va = read_u32(&bytes, at + 12)?;
                let raw_size = read_u32(&bytes, at + 16)?;
                let raw = read_u32(&bytes, at + 20)?;
                let flags = read_u32(&bytes, at + 36)?;
                Some(Section {
                    va: base + u64::from(va),
                    end: base + u64::from(va) + u64::from(virtual_size.min(raw_size)),
                    raw: raw as usize,
                    exec: flags & EXECUTABLE != 0,
                })
            })
            .collect();
        let mut binary = Self {
            bytes,
            base,
            end: base + u64::from(image_size),
            sections,
            funcs: Vec::new(),
            parts: Vec::new(),
            func_parts: Csr::default(),
            calls: Csr::default(),
            callers: Csr::default(),
            strings: HashMap::new(),
            consts: HashMap::new(),
        };
        binary.functions(u64::from(exception), u64::from(exception_size));
        binary.index();
        Ok(binary)
    }

    fn functions(&mut self, rva: u64, size: u64) {
        let root = |mut unwind: u64, begin: u64| {
            let mut owner = begin;
            for _ in 0..8 {
                let Some(info) = self.read(self.base + unwind, 4) else {
                    break;
                };
                if info[0] >> 3 & CHAINED == 0 {
                    return owner;
                }
                let codes = (u64::from(info[2]) + 1) & !1;
                let chained = self.base + unwind + 4 + 2 * codes;
                let Some(parent) = self.read(chained, 12) else {
                    break;
                };
                owner = u64::from(read_u32(parent, 0).unwrap_or(0));
                unwind = u64::from(read_u32(parent, 8).unwrap_or(0));
            }
            owner
        };
        let base = self.base;
        let owned = self
            .read(self.base + rva, usize::try_from(size).unwrap_or(0))
            .unwrap_or(&[])
            .as_chunks::<12>()
            .0
            .iter()
            .filter_map(|entry| {
                let begin = u64::from(read_u32(entry, 0)?);
                let end = u64::from(read_u32(entry, 4)?);
                let unwind = u64::from(read_u32(entry, 8)?);
                (end > begin && unwind & 1 == 0).then_some((begin, end, unwind))
            })
            .map(|(begin, end, unwind)| (base + begin, base + end, base + root(unwind, begin)))
            .collect::<Vec<_>>();
        self.assemble(&owned);
    }

    fn assemble(&mut self, owned: &[(u64, u64, u64)]) {
        let mut starts = owned
            .iter()
            .filter(|(begin, _, owner)| begin == owner)
            .map(|&(begin, _, _)| begin)
            .collect::<Vec<_>>();
        starts.sort_unstable();
        starts.dedup();
        let mut lists = vec![Vec::new(); starts.len()];
        let mut sizes = vec![0; starts.len()];
        let mut parts = Vec::new();
        for &(begin, end, owner) in owned {
            if let Ok(func) = starts.binary_search(&owner) {
                let func = u32::try_from(func).unwrap_or(u32::MAX);
                parts.push((begin, end, func));
                sizes[func as usize] += end - begin;
            }
        }
        parts.sort_unstable();
        parts.dedup_by_key(|part| part.0);
        for (index, part) in parts.iter().enumerate() {
            lists[part.2 as usize].push(u32::try_from(index).unwrap_or(u32::MAX));
        }
        self.funcs = starts
            .iter()
            .zip(sizes)
            .map(|(&start, size)| Func { start, size })
            .collect();
        self.parts = parts;
        self.func_parts = Csr::from_lists(&lists);
    }

    fn leaf_end(&self, start: u64) -> u64 {
        let next = self
            .parts
            .get(self.parts.partition_point(|part| part.0 <= start))
            .map_or(u64::MAX, |part| part.0)
            .min(start + 0x1000);
        let Some(code) = self.read(start, usize::try_from(next - start).unwrap_or(0)) else {
            return start;
        };
        let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
        let mut instruction = Instruction::default();
        while decoder.can_decode() {
            decoder.decode_out(&mut instruction);
            if instruction.is_invalid() {
                return instruction.ip();
            }
            if matches!(
                instruction.flow_control(),
                FlowControl::Return | FlowControl::UnconditionalBranch | FlowControl::Interrupt
            ) {
                break;
            }
        }
        decoder.ip()
    }

    fn add_leaves(&mut self, mut leaves: Vec<u64>) -> Vec<u32> {
        leaves.sort_unstable();
        leaves.dedup();
        let mut owned = self
            .parts
            .iter()
            .map(|&(begin, end, func)| (begin, end, self.funcs[func as usize].start))
            .collect::<Vec<_>>();
        for (index, &start) in leaves.iter().enumerate() {
            let end = self
                .leaf_end(start)
                .min(leaves.get(index + 1).copied().unwrap_or(u64::MAX));
            if end > start {
                owned.push((start, end, start));
            }
        }
        self.assemble(&owned);
        leaves
            .into_iter()
            .filter_map(|leaf| self.start_of(leaf))
            .collect()
    }

    fn index(&mut self) {
        let this = &*self;
        let funcs = (0..self.funcs.len())
            .filter_map(|func| u32::try_from(func).ok())
            .collect::<Vec<_>>();
        let first = parallel(&funcs, |&func| this.walk(func, false));
        let starts = self.funcs.iter().map(|func| func.start).collect::<Vec<_>>();
        let leaves = first
            .iter()
            .flat_map(|features| &features.targets)
            .copied()
            .filter(|&target| self.is_code(target) && self.func_at(target).is_none())
            .collect::<Vec<_>>();
        let leaves = self.add_leaves(leaves);
        let this = &*self;
        let second = parallel(&leaves, |&func| this.walk(func, false));
        let count = self.funcs.len();
        let mut results = (0..count).map(|_| None).collect::<Vec<_>>();
        for (start, features) in starts.into_iter().zip(first) {
            if let Some(func) = self.start_of(start) {
                results[func as usize] = Some(features);
            }
        }
        for (func, features) in leaves.into_iter().zip(second) {
            results[func as usize] = Some(features);
        }
        let results = results
            .into_iter()
            .map(|features| {
                let features = features.unwrap_or_default();
                let called = features
                    .targets
                    .iter()
                    .filter_map(|&target| self.start_of(target))
                    .collect::<Vec<_>>();
                (called, features.strings, features.consts)
            })
            .collect::<Vec<_>>();
        let mut calls = Vec::with_capacity(count);
        let mut callers = vec![Vec::new(); count];
        let mut strings = HashMap::<u64, Posting>::new();
        let mut consts = HashMap::<u64, Posting>::new();
        for (func, (mut called, texts, numbers)) in results.into_iter().enumerate() {
            let func = u32::try_from(func).unwrap_or(u32::MAX);
            called.sort_unstable();
            called.dedup();
            for &callee in &called {
                callers[callee as usize].push(func);
            }
            calls.push(called);
            let mut keys = texts.into_iter().map(|(key, _)| key).collect::<Vec<_>>();
            keys.sort_unstable();
            keys.dedup();
            for key in keys {
                strings.entry(key).or_default().add(func);
            }
            for key in numbers {
                consts.entry(key).or_default().add(func);
            }
        }
        self.calls = Csr::from_lists(&calls);
        self.callers = Csr::from_lists(&callers);
        self.strings = strings;
        self.consts = consts;
    }

    fn section(&self, va: u64) -> Option<&Section> {
        self.sections
            .iter()
            .find(|section| (section.va..section.end).contains(&va))
    }

    #[must_use]
    pub fn read(&self, va: u64, len: usize) -> Option<&[u8]> {
        let section = self.section(va)?;
        let available = usize::try_from(section.end - va).ok()?;
        let at = section.raw + usize::try_from(va - section.va).ok()?;
        self.bytes.get(at..at + len.min(available))
    }

    #[must_use]
    pub fn is_code(&self, va: u64) -> bool {
        self.section(va).is_some_and(|section| section.exec)
    }

    fn data(&self, va: u64) -> bool {
        self.section(va).is_some_and(|section| !section.exec)
    }

    fn text(&self, va: u64, len: Option<usize>) -> Option<String> {
        let bytes = self.read(va, len.unwrap_or(TEXT_CAP))?;
        let text = if let Some(len) = len {
            (bytes.len() == len && bytes.iter().all(|&byte| byte >= 0x20 && byte != 0x7f))
                .then_some(bytes)?
        } else {
            let end = bytes
                .iter()
                .position(|&byte| !(0x20..0x7f).contains(&byte))
                .unwrap_or(bytes.len());
            (end >= 4).then(|| &bytes[..end])?
        };
        std::str::from_utf8(text).ok().map(str::to_owned)
    }

    #[must_use]
    pub fn func_at(&self, va: u64) -> Option<u32> {
        let at = self.parts.partition_point(|part| part.0 <= va);
        let part = self.parts.get(at.checked_sub(1)?)?;
        (va < part.1).then_some(part.2)
    }

    #[must_use]
    pub fn start_of(&self, va: u64) -> Option<u32> {
        self.funcs
            .binary_search_by_key(&va, |func| func.start)
            .ok()
            .and_then(|at| u32::try_from(at).ok())
    }

    fn part_ranges(&self, func: u32) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.func_parts.get(func).iter().map(|&part| {
            let (start, end, _) = self.parts[part as usize];
            (start, end)
        })
    }

    #[must_use]
    pub fn ranges_at(&self, at: u64) -> Vec<(u64, u64)> {
        if let Some(func) = self.func_at(at) {
            let start = self.funcs[func as usize].start;
            let mut ranges = self.part_ranges(func).collect::<Vec<_>>();
            ranges.sort_unstable_by_key(|range| (range.0 != start, range.0));
            return ranges;
        }
        let end = self.leaf_end(at);
        if self.is_code(at) && end > at {
            vec![(at, end)]
        } else {
            Vec::new()
        }
    }

    #[must_use]
    pub fn grams(&self, func: u32) -> Vec<u64> {
        let mut instruction = Instruction::default();
        let mut grams = Vec::new();
        for (start, end) in self.part_ranges(func) {
            let Some(code) = self.read(start, usize::try_from(end - start).unwrap_or(0)) else {
                continue;
            };
            let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
            let mut window = 0;
            while decoder.can_decode() {
                decoder.decode_out(&mut instruction);
                if instruction.is_invalid() {
                    break;
                }
                window = window << 16 & 0xffff_ffff_ffff | instruction.mnemonic() as u64;
                if window >> 32 != 0 {
                    grams.push(window);
                }
            }
        }
        grams.sort_unstable();
        grams.dedup();
        grams
    }

    #[must_use]
    pub fn holds(&self, value: u64) -> bool {
        (self.base..self.end).contains(&value)
    }

    #[must_use]
    pub fn text_near(&self, at: u64) -> Option<String> {
        let mut text = self.data(at).then(|| self.text(at, None))??;
        text.truncate(LEADING);
        Some(text)
    }

    #[must_use]
    pub fn features(&self, func: u32) -> Features {
        self.walk(func, true)
    }

    fn walk(&self, func: u32, full: bool) -> Features {
        let mut walk = Walk {
            full,
            arity_open: full,
            depth: Some(0),
            ..Walk::default()
        };
        walk.features.size = self.funcs.get(func as usize).map_or(0, |func| func.size);
        let mut factory = InstructionInfoFactory::new();
        let mut instruction = Instruction::default();
        let entry = self.funcs.get(func as usize).map_or(0, |func| func.start);
        for (start, end) in self.part_ranges(func) {
            let Some(code) = self.read(start, usize::try_from(end - start).unwrap_or(0)) else {
                continue;
            };
            let mut decoder = Decoder::with_ip(64, code, start, DecoderOptions::NONE);
            walk.arity_open &= start == entry;
            while decoder.can_decode() {
                decoder.decode_out(&mut instruction);
                if instruction.is_invalid() {
                    break;
                }
                self.observe(&mut walk, &instruction, func);
                if walk.arity_open {
                    arity_step(&mut walk, &instruction, &mut factory);
                }
            }
            walk.arity_open = false;
            self.flush(&mut walk);
        }
        let mut features = walk.features;
        features.targets.sort_unstable();
        features.targets.dedup();
        features.calls = features
            .targets
            .iter()
            .filter_map(|&target| self.start_of(target))
            .collect();
        features.arity = walk.read.max(walk.stack_words);
        features.strings.sort_unstable();
        features.strings.dedup_by_key(|entry| entry.0);
        features.consts.sort_unstable();
        features.consts.dedup();
        features.offsets.sort_unstable();
        features.offsets.dedup();
        features.grams.sort_unstable();
        features.grams.dedup();
        features
    }

    fn flush(&self, walk: &mut Walk) {
        if let Some((target, _)) = walk.pending.take()
            && let Some(text) = self.text(target, None)
        {
            walk.features
                .strings
                .push((hashed(b'S', text.as_bytes()), text));
        }
    }

    fn observe(&self, walk: &mut Walk, instruction: &Instruction, func: u32) {
        if matches!(
            instruction.flow_control(),
            FlowControl::Call | FlowControl::UnconditionalBranch
        ) && instruction.op0_kind() == OpKind::NearBranch64
            && self.func_at(instruction.near_branch_target()) != Some(func)
        {
            walk.features.targets.push(instruction.near_branch_target());
        }
        let small = small_len(instruction);
        if instruction.is_ip_rel_memory_operand() {
            let target = instruction.ip_rel_memory_address();
            if self.data(target) {
                self.flush(walk);
                let known = walk
                    .recent
                    .filter(|&(_, age)| age <= 3)
                    .and_then(|(len, _)| self.text(target, Some(len)));
                match known {
                    Some(text) => walk
                        .features
                        .strings
                        .push((hashed(b'S', text.as_bytes()), text)),
                    None => walk.pending = Some((target, 0)),
                }
            }
        } else if let (Some(len), Some((target, _))) = (small, walk.pending)
            && let Some(text) = self.text(target, Some(len))
        {
            walk.pending = None;
            walk.features
                .strings
                .push((hashed(b'S', text.as_bytes()), text));
        }
        if let Some((_, age)) = &mut walk.pending {
            *age += 1;
            if *age > 3 {
                self.flush(walk);
            }
        }
        walk.recent = match (small, walk.recent) {
            (Some(len), _) => Some((len, 0)),
            (None, Some((len, age))) => Some((len, age.saturating_add(1))),
            (None, None) => None,
        };
        for operand in 0..instruction.op_count() {
            if immediate_kind(instruction.op_kind(operand)) {
                let value = instruction.immediate(operand);
                if value.cast_signed().unsigned_abs() > 0xff
                    && !(self.base..self.end).contains(&value)
                {
                    walk.features
                        .consts
                        .push(hashed(b'C', &value.to_le_bytes()));
                }
            }
        }
        if !walk.full {
            return;
        }
        walk.steps += 1;
        let base = instruction.memory_base();
        if (0..instruction.op_count()).any(|operand| instruction.op_kind(operand) == OpKind::Memory)
            && !matches!(
                base,
                Register::None | Register::RSP | Register::RBP | Register::RIP
            )
            && instruction.memory_index() == Register::None
            && (8..0x4000).contains(&instruction.memory_displacement64())
        {
            let mut raw = instruction.memory_displacement64().to_le_bytes().to_vec();
            raw.push(instruction.memory_size() as u8);
            walk.features.offsets.push(hashed(b'O', &raw));
        }
        let mnemonic = instruction.mnemonic() as u16;
        if walk.steps >= 3 {
            let mut gram = walk.window.to_vec();
            gram.push(mnemonic);
            let bytes = gram
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect::<Vec<_>>();
            walk.features.grams.push(hashed(b'G', &bytes));
        }
        walk.window = [walk.window[1], mnemonic];
    }

    #[must_use]
    pub fn mask_at(&self, at: u64, steps: usize) -> Vec<Option<u8>> {
        let Some(func) = self.func_at(at) else {
            return Vec::new();
        };
        let Some(end) = self
            .part_ranges(func)
            .find(|&(start, end)| (start..end).contains(&at))
            .map(|(_, end)| end)
        else {
            return Vec::new();
        };
        let Some(code) = self.read(at, usize::try_from(end - at).unwrap_or(0)) else {
            return Vec::new();
        };
        let mut decoder = Decoder::with_ip(64, code, at, DecoderOptions::NONE);
        let mut instruction = Instruction::default();
        let mut mask = Vec::new();
        let mut taken = 0;
        while decoder.can_decode() && taken < steps {
            let from = usize::try_from(decoder.ip() - at).unwrap_or(0);
            decoder.decode_out(&mut instruction);
            if instruction.is_invalid() {
                break;
            }
            let offsets = decoder.get_constant_offsets(&instruction);
            let mut bytes = code[from..from + instruction.len()]
                .iter()
                .copied()
                .map(Some)
                .collect::<Vec<_>>();
            let mut blank = |offset: usize, size: usize| {
                for byte in bytes.iter_mut().skip(offset).take(size) {
                    *byte = None;
                }
            };
            if instruction.is_ip_rel_memory_operand() && offsets.has_displacement() {
                blank(offsets.displacement_offset(), offsets.displacement_size());
            }
            let branch = matches!(
                instruction.op0_kind(),
                OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64
            );
            let address = (0..instruction.op_count())
                .filter(|&operand| immediate_kind(instruction.op_kind(operand)))
                .any(|operand| (self.base..self.end).contains(&instruction.immediate(operand)));
            if (branch || address) && offsets.has_immediate() {
                blank(offsets.immediate_offset(), offsets.immediate_size());
            }
            mask.push(bytes);
            taken += 1;
            if matches!(
                instruction.flow_control(),
                FlowControl::Return | FlowControl::UnconditionalBranch
            ) {
                break;
            }
        }
        mask.into_iter().flatten().collect()
    }

    fn exec_slices(&self) -> impl Iterator<Item = (u64, &[u8])> {
        self.sections
            .iter()
            .filter(|section| section.exec)
            .filter_map(|section| {
                let len = usize::try_from(section.end - section.va).ok()?;
                Some((section.va, self.bytes.get(section.raw..section.raw + len)?))
            })
    }

    fn matches_at(&self, at: u64, mask: &[Option<u8>]) -> bool {
        self.read(at, mask.len()).is_some_and(|bytes| {
            bytes.len() == mask.len()
                && bytes
                    .iter()
                    .zip(mask)
                    .all(|(byte, want)| want.is_none_or(|want| want == *byte))
        })
    }

    #[must_use]
    pub fn find(&self, mask: &[Option<u8>]) -> Vec<u64> {
        let Some((run_at, run_len)) = longest_run(mask) else {
            return Vec::new();
        };
        let needle = mask[run_at..run_at + run_len]
            .iter()
            .map(|byte| byte.unwrap_or(0))
            .collect::<Vec<_>>();
        let finder = memmem::Finder::new(&needle);
        self.exec_slices()
            .flat_map(|(va, slice)| {
                finder
                    .find_iter(slice)
                    .filter_map(move |hit| hit.checked_sub(run_at).map(|at| va + at as u64))
                    .collect::<Vec<_>>()
            })
            .filter(|&at| self.matches_at(at, mask))
            .collect()
    }

    #[must_use]
    pub fn unique_pattern(&self, at: u64) -> Option<(String, bool)> {
        let full = self.mask_at(at, PATTERN_STEPS);
        let mut hits: Option<Vec<u64>> = None;
        let mut len = 0;
        for end in instruction_ends(self, at, PATTERN_STEPS) {
            if end > full.len() {
                break;
            }
            len = end;
            let prefix = &full[..end];
            hits = match hits {
                Some(found) => Some(
                    found
                        .into_iter()
                        .filter(|&hit| self.matches_at(hit, prefix))
                        .collect(),
                ),
                None if longest_run(prefix)
                    .is_some_and(|(_, run)| run >= 6 || run >= 4 && end >= 24) =>
                {
                    Some(self.find(prefix))
                }
                None => None,
            };
            if hits.as_ref().is_some_and(|found| found.len() <= 1) {
                break;
            }
        }
        let unique = hits.is_some_and(|found| found == [at]);
        (len > 0).then(|| (render(&full[..len]), unique))
    }

    #[must_use]
    pub fn site_in(&self, old: &Self, site: u64, old_func: u32, new_func: u32) -> Option<u64> {
        let mask = old.mask_at(site, 3);
        if mask.is_empty() {
            return None;
        }
        let old_entry = old.funcs.get(old_func as usize)?;
        let ratio = ratio_in(site - old_entry.start, old_entry.size);
        let entry = self.funcs.get(new_func as usize)?;
        self.part_ranges(new_func)
            .flat_map(|(start, end)| (start..end).filter(|&at| self.matches_at(at, &mask)))
            .min_by(|left, right| {
                let distance = |at: u64| (ratio_in(at - entry.start, entry.size) - ratio).abs();
                distance(*left).total_cmp(&distance(*right))
            })
    }
}

fn ratio_in(offset: u64, size: u64) -> f64 {
    let offset = u32::try_from(offset).unwrap_or(u32::MAX);
    let size = u32::try_from(size.max(1)).unwrap_or(u32::MAX);
    f64::from(offset) / f64::from(size)
}

fn instruction_ends(binary: &Binary, at: u64, steps: usize) -> Vec<usize> {
    let Some(code) = binary.read(at, steps * 15) else {
        return Vec::new();
    };
    let mut decoder = Decoder::with_ip(64, code, at, DecoderOptions::NONE);
    let mut instruction = Instruction::default();
    let mut ends = Vec::new();
    while decoder.can_decode() && ends.len() < steps {
        decoder.decode_out(&mut instruction);
        if instruction.is_invalid() {
            break;
        }
        ends.push(usize::try_from(decoder.ip() - at).unwrap_or(0));
    }
    ends
}

fn longest_run(mask: &[Option<u8>]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut start = 0;
    for (at, byte) in mask.iter().chain([&None]).enumerate() {
        if byte.is_none() {
            let len = at - start;
            if len > 0 && best.is_none_or(|(_, best)| len > best) {
                best = Some((start, len));
            }
            start = at + 1;
        }
    }
    best
}

#[must_use]
pub fn render(mask: &[Option<u8>]) -> String {
    mask.iter()
        .map(|byte| byte.map_or_else(|| "??".to_owned(), |byte| format!("{byte:02X}")))
        .collect::<Vec<_>>()
        .join(" ")
}

fn arity_step(walk: &mut Walk, instruction: &Instruction, factory: &mut InstructionInfoFactory) {
    walk.arity_open = walk.steps < ARITY_STEPS;
    let info = factory.info(instruction);
    for used in info.used_registers() {
        let Some(slot) = slot_of(used.register()) else {
            continue;
        };
        match used.access() {
            OpAccess::Read | OpAccess::CondRead | OpAccess::ReadWrite | OpAccess::ReadCondWrite
                if !walk.written[slot] =>
            {
                walk.read = walk.read.max(slot + 1);
            }
            OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite => {
                walk.written[slot] = true;
            }
            _ => {}
        }
    }
    for memory in info.used_memory() {
        if memory.base() != Register::RSP
            || memory.index() != Register::None
            || !matches!(memory.access(), OpAccess::Read | OpAccess::CondRead)
        {
            continue;
        }
        if let Some(depth) = walk.depth {
            let entry = memory.displacement().cast_signed() - depth;
            if (0x28..0x28 + 8 * 32).contains(&entry) {
                let word = usize::try_from((entry - 0x28) / 8).unwrap_or(0);
                walk.stack_words = walk.stack_words.max(5 + word);
            }
        }
    }
    let to_rsp =
        instruction.op0_kind() == OpKind::Register && instruction.op0_register() == Register::RSP;
    walk.depth = match instruction.mnemonic() {
        iced_x86::Mnemonic::Push => walk.depth.map(|depth| depth + 8),
        iced_x86::Mnemonic::Sub if to_rsp && immediate_kind(instruction.op1_kind()) => walk
            .depth
            .map(|depth| depth + instruction.immediate(1).cast_signed()),
        _ if to_rsp => None,
        _ => walk.depth,
    };
    if matches!(
        instruction.flow_control(),
        FlowControl::Return | FlowControl::UnconditionalBranch
    ) {
        walk.arity_open = false;
    }
}
