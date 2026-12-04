//! The debugger's view of a module and of a run, as JSON for the web page.
//!
//! A run is deterministic, so the page can ask for the machine state after
//! any step `n`: the session replays from the start and stops there. That
//! gives stepping backwards and scrubbing for free.

use std::rc::Rc;

use crate::disasm::func_lines;
use crate::json::string as js;
use crate::module::*;
use crate::runtime::{ModuleInst, Thread, Trap};
use crate::spec::Runner;
use crate::text::parse_module_text;

/// Runs longer than this stop with status "limit", so a runaway loop can't freeze the page.
pub const MAX_STEPS: u64 = 1_000_000;

/// The result of running a whole program (see `Session::run_to_end`).
pub struct ProgramRun {
    pub output: String,
    pub exit: Option<i32>,
    pub trap: Option<String>,
    pub steps: u64,
}

pub struct Session {
    pub module: Module,
    runner: Runner,
    inst: Option<Rc<ModuleInst>>,
    /// Thread 0 runs the call; the others were started by `thread.spawn`.
    threads: Vec<Thread>,
    /// The thread that runs the next step (the one the panel shows), and how
    /// many more steps it gets before the next thread's turn.
    focus: usize,
    turn: usize,
    /// Steps taken, by every thread.
    steps: u64,
    /// (function index, pc) of the instruction each step of the last full run executed.
    pub trace: Vec<(u32, u32)>,
    recording: bool,
    /// The call the trace belongs to, with its total steps and final status, so
    /// moving to another step of the same call replays only up to that step.
    summary: Option<(String, Vec<String>, u64, &'static str)>,
}

/// How many live objects the heap view lists.
const HEAP_SHOWN: usize = 24;

/// Steps each thread takes before the next one's turn: few enough that
/// threads visibly interleave, so a race shows up in a short program.
const TURN: usize = 3;

fn value_json(v: &Value) -> String {
    let (ty, text, bits) = match *v {
        Value::I32(x) => ("i32", x.to_string(), format!("0x{:08x}", x as u32)),
        Value::I64(x) => ("i64", x.to_string(), format!("0x{:016x}", x as u64)),
        Value::F32(b) => ("f32", crate::float::fmt_f32(b), format!("0x{b:08x}")),
        Value::F64(b) => ("f64", crate::float::fmt_f64(b), format!("0x{b:016x}")),
        Value::FuncRef(r) => (
            "funcref",
            r.map_or("null".into(), |a| format!("func {a}")),
            r.map_or("null".into(), |a| format!("{a}")),
        ),
        Value::ExternRef(r) => (
            "externref",
            r.map_or("null".into(), |a| format!("extern {a}")),
            r.map_or("null".into(), |a| format!("{a}")),
        ),
        Value::AnyRef(r) => (
            "anyref",
            r.map_or("null".into(), |p| match any_ref(p) {
                AnyRef::I31(v) => format!("i31 {}", (v << 1) as i32 >> 1),
                AnyRef::Host(h) => format!("extern {h}"),
                AnyRef::Object(a) => format!("object {a}"),
            }),
            r.map_or("null".into(), |a| format!("0x{a:08x}")),
        ),
        Value::ExnRef(r) => (
            "exnref",
            r.map_or("null".into(), |a| format!("exception {a}")),
            r.map_or("null".into(), |a| format!("{a}")),
        ),
        Value::V128(b) => (
            "v128",
            crate::simd::fmt_v128(&b),
            format!("0x{:032x}", u128::from_le_bytes(b)),
        ),
    };
    format!(
        "{{\"type\":\"{ty}\",\"value\":{},\"bits\":\"{bits}\"}}",
        js(&text)
    )
}

/// An unsigned LEB128 number from a custom section.
fn read_leb(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut v: u64 = 0;
    let mut shift = 0;
    loop {
        let b = *data.get(*pos)?;
        *pos += 1;
        v |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 28 {
            return None;
        }
    }
}

/// A length-prefixed UTF-8 string from a custom section.
fn read_str(data: &[u8], pos: &mut usize) -> Option<String> {
    let len = read_leb(data, pos)? as usize;
    let end = pos.checked_add(len)?;
    let s = std::str::from_utf8(data.get(*pos..end)?).ok()?.to_string();
    *pos = end;
    Some(s)
}

/// `glass.source`: a name (the language) then the source text, both as length-prefixed UTF-8.
fn parse_source_section(data: &[u8]) -> Option<(String, String)> {
    let mut pos = 0;
    let lang = read_str(data, &mut pos)?;
    let text = read_str(data, &mut pos)?;
    Some((lang, text))
}

/// Parses a text-format value like `i32:5`, `f64:-1.5` or plain `5` (typed by `ty`).
pub fn parse_arg(text: &str, ty: ValType) -> Result<Value, String> {
    let t = text.trim();
    let bad = || format!("\"{t}\" is not a valid {ty}");
    Ok(match ty {
        ValType::I32 => {
            Value::I32(crate::text::parser::parse_int(t, 32).map_err(|_| bad())? as u32 as i32)
        }
        ValType::I64 => {
            Value::I64(crate::text::parser::parse_int(t, 64).map_err(|_| bad())? as i64)
        }
        ValType::F32 => {
            Value::F32(crate::float::parse(t, crate::float::F32).map_err(|_| bad())? as u32)
        }
        ValType::F64 => Value::F64(crate::float::parse(t, crate::float::F64).map_err(|_| bad())?),
        // A reference argument: only null can be typed in.
        ValType::Ref(r) if r.nullable && t == "null" => Value::default_of(ty),
        ValType::Ref(_) => return Err(format!("only null can be given for a {ty}")),
        // A vector: its 128 bits as one hex number, like `0x0001…`.
        ValType::V128 => {
            let h = t.strip_prefix("0x").ok_or_else(bad)?.replace('_', "");
            Value::V128(
                u128::from_str_radix(&h, 16)
                    .map_err(|_| bad())?
                    .to_le_bytes(),
            )
        }
    })
}

impl Session {
    /// Parses (text) or decodes (binary), validates and instantiates a module.
    pub fn load_text(src: &str) -> Result<Session, String> {
        let module = parse_module_text(src).map_err(|e| {
            let line = src[..e.offset.min(src.len())]
                .bytes()
                .filter(|&b| b == b'\n')
                .count()
                + 1;
            format!("line {line}: {}", e.message)
        })?;
        Self::from_module(module)
    }

    pub fn load_binary(bytes: &[u8]) -> Result<Session, String> {
        let module = crate::binary::decode(bytes)
            .map_err(|e| format!("byte {}: {}", e.offset, e.message))?;
        Self::from_module(module)
    }

    fn from_module(module: Module) -> Result<Session, String> {
        let mut s = Session {
            module,
            runner: Runner::new(),
            inst: None,
            threads: Vec::new(),
            focus: 0,
            turn: TURN,
            steps: 0,
            trace: Vec::new(),
            recording: false,
            summary: None,
        };
        s.reset()?;
        Ok(s)
    }

    /// A fresh store and instance (so every run starts from the same state).
    fn reset(&mut self) -> Result<(), String> {
        self.runner = Runner::new();
        crate::pane_host::install(&mut self.runner, &self.module)?;
        crate::c_host::install(&mut self.runner, &self.module);
        crate::thread_host::install(&mut self.runner, &self.module);
        self.inst = Some(self.runner.instantiate_module(&self.module)?);
        // The session's threads run as if invoked: a host function calling back
        // into WebAssembly runs a nested thread, which must not collect garbage.
        self.runner.store.depth = 1;
        self.threads = vec![Thread::scheduled()];
        self.focus = 0;
        self.turn = TURN;
        self.steps = 0;
        Ok(())
    }

    fn func_name(&self, idx: u32) -> String {
        let imported = self.module.imported(ExternKind::Func) as u32;
        if idx < imported {
            let mut n = 0;
            for imp in &self.module.imports {
                if let ImportDesc::Func(_) = imp.desc {
                    if n == idx {
                        return format!("{}.{}", imp.module, imp.name);
                    }
                    n += 1;
                }
            }
        }
        let f = &self.module.funcs[(idx - imported) as usize];
        if let Some(n) = &f.name {
            return format!("${n}");
        }
        for e in &self.module.exports {
            if e.kind == ExternKind::Func && e.index == idx {
                return format!("\"{}\"", e.name);
            }
        }
        format!("func {idx}")
    }

    /// The module's functions (as indented instruction lines with source offsets) and exports.
    pub fn describe(&self) -> String {
        let imported = self.module.imported(ExternKind::Func);
        let funcs: Vec<String> = self
            .module
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let idx = (imported + i) as u32;
                let ty = &self.module.types[f.type_idx as usize];
                let lines: Vec<String> = func_lines(&self.module, f)
                    .iter()
                    .enumerate()
                    .map(|(pc, l)| {
                        format!(
                            "{{\"depth\":{},\"text\":{},\"offset\":{}}}",
                            l.depth,
                            js(&l.text),
                            f.offsets
                                .get(pc)
                                .filter(|o| **o != u32::MAX)
                                .map(|o| *o as i64)
                                .unwrap_or(-1)
                        )
                    })
                    .collect();
                format!(
                    "{{\"index\":{idx},\"name\":{},\"type\":{},\"lines\":[{}]}}",
                    js(&self.func_name(idx)),
                    js(&ty.to_string()),
                    lines.join(",")
                )
            })
            .collect();
        let exports: Vec<String> = self
            .module
            .exports
            .iter()
            .map(|e| {
                let params = match e.kind {
                    ExternKind::Func => self
                        .module
                        .func_type(e.index)
                        .map(|t| {
                            t.params
                                .iter()
                                .map(|p| format!("\"{p}\""))
                                .collect::<Vec<_>>()
                                .join(",")
                        })
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                format!(
                    "{{\"name\":{},\"kind\":\"{}\",\"index\":{},\"params\":[{params}]}}",
                    js(&e.name),
                    e.kind.name(),
                    e.index
                )
            })
            .collect();
        // A module compiled from another language carries its source (glass.source).
        let source = self
            .module
            .customs
            .iter()
            .find(|(n, _)| n == "glass.source")
            .and_then(|(_, data)| parse_source_section(data))
            .map(|(lang, text)| format!("{{\"language\":{},\"text\":{}}}", js(&lang), js(&text)))
            .unwrap_or_else(|| "null".into());
        // Function names in table order (what call_indirect and function values refer to).
        let table: Vec<String> = self
            .module
            .elems
            .iter()
            .flat_map(|e| {
                e.init.iter().map(|x| match x.first() {
                    Some(Instr::RefFunc(f)) => js(&self.func_name(*f)),
                    _ => js("null"),
                })
            })
            .collect();
        format!(
            "{{\"funcs\":[{}],\"exports\":[{}],\"memories\":{},\"source\":{source},\"table\":[{}]}}",
            funcs.join(","),
            exports.join(","),
            self.module.memory_count(),
            table.join(",")
        )
    }

    /// Runs export `name` with `args`, stopping after `stop_at` steps (or at the end).
    /// Returns the machine state as JSON, plus the total number of steps the run takes.
    pub fn run(
        &mut self,
        name: &str,
        args: &[String],
        stop_at: Option<u64>,
    ) -> Result<String, String> {
        let known = match &self.summary {
            Some((n, a, total, status)) if n == name && a.as_slice() == args => {
                Some((*total, *status))
            }
            _ => None,
        };
        // A new call (or a run to the end) records the whole run once: its length, outcome and trace.
        let (total, final_status) = match (known, stop_at) {
            (Some(k), Some(_)) => k,
            _ => {
                self.summary = None;
                self.reset()?;
                self.trace.clear();
                self.recording = true;
                let r = self.drive(name, args, None);
                self.recording = false;
                let (status, trap, results) = r?;
                let total = self.steps;
                self.summary = Some((name.to_string(), args.to_vec(), total, status));
                if stop_at.is_none() {
                    // The machine is already at the end: no need to run it again.
                    return Ok(self.state_json(status, trap, results, total, status));
                }
                (total, status)
            }
        };
        self.reset()?;
        let (status, trap, results) = self.drive(name, args, stop_at)?;
        Ok(self.state_json(status, trap, results, total, final_status))
    }

    /// Runs `_start` (or `name`) to the end without recording, up to `max_steps`.
    /// For grading whole programs: returns the output (lines joined with newlines,
    /// plus any unfinished line), the exit status if the program called exit, a
    /// trap message otherwise, and the number of steps.
    pub fn run_to_end(&mut self, name: &str, max_steps: u64) -> Result<ProgramRun, String> {
        self.reset()?;
        self.summary = None;
        let inst = self.inst.clone().unwrap();
        let Some(crate::runtime::ExternVal::Func(f)) = inst.exports.get(name).copied() else {
            return Err(format!("no exported function \"{name}\""));
        };
        let store = &mut self.runner.store;
        let main = &mut self.threads[0];
        // Programs graded this way are single-threaded: alone, a wait ends at once.
        main.scheduled = false;
        let mut trap = main.start(store, f, &[]).err();
        while trap.is_none() && !main.done() {
            if main.steps >= max_steps {
                trap = Some(Trap::new(&format!("stopped after {max_steps} steps")));
                break;
            }
            if let Err(t) = main.step(store) {
                trap = Some(t);
            }
        }
        let steps = main.steps;
        let mut output = String::new();
        for l in &store.output {
            output.push_str(l);
            output.push('\n');
        }
        output.push_str(&String::from_utf8_lossy(&store.pending));
        let exit = store.exit_code;
        if exit.is_some()
            && trap
                .as_ref()
                .is_some_and(|t| t.0 == crate::c_host::EXIT_TRAP)
        {
            trap = None;
        }
        Ok(ProgramRun {
            output,
            exit,
            trap: trap.map(|t| t.0),
            steps,
        })
    }

    fn drive(
        &mut self,
        name: &str,
        args: &[String],
        stop_at: Option<u64>,
    ) -> Result<(&'static str, Option<Trap>, Vec<Value>), String> {
        let inst = self.inst.clone().unwrap();
        let Some(crate::runtime::ExternVal::Func(f)) = inst.exports.get(name).copied() else {
            return Err(format!("no exported function \"{name}\""));
        };
        let ty = self.runner.store.funcs[f as usize].ty().clone();
        if args.len() != ty.params.len() {
            return Err(format!(
                "\"{name}\" takes {} argument{}",
                ty.params.len(),
                if ty.params.len() == 1 { "" } else { "s" }
            ));
        }
        let vals: Vec<Value> = args
            .iter()
            .zip(&ty.params)
            .map(|(a, t)| parse_arg(a, *t))
            .collect::<Result<_, _>>()?;
        let store = &mut self.runner.store;
        if let Err(t) = self.threads[0].start(store, f, &vals) {
            return Ok(("trap", Some(t), vec![]));
        }
        loop {
            if self.threads.iter().all(Thread::done) {
                return Ok(("finished", None, self.threads[0].results()));
            }
            if stop_at.is_some_and(|n| self.steps >= n) {
                return Ok(("paused", None, vec![]));
            }
            if self.steps >= MAX_STEPS {
                return Ok((
                    "limit",
                    Some(Trap::new(&format!("stopped after {MAX_STEPS} steps"))),
                    vec![],
                ));
            }
            let store = &mut self.runner.store;
            let t = &mut self.threads[self.focus];
            if t.waiting.is_some() {
                // Woken by a notify: take the result, then run its next instruction.
                t.step(store).map_err(|e| e.0)?;
            }
            if self.recording {
                let f = t.frames.last().unwrap();
                self.trace.push((f.code_index, f.pc as u32));
            }
            let r = t.step(store);
            self.steps += 1;
            self.turn = self.turn.saturating_sub(1);
            if let Err(t) = r {
                if store.exit_code.is_some() && t.0 == crate::c_host::EXIT_TRAP {
                    return Ok(("exited", None, vec![]));
                }
                return Ok(("trap", Some(t), vec![]));
            }
            // Threads spawned by that step start now, after every other.
            for (f, arg) in std::mem::take(&mut store.spawned) {
                let mut th = Thread::scheduled();
                if let Err(t) = th.start(store, f, &[arg]) {
                    return Ok(("trap", Some(t), vec![]));
                }
                self.threads.push(th);
            }
            if store.gc.wanted {
                let roots: Vec<Value> = self
                    .threads
                    .iter()
                    .flat_map(|t| t.roots().copied())
                    .collect();
                store.collect(roots.iter());
            }
            if let Err(t) = self.next_turn() {
                return Ok(("trap", Some(t), vec![]));
            }
        }
    }

    /// Picks the thread for the next step: the same one until its turn is
    /// over or it can't go on, then the next that can, in order. When every
    /// thread left is waiting, the oldest wait with a timeout times out;
    /// with none, they are deadlocked.
    fn next_turn(&mut self) -> Result<(), Trap> {
        let store = &mut self.runner.store;
        let runnable = |t: &Thread| !t.done() && !t.blocked(store);
        let n = self.threads.len();
        if self.turn > 0 && runnable(&self.threads[self.focus]) {
            return Ok(());
        }
        self.turn = TURN;
        if let Some(i) = (1..=n)
            .map(|k| (self.focus + k) % n)
            .find(|&i| runnable(&self.threads[i]))
        {
            self.focus = i;
            return Ok(());
        }
        if self.threads.iter().all(Thread::done) {
            return Ok(());
        }
        let oldest = self
            .threads
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.waiting.filter(|w| w.timeout >= 0).map(|w| (w.ticket, i)))
            .min();
        match oldest {
            Some((_, i)) => {
                self.threads[i].time_out(store);
                self.focus = i;
                Ok(())
            }
            None => Err(Trap::new(
                "deadlock: every thread is waiting, and none can notify the others",
            )),
        }
    }

    fn state_json(
        &self,
        status: &str,
        trap: Option<Trap>,
        results: Vec<Value>,
        total: u64,
        final_status: &str,
    ) -> String {
        let t = &self.threads[self.focus];
        let store = &self.runner.store;
        let stack: Vec<String> = t.stack.iter().map(value_json).collect();
        let frames: Vec<String> = t
            .frames
            .iter()
            .map(|f| {
                let names = &f.code.local_names;
                let ty = store.funcs[f.func as usize].ty();
                let locals: Vec<String> = f
                    .locals
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let n = names
                            .get(i)
                            .and_then(|n| n.as_deref())
                            .map(|n| format!("${n}"))
                            .unwrap_or_else(|| i.to_string());
                        let role = if i < ty.params.len() {
                            "param"
                        } else {
                            "local"
                        };
                        format!(
                            "{{\"name\":{},\"role\":\"{role}\",\"v\":{}}}",
                            js(&n),
                            value_json(v)
                        )
                    })
                    .collect();
                format!(
                    "{{\"func\":{},\"name\":{},\"pc\":{},\"stackBase\":{},\"locals\":[{}]}}",
                    f.func_index(),
                    js(&self.func_name(f.func_index())),
                    f.pc,
                    f.stack_base,
                    locals.join(",")
                )
            })
            .collect();
        // Labels belong to the innermost frame that opened them; report each with its kind.
        let labels: Vec<String> = t
            .labels
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let owner = t.frames.iter().rposition(|f| f.label_base <= i).unwrap_or(0);
                let kind = match t.frames.get(owner).map(|f| &f.code.body[l.start]) {
                    Some(Instr::Loop { .. }) => "loop",
                    Some(Instr::If { .. }) => "if",
                    _ => "block",
                };
                format!(
                    "{{\"frame\":{owner},\"kind\":\"{kind}\",\"start\":{},\"height\":{},\"arity\":{}}}",
                    l.start, l.height, l.arity
                )
            })
            .collect();
        let inst = self.inst.as_ref().unwrap();
        let names = self.global_names();
        let globals: Vec<String> = inst
            .globals
            .iter()
            .enumerate()
            .map(|(i, &g)| {
                let gi = &store.globals[g as usize];
                let name = names
                    .get(&(i as u32))
                    .map(|n| js(n))
                    .unwrap_or_else(|| "null".into());
                format!(
                    "{{\"name\":{name},\"mutable\":{},\"v\":{}}}",
                    gi.ty.mutable,
                    value_json(&gi.value)
                )
            })
            .collect();
        let memory = match inst.memories.first() {
            Some(&m) => {
                let mem = &store.memories[m as usize];
                let last = match t.last_mem {
                    Some((addr, len, write)) => {
                        format!("{{\"addr\":{addr},\"len\":{len},\"write\":{write}}}")
                    }
                    None => "null".into(),
                };
                format!(
                    "{{\"pages\":{},\"bytes\":{},\"last\":{last}}}",
                    mem.pages(),
                    mem.data.len()
                )
            }
            None => "null".into(),
        };
        // The garbage-collected heap, once the program has used it: the first
        // live objects and what the collector has done.
        let heap = if store.heap.is_empty() {
            "null".to_string()
        } else {
            let objects: Vec<String> = store
                .heap
                .iter()
                .enumerate()
                .filter(|(_, o)| o.ty != crate::runtime::FREED)
                .take(HEAP_SHOWN)
                .map(|(a, o)| {
                    let kind = match store.type_defs[o.ty as usize].comp {
                        CompType::Array(_) => "array",
                        _ => "struct",
                    };
                    let fields: Vec<String> = o.fields.iter().take(16).map(value_json).collect();
                    format!(
                        "{{\"addr\":{a},\"kind\":\"{kind}\",\"type\":{},\"len\":{},\"fields\":[{}]}}",
                        o.ty,
                        o.fields.len(),
                        fields.join(",")
                    )
                })
                .collect();
            let gc = store.gc;
            format!(
                "{{\"live\":{},\"collections\":{},\"freed\":{},\"objects\":[{}]}}",
                store.live_objects(),
                gc.collections,
                gc.freed,
                objects.join(",")
            )
        };
        let at = match t.frames.last() {
            Some(f) => format!("{{\"func\":{},\"pc\":{}}}", f.func_index(), f.pc),
            None => "null".into(),
        };
        let mut output: Vec<String> = store.output.iter().map(|o| js(o)).collect();
        if !store.pending.is_empty() {
            output.push(js(&String::from_utf8_lossy(&store.pending)));
        }
        let exit = match store.exit_code {
            Some(c) => c.to_string(),
            None => "null".into(),
        };
        // Every thread, once there is more than one: the panel above shows `focus`.
        let threads = if self.threads.len() < 2 {
            "null".to_string()
        } else {
            let list: Vec<String> = self
                .threads
                .iter()
                .enumerate()
                .map(|(i, th)| {
                    let state = if th.done() {
                        "finished"
                    } else if th.blocked(store) {
                        "waiting"
                    } else if i == self.focus {
                        "running"
                    } else {
                        "ready"
                    };
                    let func = th
                        .frames
                        .last()
                        .map(|f| js(&self.func_name(f.func_index())))
                        .unwrap_or_else(|| "null".into());
                    let on = th
                        .waiting
                        .and_then(|w| store.waiters.iter().find(|x| x.ticket == w.ticket))
                        .map(|w| w.addr.to_string())
                        .unwrap_or_else(|| "null".into());
                    format!(
                        "{{\"id\":{i},\"state\":\"{state}\",\"func\":{func},\"steps\":{},\"waitingOn\":{on}}}",
                        th.steps
                    )
                })
                .collect();
            format!("{{\"focus\":{},\"list\":[{}]}}", self.focus, list.join(","))
        };
        format!(
            "{{\"exit\":{exit},\"status\":\"{status}\",\"finalStatus\":\"{final_status}\",\"step\":{},\"total\":{total},\"trap\":{},\"results\":[{}],\"at\":{at},\"stack\":[{}],\"frames\":[{}],\"labels\":[{}],\"globals\":[{}],\"memory\":{memory},\"heap\":{heap},\"threads\":{threads},\"output\":[{}]}}",
            self.steps,
            trap.map(|x| js(&x.0)).unwrap_or_else(|| "null".into()),
            results.iter().map(value_json).collect::<Vec<_>>().join(","),
            stack.join(","),
            frames.join(","),
            labels.join(","),
            globals.join(","),
            output.join(",")
        )
    }

    /// Global names a compiler recorded in `glass.globals` (index, name pairs).
    fn global_names(&self) -> std::collections::HashMap<u32, String> {
        let mut out = std::collections::HashMap::new();
        let Some((_, data)) = self
            .module
            .customs
            .iter()
            .find(|(n, _)| n == "glass.globals")
        else {
            return out;
        };
        let mut pos = 0;
        let Some(count) = read_leb(data, &mut pos) else {
            return out;
        };
        for _ in 0..count {
            let (Some(i), Some(name)) = (read_leb(data, &mut pos), read_str(data, &mut pos)) else {
                break;
            };
            out.insert(i as u32, name);
        }
        out
    }

    /// Bytes of linear memory from the last run (empty when out of range or no memory).
    pub fn read_memory(&self, offset: usize, len: usize) -> Vec<u8> {
        let Some(&m) = self.inst.as_ref().and_then(|i| i.memories.first()) else {
            return vec![];
        };
        let data = &self.runner.store.memories[m as usize].data;
        let start = offset.min(data.len());
        let end = offset.saturating_add(len).min(data.len());
        data[start..end].to_vec()
    }
}

impl crate::runtime::Frame {
    /// This frame's function, in the module's function index space.
    pub fn func_index(&self) -> u32 {
        self.code_index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAC: &str = r#"(module
  (memory 1)
  (func $fac (export "fac") (param $n i64) (result i64)
    (if (result i64) (i64.eqz (local.get $n))
      (then (i64.const 1))
      (else (i64.mul (local.get $n) (call $fac (i64.sub (local.get $n) (i64.const 1)))))))
  (func (export "poke") (param $a i32) (i32.store (local.get $a) (i32.const 0x01020304))))"#;

    const THREADS: &str = r#"(module
  (import "thread" "spawn" (func $spawn (param funcref i32) (result i32)))
  (memory 1 1 shared)
  (elem declare func $worker)
  ;; 0: the atomic counter, 4: workers still running, 8: the plain counter
  (func $worker (param $n i32)
    (local $v i32)
    (loop $again
      (local.set $v (i32.load (i32.const 8)))
      (drop (i32.atomic.rmw.add (i32.const 0) (i32.const 1)))
      (local.set $n (i32.sub (local.get $n) (i32.const 1)))
      (i32.store (i32.const 8) (i32.add (local.get $v) (i32.const 1)))
      (br_if $again (local.get $n)))
    (drop (i32.atomic.rmw.sub (i32.const 4) (i32.const 1)))
    (drop (memory.atomic.notify (i32.const 4) (i32.const 1))))
  (func (export "count") (param $n i32) (result i32 i32)
    (local $left i32)
    (i32.atomic.store (i32.const 4) (i32.const 2))
    (drop (call $spawn (ref.func $worker) (local.get $n)))
    (drop (call $spawn (ref.func $worker) (local.get $n)))
    (block $done
      (loop $wait
        (local.set $left (i32.atomic.load (i32.const 4)))
        (br_if $done (i32.eqz (local.get $left)))
        (drop (memory.atomic.wait32 (i32.const 4) (local.get $left) (i64.const -1)))
        (br $wait)))
    (i32.atomic.load (i32.const 0))
    (i32.load (i32.const 8))))"#;

    #[test]
    fn threads_take_turns_and_only_atomics_count_right() {
        let mut s = Session::load_text(THREADS).unwrap();
        let state = s.run("count", &["50".into()], None).unwrap();
        assert!(state.contains("\"status\":\"finished\""), "{state}");
        assert!(
            state.contains("\"results\":[{\"type\":\"i32\",\"value\":\"100\""),
            "{state}"
        );
        // The plain counter loses updates when a turn ends between its load and its store.
        let plain: i64 = state
            .split("\"value\":\"")
            .nth(2)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(plain < 100, "{state}");
        let total = s.trace.len() as u64;
        // Paused part-way, three threads are on show, one of them running.
        let mid = s.run("count", &["50".into()], Some(total / 2)).unwrap();
        assert!(mid.contains("\"threads\":{\"focus\":"), "{mid}");
        assert_eq!(mid.matches("\"id\":").count(), 3, "{mid}");
        assert!(mid.contains("\"state\":\"running\""), "{mid}");
        // A wait for ever with nobody to notify it is a deadlock, not a hang.
        let mut lone = Session::load_text(
            "(module (memory 1 1 shared) (func (export \"f\") (result i32) (memory.atomic.wait32 (i32.const 0) (i32.const 0) (i64.const -1))))",
        )
        .unwrap();
        let st = lone.run("f", &[], None).unwrap();
        assert!(st.contains("deadlock"), "{st}");
        let st = Session::load_text(
            "(module (memory 1 1 shared) (func (export \"f\") (result i32) (memory.atomic.wait32 (i32.const 0) (i32.const 0) (i64.const 5))))",
        )
        .unwrap()
        .run("f", &[], None)
        .unwrap();
        assert!(
            st.contains("\"results\":[{\"type\":\"i32\",\"value\":\"2\""),
            "{st}"
        );
    }

    #[test]
    fn runs_to_the_end_and_reports_results() {
        let mut s = Session::load_text(FAC).unwrap();
        let state = s.run("fac", &["5".into()], None).unwrap();
        assert!(state.contains("\"status\":\"finished\""), "{state}");
        assert!(
            state.contains("\"results\":[{\"type\":\"i64\",\"value\":\"120\""),
            "{state}"
        );
        assert!(s.describe().contains("\"name\":\"$fac\""));
    }

    #[test]
    fn stops_after_any_step_with_frames_and_locals() {
        let mut s = Session::load_text(FAC).unwrap();
        let full = s.run("fac", &["3".into()], None).unwrap();
        let total: u64 = full
            .split("\"total\":")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(total > 20);
        let mid = s.run("fac", &["3".into()], Some(total / 2)).unwrap();
        assert!(mid.contains("\"status\":\"paused\""));
        assert!(mid.contains("\"name\":\"$n\",\"role\":\"param\""));
        assert!(
            mid.matches("\"name\":\"$fac\"").count() >= 2,
            "recursion shows several frames: {mid}"
        );
    }

    #[test]
    fn traps_are_reported_and_memory_is_readable() {
        let mut s = Session::load_text(FAC).unwrap();
        let ok = s.run("poke", &["8".into()], None).unwrap();
        assert!(ok.contains("\"status\":\"finished\""));
        assert_eq!(s.read_memory(8, 4), vec![4, 3, 2, 1]);
        let bad = s.run("poke", &["65535".into()], None).unwrap();
        assert!(
            bad.contains("\"trap\":\"out of bounds memory access\""),
            "{bad}"
        );
        assert!(bad.contains("\"write\":true"));
        assert!(s.run("fac", &["x".into()], None).is_err());
        assert!(
            Session::load_text("(module (func (result i32) (i64.const 1)))")
                .err()
                .unwrap()
                .contains("type mismatch")
        );
    }
}
