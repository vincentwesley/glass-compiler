//! Runs `.wast` spec scripts: modules, `register`, `invoke`/`get` actions and
//! every `assert_*` command of the WebAssembly 1.0 testsuite.
//!
//! Grading: `assert_malformed`, `assert_invalid` and `assert_unlinkable` pass
//! when the module is rejected at the right stage (decode/parse, validation,
//! linking). `assert_trap` and `assert_exhaustion` also require the trap
//! message to start with the expected text, as the reference interpreter does.

use std::collections::HashMap;
use std::rc::Rc;

use crate::binary;
use crate::float;
use crate::module::*;
use crate::runtime::*;
use crate::text::lexer::{parse_sexps, Sexp, Tok};
use crate::text::parser::{parse_int, parse_module_fields, parse_module_text};
use crate::validate::validate;

#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub line: usize,
    pub command: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileResult {
    pub passed: usize,
    pub failed: usize,
    pub failures: Vec<Failure>,
}

impl FileResult {
    pub fn total(&self) -> usize {
        self.passed + self.failed
    }
}

/// Why a module was rejected, by stage.
#[derive(Debug)]
enum Reject {
    Malformed(String),
    Invalid(String),
    Unlinkable(String),
    Trap(String),
}

impl Reject {
    fn describe(&self) -> String {
        match self {
            Reject::Malformed(m) => format!("malformed: {m}"),
            Reject::Invalid(m) => format!("invalid: {m}"),
            Reject::Unlinkable(m) => format!("unlinkable: {m}"),
            Reject::Trap(m) => format!("trap: {m}"),
        }
    }
}

/// What one script thread sees: its registered, named and current modules.
#[derive(Default)]
struct Ctx {
    registry: HashMap<String, Rc<ModuleInst>>,
    named: HashMap<String, Rc<ModuleInst>>,
    current: Option<Rc<ModuleInst>>,
    /// `(module definition $M …)`: validated modules not yet instantiated; the
    /// last one is also kept under the empty name.
    defs: HashMap<String, Rc<Module>>,
    /// The `(thread $T …)`s started here: their index in `Runner.threads`.
    children: HashMap<String, usize>,
}

/// A `(thread $T …)` of the threads proposal's scripts (thread 0 is the
/// script itself): its own modules, and its commands, run one at a time.
#[derive(Default)]
struct ScriptThread {
    ctx: Ctx,
    cmds: Vec<Sexp>,
    next: usize,
    /// Running a command now (its frame is on the Rust stack).
    busy: bool,
}

impl ScriptThread {
    fn done(&self) -> bool {
        !self.busy && self.next == self.cmds.len()
    }
}

/// An invocation in progress while other script threads run.
struct Slot {
    thread: Thread,
    outcome: Option<Result<Vec<Value>, Trap>>,
}

/// Instructions a running invocation takes before the next one's turn.
const QUANTUM: usize = 16;

pub struct Runner {
    pub store: Store,
    threads: Vec<ScriptThread>,
    /// The thread whose command is running.
    cur: usize,
    slots: Vec<Option<Slot>>,
    /// The script's text, for the commands of other threads.
    src: Rc<str>,
    /// Commands other threads ran, not yet counted: (offset, command, outcome).
    side: Vec<(usize, String, Result<(), String>)>,
}

impl Default for Runner {
    fn default() -> Self {
        Self::new()
    }
}

impl Runner {
    pub fn new() -> Self {
        let mut r = Runner {
            store: Store::default(),
            threads: vec![ScriptThread::default()],
            cur: 0,
            slots: Vec::new(),
            src: Rc::from(""),
            side: Vec::new(),
        };
        r.add_spectest();
        r
    }

    fn ctx(&self) -> &Ctx {
        &self.threads[self.cur].ctx
    }

    fn ctx_mut(&mut self) -> &mut Ctx {
        &mut self.threads[self.cur].ctx
    }

    /// Calls a function to completion. Once a script has started threads, the
    /// call runs in a slot and the other threads take turns with it.
    fn call(&mut self, f: u32, args: &[Value]) -> Result<Vec<Value>, Trap> {
        if self.threads.len() == 1 {
            return self.store.invoke(f, args);
        }
        let mut t = Thread::scheduled();
        self.store.depth += 1;
        let started = t.start(&mut self.store, f, args);
        self.store.depth -= 1;
        started?;
        if t.done() {
            return Ok(t.results());
        }
        let i = match self.slots.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                self.slots.push(None);
                self.slots.len() - 1
            }
        };
        self.slots[i] = Some(Slot {
            thread: t,
            outcome: None,
        });
        loop {
            if let Some(o) = self.slots[i].as_mut().unwrap().outcome.take() {
                self.slots[i] = None;
                return o;
            }
            self.tick();
        }
    }

    /// One turn of every thread: each running invocation takes up to
    /// [`QUANTUM`] steps, then each idle script thread runs its next command.
    /// When nothing can move, the oldest wait with a timeout times out; if no
    /// wait has one, they all end in a deadlock trap.
    fn tick(&mut self) {
        let mut moved = false;
        self.store.depth += 1;
        for slot in self.slots.iter_mut().flatten() {
            if slot.outcome.is_some() {
                continue;
            }
            for _ in 0..QUANTUM {
                if slot.thread.blocked(&self.store) {
                    break;
                }
                moved = true;
                if let Err(t) = slot.thread.step(&mut self.store) {
                    slot.outcome = Some(Err(t));
                    break;
                }
                if slot.thread.done() {
                    slot.outcome = Some(Ok(slot.thread.results()));
                    break;
                }
            }
        }
        self.store.depth -= 1;
        if self.store.gc.wanted {
            let mut roots: Vec<Value> = Vec::new();
            for slot in self.slots.iter().flatten() {
                roots.extend(slot.thread.roots().copied());
                if let Some(Ok(v)) = &slot.outcome {
                    roots.extend_from_slice(v);
                }
            }
            self.store.collect(roots.iter());
        }
        for t in 1..self.threads.len() {
            if self.threads[t].busy || self.threads[t].done() {
                continue;
            }
            moved = true;
            let c = self.threads[t].cmds[self.threads[t].next].clone();
            self.threads[t].next += 1;
            self.threads[t].busy = true;
            let saved = core::mem::replace(&mut self.cur, t);
            let src = self.src.clone();
            let r = self.command(&c, &src);
            self.cur = saved;
            self.threads[t].busy = false;
            self.side
                .push((c.offset(), c.head().unwrap_or("").to_string(), r));
        }
        if moved {
            return;
        }
        let blocked = self
            .slots
            .iter_mut()
            .flatten()
            .filter(|s| s.outcome.is_none() && s.thread.waiting.is_some());
        let mut oldest: Option<&mut Slot> = None;
        let mut forever = Vec::new();
        for s in blocked {
            if s.thread.waiting.unwrap().timeout < 0 {
                forever.push(s);
            } else if oldest
                .as_ref()
                .is_none_or(|o| o.thread.waiting.unwrap().ticket > s.thread.waiting.unwrap().ticket)
            {
                oldest = Some(s);
            }
        }
        if let Some(s) = oldest {
            s.thread.time_out(&mut self.store);
            return;
        }
        for s in forever {
            s.thread.time_out(&mut self.store);
            s.outcome = Some(Err(Trap::new(
                "deadlock: every thread is waiting, and none can notify the others",
            )));
        }
    }

    /// Makes a host module's exports importable under `name`.
    pub fn register_host(&mut self, name: &str, exports: Exports) {
        let inst = ModuleInst {
            types: vec![],
            funcs: vec![],
            tables: vec![],
            memories: vec![],
            globals: vec![],
            elems: vec![],
            datas: vec![],
            tags: vec![],
            exports,
            type_ids: vec![],
        };
        self.threads[0]
            .ctx
            .registry
            .insert(name.to_string(), Rc::new(inst));
    }

    /// The host module every spec script may import from.
    fn add_spectest(&mut self) {
        let s = &mut self.store;
        let mut exports = Exports::new();
        let print = |params: Vec<ValType>| FuncType {
            params,
            results: vec![],
        };
        let host: HostFn = Rc::new(|store: &mut Store, args: &[Value]| {
            store.output.push(
                args.iter()
                    .map(|a| a.to_string())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            Ok(vec![])
        });
        use ValType::*;
        for (name, params) in [
            ("print", vec![]),
            ("print_i32", vec![I32]),
            ("print_i64", vec![I64]),
            ("print_f32", vec![F32]),
            ("print_f64", vec![F64]),
            ("print_i32_f32", vec![I32, F32]),
            ("print_f64_f64", vec![F64, F64]),
        ] {
            let a = s.add_host_func(name, print(params), host.clone());
            exports.insert(name.to_string(), ExternVal::Func(a));
        }
        exports.insert(
            "global_i32".into(),
            ExternVal::Global(s.add_global(
                GlobalType {
                    ty: I32,
                    mutable: false,
                },
                Value::I32(666),
            )),
        );
        exports.insert(
            "global_i64".into(),
            ExternVal::Global(s.add_global(
                GlobalType {
                    ty: I64,
                    mutable: false,
                },
                Value::I64(666),
            )),
        );
        exports.insert(
            "global_f32".into(),
            ExternVal::Global(s.add_global(
                GlobalType {
                    ty: F32,
                    mutable: false,
                },
                Value::F32(666.6f32.to_bits()),
            )),
        );
        exports.insert(
            "global_f64".into(),
            ExternVal::Global(s.add_global(
                GlobalType {
                    ty: F64,
                    mutable: false,
                },
                Value::F64(666.6f64.to_bits()),
            )),
        );
        exports.insert(
            "table".into(),
            ExternVal::Table(s.add_table(TableType {
                elem: ValType::FUNCREF,
                limits: Limits {
                    min: 10,
                    max: Some(20),
                    is64: false,
                    shared: false,
                },
            })),
        );
        exports.insert(
            "table64".into(),
            ExternVal::Table(s.add_table(TableType {
                elem: ValType::FUNCREF,
                limits: Limits {
                    min: 10,
                    max: Some(20),
                    is64: true,
                    shared: false,
                },
            })),
        );
        exports.insert(
            "memory".into(),
            ExternVal::Memory(
                s.add_memory(Limits {
                    min: 1,
                    max: Some(2),
                    is64: false,
                    shared: false,
                })
                .expect("the spectest memory is one page"),
            ),
        );
        let inst = ModuleInst {
            types: vec![],
            funcs: vec![],
            tables: vec![],
            memories: vec![],
            globals: vec![],
            elems: vec![],
            datas: vec![],
            tags: vec![],
            exports,
            type_ids: vec![],
        };
        self.threads[0]
            .ctx
            .registry
            .insert("spectest".into(), Rc::new(inst));
    }

    fn resolve_imports(&self, m: &Module) -> Result<Vec<ExternVal>, Reject> {
        let mut out = Vec::new();
        for imp in &m.imports {
            let Some(inst) = self.ctx().registry.get(&imp.module) else {
                return Err(Reject::Unlinkable(format!(
                    "unknown import {}.{}",
                    imp.module, imp.name
                )));
            };
            let Some(&v) = inst.exports.get(&imp.name) else {
                return Err(Reject::Unlinkable(format!(
                    "unknown import {}.{}",
                    imp.module, imp.name
                )));
            };
            out.push(v);
        }
        Ok(out)
    }

    /// Decodes or parses, validates and instantiates a `(module …)` form.
    fn build(
        &mut self,
        form: &Sexp,
        src: &str,
    ) -> Result<(Option<String>, Rc<ModuleInst>), Reject> {
        let (name, m) = module_of(form, src)?;
        validate(&m).map_err(|e| Reject::Invalid(e.message))?;
        let imports = self.resolve_imports(&m)?;
        let inst = self.store.instantiate(&m, &imports).map_err(|e| match e {
            InstantiateError::Unlinkable(s) => Reject::Unlinkable(s),
            InstantiateError::Trap(t) => Reject::Trap(t.0),
        })?;
        Ok((name, inst))
    }

    /// Validates and instantiates a module against the spectest host and registered modules.
    pub fn instantiate_module(&mut self, m: &Module) -> Result<Rc<ModuleInst>, String> {
        validate(m).map_err(|e| format!("invalid module: {}", e.message))?;
        let imports = self.resolve_imports(m).map_err(|r| r.describe())?;
        self.store.instantiate(m, &imports).map_err(|e| match e {
            InstantiateError::Unlinkable(s) => format!("can't link: {s}"),
            InstantiateError::Trap(t) => format!("trap while starting: {}", t.0),
        })
    }

    fn instance(&self, name: Option<&str>) -> Result<Rc<ModuleInst>, String> {
        match name {
            Some(n) => self
                .ctx()
                .named
                .get(n)
                .cloned()
                .ok_or_else(|| format!("unknown module ${n}")),
            None => self
                .ctx()
                .current
                .clone()
                .ok_or_else(|| "no module defined".to_string()),
        }
    }

    /// `(invoke $m? "name" args…)` or `(get $m? "name")`.
    fn action(&mut self, a: &Sexp) -> Result<Result<Vec<Value>, Trap>, String> {
        let l = a.list().ok_or("expected an action")?;
        let kind = l
            .first()
            .and_then(|h| h.atom())
            .ok_or("expected an action")?;
        let mut i = 1;
        let module = l.get(i).and_then(|s| s.id());
        if module.is_some() {
            i += 1;
        }
        let inst = self.instance(module)?;
        let name = l
            .get(i)
            .and_then(|s| s.string())
            .ok_or("expected an export name")?;
        let name = String::from_utf8(name.to_vec()).map_err(|_| "bad export name")?;
        let export = inst
            .exports
            .get(&name)
            .copied()
            .ok_or_else(|| format!("unknown export \"{name}\""))?;
        match (kind, export) {
            ("invoke", ExternVal::Func(f)) => {
                let mut args = Vec::new();
                for c in &l[i + 1..] {
                    args.push(const_value(c)?.ok_or("nan patterns are not arguments")?);
                }
                Ok(self.call(f, &args))
            }
            ("get", ExternVal::Global(g)) => Ok(Ok(vec![self.store.globals[g as usize].value])),
            _ => Err(format!("{kind} on a {} export", export.kind().name())),
        }
    }

    /// Runs every command in a script.
    pub fn run_script(&mut self, src: &str) -> FileResult {
        let mut res = FileResult::default();
        self.src = Rc::from(src);
        let cmds = match parse_sexps(src) {
            Ok(c) => c,
            Err(e) => {
                res.failed = 1;
                res.failures.push(Failure {
                    line: line_of(src, e.offset),
                    command: "script".into(),
                    message: e.message,
                });
                return res;
            }
        };
        // A script that is just module fields is one implicit module.
        if !cmds.is_empty() && !cmds.iter().all(|c| matches!(c.head(), Some(h) if h == "module" || h == "register" || h == "invoke" || h == "get" || h == "thread" || h == "wait" || h.starts_with("assert_"))) {
            let outcome = match parse_module_fields(&cmds) {
                Ok(m) => validate(&m).map_err(|e| e.message).map(|_| ()),
                Err(e) => Err(e.message),
            };
            match outcome {
                Ok(()) => res.passed += 1,
                Err(m) => {
                    res.failed += 1;
                    res.failures.push(Failure { line: 1, command: "module".into(), message: m });
                }
            }
            return res;
        }
        for c in &cmds {
            let head = c.head().unwrap_or("").to_string();
            let r = self.command(c, src);
            // Commands other threads ran meanwhile count too, in the order they ran.
            let side = std::mem::take(&mut self.side);
            for (offset, command, r) in side.into_iter().chain([(c.offset(), head, r)]) {
                match r {
                    Ok(()) => res.passed += 1,
                    Err(message) => {
                        res.failed += 1;
                        res.failures.push(Failure {
                            line: line_of(src, offset),
                            command,
                            message,
                        });
                    }
                }
            }
        }
        res
    }

    fn command(&mut self, c: &Sexp, src: &str) -> Result<(), String> {
        let l = c.list().ok_or("expected a command")?;
        let head = c.head().ok_or("expected a command")?;
        match head {
            "module" if l.get(1).and_then(|s| s.atom()) == Some("definition") => {
                let (name, m) = module_of(c, src).map_err(|r| r.describe())?;
                validate(&m).map_err(|e| Reject::Invalid(e.message).describe())?;
                let m = Rc::new(m);
                if let Some(n) = name {
                    self.ctx_mut().defs.insert(n, m.clone());
                }
                self.ctx_mut().defs.insert(String::new(), m);
                Ok(())
            }
            "module" if l.get(1).and_then(|s| s.atom()) == Some("instance") => {
                let ids: Vec<&str> = l[2..].iter().filter_map(|s| s.id()).collect();
                let (name, def) = match ids.as_slice() {
                    [i, d] => (Some(*i), *d),
                    [d] => (None, *d),
                    _ => (None, ""),
                };
                let m = self
                    .ctx()
                    .defs
                    .get(def)
                    .cloned()
                    .ok_or_else(|| format!("unknown module definition ${def}"))?;
                let inst = self.instantiate_module(&m)?;
                if let Some(n) = name {
                    self.ctx_mut().named.insert(n.to_string(), inst.clone());
                }
                self.ctx_mut().current = Some(inst);
                Ok(())
            }
            "module" => {
                let (name, inst) = self.build(c, src).map_err(|r| r.describe())?;
                if let Some(n) = name {
                    self.ctx_mut().named.insert(n, inst.clone());
                }
                self.ctx_mut().current = Some(inst);
                Ok(())
            }
            "register" => {
                let name = l
                    .get(1)
                    .and_then(|s| s.string())
                    .ok_or("register needs a name")?;
                let inst = self.instance(l.get(2).and_then(|s| s.id()))?;
                self.ctx_mut()
                    .registry
                    .insert(String::from_utf8_lossy(name).into_owned(), inst);
                Ok(())
            }
            "invoke" | "get" => match self.action(c)? {
                Ok(_) => Ok(()),
                Err(t) => Err(format!("unexpected trap: {}", t.0)),
            },
            "assert_return" => {
                let got = self
                    .action(l.get(1).ok_or("missing action")?)?
                    .map_err(|t| format!("unexpected trap: {}", t.0))?;
                let mut want = Vec::new();
                for e in &l[2..] {
                    want.push(expected(e)?);
                }
                if got.len() != want.len() {
                    return Err(format!(
                        "expected {} results, got {}",
                        want.len(),
                        got.len()
                    ));
                }
                for (g, w) in got.iter().zip(&want) {
                    if !w.accepts(g, &self.store) {
                        return Err(format!("expected {}, got {g}", w.describe()));
                    }
                }
                Ok(())
            }
            "assert_return_canonical_nan" | "assert_return_arithmetic_nan" => {
                let got = self
                    .action(l.get(1).ok_or("missing action")?)?
                    .map_err(|t| format!("unexpected trap: {}", t.0))?;
                let canonical = head.ends_with("canonical_nan");
                let ok = match got.as_slice() {
                    [Value::F32(b)] => {
                        if canonical {
                            float::is_canonical_nan32(*b)
                        } else {
                            float::is_arithmetic_nan32(*b)
                        }
                    }
                    [Value::F64(b)] => {
                        if canonical {
                            float::is_canonical_nan64(*b)
                        } else {
                            float::is_arithmetic_nan64(*b)
                        }
                    }
                    _ => false,
                };
                if ok {
                    Ok(())
                } else {
                    Err(format!(
                        "expected a {} NaN, got {}",
                        if canonical { "canonical" } else { "arithmetic" },
                        show(&got)
                    ))
                }
            }
            "assert_exception" => match self.action(l.get(1).ok_or("missing action")?)? {
                Err(t) if t.0 == crate::runtime::UNCAUGHT => Ok(()),
                Err(t) => Err(format!("expected an exception, got trap \"{}\"", t.0)),
                Ok(v) => Err(format!("expected an exception, got {}", show(&v))),
            },
            "assert_trap" | "assert_exhaustion" => {
                let target = l.get(1).ok_or("missing action")?;
                let expected = l
                    .get(2)
                    .and_then(|s| s.string())
                    .map(|s| String::from_utf8_lossy(s).into_owned())
                    .unwrap_or_default();
                let message = if target.is_form("module") {
                    match self.build(target, src) {
                        Ok(_) => return Err("expected a trap, but the module instantiated".into()),
                        Err(Reject::Trap(m)) => m,
                        Err(r) => return Err(format!("expected a trap, got {}", r.describe())),
                    }
                } else {
                    match self.action(target)? {
                        Ok(v) => {
                            return Err(format!("expected trap \"{expected}\", got {}", show(&v)))
                        }
                        Err(t) => t.0,
                    }
                };
                if message.starts_with(&expected) {
                    Ok(())
                } else {
                    Err(format!("expected trap \"{expected}\", got \"{message}\""))
                }
            }
            "assert_malformed" | "assert_invalid" | "assert_unlinkable" => {
                let target = l.get(1).ok_or("missing module")?;
                let outcome = self.build(target, src);
                match (head, outcome) {
                    ("assert_malformed", Err(Reject::Malformed(_))) => Ok(()),
                    ("assert_invalid", Err(Reject::Invalid(_))) => Ok(()),
                    ("assert_unlinkable", Err(Reject::Unlinkable(_))) => Ok(()),
                    (_, Ok(_)) => Err("the module was accepted".into()),
                    (_, Err(r)) => Err(format!("rejected at the wrong stage: {}", r.describe())),
                }
            }
            "thread" => {
                // (thread $T (shared (module $M))* command*): its own registry
                // (with spectest), seeing only the modules it shares by name.
                let name = l.get(1).and_then(|s| s.id()).ok_or("thread needs a name")?;
                let mut ctx = Ctx::default();
                if let Some(st) = self.threads[0].ctx.registry.get("spectest") {
                    ctx.registry.insert("spectest".into(), st.clone());
                }
                let mut i = 2;
                while let Some(sh) = l.get(i).filter(|s| s.is_form("shared")) {
                    for m in &sh.list().unwrap()[1..] {
                        let id = m
                            .list()
                            .and_then(|l| l.get(1))
                            .and_then(|s| s.id())
                            .ok_or("expected (module $name)")?;
                        let inst = self.instance(Some(id))?;
                        ctx.named.insert(id.to_string(), inst);
                    }
                    i += 1;
                }
                let index = self.threads.len();
                self.threads.push(ScriptThread {
                    ctx,
                    cmds: l[i..].to_vec(),
                    next: 0,
                    busy: false,
                });
                self.ctx_mut().children.insert(name.to_string(), index);
                Ok(())
            }
            "wait" => {
                let name = l.get(1).and_then(|s| s.id()).ok_or("wait needs a thread")?;
                let &t = self
                    .ctx()
                    .children
                    .get(name)
                    .ok_or_else(|| format!("unknown thread ${name}"))?;
                while !self.threads[t].done() {
                    self.tick();
                }
                Ok(())
            }
            other => Err(format!("unknown command {other}")),
        }
    }
}

fn show(v: &[Value]) -> String {
    if v.is_empty() {
        "no results".into()
    } else {
        v.iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn line_of(src: &str, offset: usize) -> usize {
    src[..offset.min(src.len())]
        .bytes()
        .filter(|&b| b == b'\n')
        .count()
        + 1
}

/// `(module $id? …)`, `(module $id? binary "…"*)` or `(module $id? quote "…"*)` to a Module.
fn module_of(form: &Sexp, src: &str) -> Result<(Option<String>, Module), Reject> {
    let l = form
        .list()
        .ok_or_else(|| Reject::Malformed("expected a module".into()))?;
    // `(module definition …)` is a module like any other here.
    let mut i = if l.get(1).and_then(|s| s.atom()) == Some("definition") {
        2
    } else {
        1
    };
    let name = l.get(i).and_then(|s| s.id()).map(String::from);
    if name.is_some() {
        i += 1;
    }
    let concat = |items: &[Sexp]| -> Result<Vec<u8>, Reject> {
        let mut out = Vec::new();
        for s in items {
            out.extend_from_slice(
                s.string()
                    .ok_or_else(|| Reject::Malformed("expected a string".into()))?,
            );
        }
        Ok(out)
    };
    let m = match l.get(i).and_then(|s| s.atom()) {
        Some("binary") => {
            binary::decode(&concat(&l[i + 1..])?).map_err(|e| Reject::Malformed(e.message))?
        }
        Some("quote") => {
            let text = String::from_utf8(concat(&l[i + 1..])?)
                .map_err(|_| Reject::Malformed("malformed UTF-8 encoding".into()))?;
            parse_module_text(&text).map_err(|e| Reject::Malformed(e.message))?
        }
        _ => {
            let _ = src;
            parse_module_fields(&l[i..]).map_err(|e| Reject::Malformed(e.message))?
        }
    };
    Ok((name, m))
}

/// `(i32.const 1)` etc. `Ok(None)` is a NaN pattern that matches any NaN of that type.
fn const_value(s: &Sexp) -> Result<Option<Value>, String> {
    Ok(match expected(s)? {
        Expected::Exact(v) => Some(v),
        _ => None,
    })
}

/// What a result must be: a value, or (2.0 result patterns) a kind of NaN or any function reference.
enum Expected {
    Exact(Value),
    CanonicalNan(bool),
    ArithmeticNan(bool),
    AnyFuncRef,
    AnyNull,
    /// `(ref.struct)`, `(ref.array)`, `(ref.i31)`, `(ref.eq)`, `(ref.any)`,
    /// `(ref.extern)`: any non-null reference of that heap type.
    Kind(HeapType),
    /// A vector, lane by lane (`w`-bit lanes): a float lane may be a NaN pattern.
    Lanes(u32, Vec<LanePat>),
    /// `(either r1 r2 …)`: any one of them (relaxed SIMD's allowed results).
    Either(Vec<Expected>),
}

enum LanePat {
    Bits(u64),
    CanonicalNan,
    ArithmeticNan,
}

impl Expected {
    fn accepts(&self, v: &Value, store: &Store) -> bool {
        match (self, v) {
            // A null's hierarchy is fixed by validation; any null will do.
            (Expected::Exact(w), g) if w.is_null() => g.is_null(),
            (Expected::Exact(w), g) => w == g,
            (Expected::Kind(h), g) => {
                !g.is_null()
                    && store.ref_matches(
                        *g,
                        RefType {
                            nullable: false,
                            heap: *h,
                        },
                    )
            }
            (Expected::CanonicalNan(false), Value::F32(b)) => float::is_canonical_nan32(*b),
            (Expected::CanonicalNan(true), Value::F64(b)) => float::is_canonical_nan64(*b),
            (Expected::ArithmeticNan(false), Value::F32(b)) => float::is_arithmetic_nan32(*b),
            (Expected::ArithmeticNan(true), Value::F64(b)) => float::is_arithmetic_nan64(*b),
            (Expected::AnyFuncRef, Value::FuncRef(Some(_))) => true,
            (Expected::AnyNull, v) => v.is_null(),
            (Expected::Either(es), g) => es.iter().any(|e| e.accepts(g, store)),
            (Expected::Lanes(w, pats), Value::V128(v)) => pats.iter().enumerate().all(|(i, p)| {
                let x = crate::simd::lane(v, *w, i);
                match (p, w) {
                    (LanePat::Bits(b), _) => x == *b,
                    (LanePat::CanonicalNan, 32) => float::is_canonical_nan32(x as u32),
                    (LanePat::CanonicalNan, _) => float::is_canonical_nan64(x),
                    (LanePat::ArithmeticNan, 32) => float::is_arithmetic_nan32(x as u32),
                    (LanePat::ArithmeticNan, _) => float::is_arithmetic_nan64(x),
                }
            }),
            _ => false,
        }
    }

    fn describe(&self) -> String {
        match self {
            Expected::Exact(v) => v.to_string(),
            Expected::CanonicalNan(d) => {
                format!("{}:nan:canonical", if *d { "f64" } else { "f32" })
            }
            Expected::ArithmeticNan(d) => {
                format!("{}:nan:arithmetic", if *d { "f64" } else { "f32" })
            }
            Expected::AnyFuncRef => "ref.func".into(),
            Expected::AnyNull => "ref.null".into(),
            Expected::Kind(h) => format!("ref.{h}"),
            Expected::Lanes(w, pats) => {
                let l: Vec<String> = pats
                    .iter()
                    .map(|p| match p {
                        LanePat::Bits(b) => format!("{b:#x}"),
                        LanePat::CanonicalNan => "nan:canonical".into(),
                        LanePat::ArithmeticNan => "nan:arithmetic".into(),
                    })
                    .collect();
                format!("v128 ({w}-bit lanes) {}", l.join(" "))
            }
            Expected::Either(es) => {
                let l: Vec<String> = es.iter().map(|e| e.describe()).collect();
                format!("either {}", l.join(" | "))
            }
        }
    }
}

fn expected(s: &Sexp) -> Result<Expected, String> {
    let l = s.list().ok_or("expected a constant")?;
    let op = l
        .first()
        .and_then(|h| h.atom())
        .ok_or("expected a constant")?;
    if op == "either" {
        return Ok(Expected::Either(
            l[1..].iter().map(expected).collect::<Result<_, _>>()?,
        ));
    }
    let arg = l.get(1);
    let text = || -> Result<&str, String> {
        match arg {
            Some(Sexp::Tok(Tok::Atom(a), _)) => Ok(a.as_str()),
            _ => Err("expected a number".into()),
        }
    };
    Ok(Expected::Exact(match op {
        "i32.const" => Value::I32(parse_int(text()?, 32)? as u32 as i32),
        "i64.const" => Value::I64(parse_int(text()?, 64)? as i64),
        "f32.const" | "f64.const" => {
            let double = op == "f64.const";
            match text()? {
                "nan:canonical" => return Ok(Expected::CanonicalNan(double)),
                "nan:arithmetic" => return Ok(Expected::ArithmeticNan(double)),
                t if double => {
                    Value::F64(float::parse(t, float::F64).map_err(|e| format!("{e:?}"))?)
                }
                t => Value::F32(float::parse(t, float::F32).map_err(|e| format!("{e:?}"))? as u32),
            }
        }
        // `(ref.null)` alone, as a result: any null reference.
        "ref.null" if arg.is_none() => return Ok(Expected::AnyNull),
        "ref.null" => match arg
            .and_then(|a| a.atom())
            .and_then(|a| HeapType::from_name(a.strip_suffix("ref").unwrap_or(a)))
        {
            Some(h) => Value::null(h),
            None => return Err("expected a heap type".into()),
        },
        "ref.extern" if arg.is_none() => return Ok(Expected::Kind(HeapType::Extern)),
        "ref.extern" => Value::ExternRef(Some(parse_int(text()?, 32)? as u32)),
        "ref.host" => Value::AnyRef(Some(parse_int(text()?, 32)? as u32 | HOST_TAG)),
        "ref.struct" | "ref.array" | "ref.i31" | "ref.eq" | "ref.any" if arg.is_none() => {
            return Ok(Expected::Kind(HeapType::from_name(&op[4..]).unwrap()))
        }
        "ref.func" if arg.is_none() => return Ok(Expected::AnyFuncRef),
        "v128.const" => {
            let shape = arg.and_then(|a| a.atom()).ok_or("expected a shape")?;
            let (w, is_float) = crate::simd::shape_width(shape).ok_or("unknown shape")?;
            let n = (128 / w) as usize;
            if l.len() != 2 + n {
                return Err("wrong number of lane literals".into());
            }
            let mut pats = Vec::with_capacity(n);
            for x in &l[2..] {
                let t = x.atom().ok_or("expected a lane")?;
                pats.push(match t {
                    "nan:canonical" if is_float => LanePat::CanonicalNan,
                    "nan:arithmetic" if is_float => LanePat::ArithmeticNan,
                    t if is_float => {
                        let fmt = if w == 32 { float::F32 } else { float::F64 };
                        LanePat::Bits(float::parse(t, fmt).map_err(|e| format!("{e:?}"))?)
                    }
                    t => LanePat::Bits(
                        parse_int(t, w)? & if w == 64 { u64::MAX } else { (1 << w) - 1 },
                    ),
                });
            }
            if pats.iter().all(|p| matches!(p, LanePat::Bits(_))) {
                let bits: Vec<u64> = pats
                    .iter()
                    .map(|p| match p {
                        LanePat::Bits(b) => *b,
                        _ => 0,
                    })
                    .collect();
                Value::V128(crate::simd::build(w, |i| bits[i]))
            } else {
                return Ok(Expected::Lanes(w, pats));
            }
        }
        _ => return Err(format!("unknown constant {op}")),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_a_small_script() {
        let src = r#"
(module
  (func (export "add") (param i32 i32) (result i32) (i32.add (local.get 0) (local.get 1)))
  (func (export "div") (param i32 i32) (result i32) (i32.div_s (local.get 0) (local.get 1)))
  (func (export "fac") (param i64) (result i64)
    (if (result i64) (i64.eqz (local.get 0))
      (then (i64.const 1))
      (else (i64.mul (local.get 0) (call 2 (i64.sub (local.get 0) (i64.const 1)))))))
  (func (export "loop") (result i32) (call 3))
  (global (export "g") i32 (i32.const 42))
)
(assert_return (invoke "add" (i32.const 1) (i32.const 2)) (i32.const 3))
(assert_return (invoke "fac" (i64.const 20)) (i64.const 2432902008176640000))
(assert_trap (invoke "div" (i32.const 1) (i32.const 0)) "integer divide by zero")
(assert_exhaustion (invoke "loop") "call stack exhausted")
(assert_return (get "g") (i32.const 42))
(assert_invalid (module (func (result i32) (i64.const 0))) "type mismatch")
(assert_malformed (module quote "(func i32.nope)") "unknown operator")
(assert_malformed (module binary "\00asm\02\00\00\00") "unknown binary version")
(assert_unlinkable (module (import "spectest" "nope" (func))) "unknown import")
(module $M (func (export "f") (result i32) (i32.const 7)))
(register "M" $M)
(module (import "M" "f" (func $f (result i32))) (func (export "g") (result i32) (call $f)))
(assert_return (invoke "g") (i32.const 7))
(assert_return_canonical_nan (invoke $M "f"))
"#;
        let mut r = Runner::new();
        let res = r.run_script(src);
        assert_eq!(res.passed, 14, "{:#?}", res.failures);
        assert_eq!(res.failed, 1);
        assert_eq!(res.failures[0].command, "assert_return_canonical_nan");
    }

    #[test]
    fn gc_structs_arrays_and_casts() {
        let src = r#"
(module
  (rec (type $node (sub (struct (field $v i32) (field $next (ref null $node))))))
  (type $leaf (sub final $node (struct (field $v i32) (field $next (ref null $node)) (field i8))))
  (type $bytes (array (mut i8)))
  (func (export "sum") (result i32)
    (local $n (ref null $node)) (local $s i32)
    (local.set $n (struct.new $node (i32.const 1)
      (struct.new $leaf (i32.const 2) (ref.null $node) (i32.const 300))))
    (block $done
      (loop $l
        (br_if $done (ref.is_null (local.get $n)))
        (local.set $s (i32.add (local.get $s) (struct.get $node $v (local.get $n))))
        (local.set $n (struct.get $node $next (local.get $n)))
        (br $l)))
    (local.get $s))
  (func (export "packed") (result i32)
    (local $a (ref null $bytes))
    (local.set $a (array.new $bytes (i32.const 255) (i32.const 3)))
    (array.set $bytes (local.get $a) (i32.const 1) (i32.const 7))
    (i32.add (array.get_s $bytes (local.get $a) (i32.const 0))
             (i32.add (array.get_u $bytes (local.get $a) (i32.const 0)) (array.len (local.get $a)))))
  (func (export "is-leaf") (result i32)
    (ref.test (ref $leaf) (struct.new_default $leaf)))
  (func (export "leaf") (result anyref)
    (struct.new_default $leaf))
  (func (export "bad") (result i32)
    (struct.get $leaf 0 (ref.cast (ref $leaf) (ref.i31 (i32.const 5)))))
)
(assert_return (invoke "sum") (i32.const 3))
(assert_return (invoke "packed") (i32.const 257))
(assert_return (invoke "is-leaf") (i32.const 1))
(assert_return (invoke "leaf") (ref.struct))
(assert_trap (invoke "bad") "cast failure")
"#;
        let res = Runner::new().run_script(src);
        assert_eq!(res.passed, 6, "{:#?}", res.failures);
        assert_eq!(res.failed, 0);
    }

    #[test]
    fn the_collector_frees_garbage_and_keeps_what_is_live() {
        // Builds a 100-node list in a global, then makes 200,000 short-lived
        // objects (each holding a 10-element array), then sums the list.
        let src = r#"
(module
  (type $node (struct (field $v i32) (field $next (ref null $node))))
  (type $junk (array (mut i32)))
  (global $list (mut (ref null $node)) (ref.null $node))
  (func (export "run") (result i32)
    (local $i i32) (local $n (ref null $node)) (local $s i32) (local $keep (ref null $junk))
    (loop $build
      (global.set $list (struct.new $node (local.get $i) (global.get $list)))
      (br_if $build (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 100))))
    (local.set $keep (array.new $junk (i32.const 7) (i32.const 3)))
    (local.set $i (i32.const 0))
    (loop $churn
      (drop (struct.new $node (local.get $i)
        (struct.new $node (array.len (array.new $junk (i32.const 0) (i32.const 10))) (ref.null $node))))
      (br_if $churn (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 100000))))
    (local.set $n (global.get $list))
    (block $done
      (loop $sum
        (br_if $done (ref.is_null (local.get $n)))
        (local.set $s (i32.add (local.get $s) (struct.get $node $v (local.get $n))))
        (local.set $n (struct.get $node $next (local.get $n)))
        (br $sum)))
    (i32.add (local.get $s) (array.get $junk (local.get $keep) (i32.const 2))))
)
(assert_return (invoke "run") (i32.const 4957))
"#;
        let mut r = Runner::new();
        let res = r.run_script(src);
        assert_eq!(res.passed, 2, "{:#?}", res.failures);
        let gc = r.store.gc;
        assert!(gc.collections > 10, "{gc:?}");
        assert!(
            r.store.heap.len() < 4 * crate::runtime::GC_MIN,
            "heap grew to {}",
            r.store.heap.len()
        );
    }

    #[test]
    fn exceptions_unwind_through_calls() {
        let src = r#"
(module
  (tag $e (param i32))
  (tag $other)
  (func $deep (param i32) (if (local.get 0) (then (throw $e (local.get 0)))))
  (func (export "catch") (param i32) (result i32)
    (block $h (result i32)
      (block $o
        (try_table (catch $other $o) (catch $e $h) (call $deep (local.get 0))))
      (i32.const -1)))
  (func (export "rethrow") (result i32)
    (block $h (result i32)
      (try_table (catch $e $h)
        (block $r (result exnref)
          (try_table (catch_all_ref $r) (throw $e (i32.const 9)))
          (unreachable))
        (throw_ref))
      (i32.const -1)))
  (func (export "escape") (throw $other))
)
(assert_return (invoke "catch" (i32.const 5)) (i32.const 5))
(assert_return (invoke "catch" (i32.const 0)) (i32.const -1))
(assert_return (invoke "rethrow") (i32.const 9))
(assert_exception (invoke "escape"))
"#;
        let res = Runner::new().run_script(src);
        assert_eq!(res.passed, 5, "{:#?}", res.failures);
        assert_eq!(res.failed, 0);
    }
}
