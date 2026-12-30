//! DEX interpreter for NyawitDroid (Fase 0 embryo -> Fase 2).
//!
//! Fase 2 additions over the Fase 0 subset:
//! - **Multi-DEX classloader**: a framework DEX (`java.*` written in Java,
//!   ADR-2) plus app DEX(es); method/field/string resolution is relative
//!   to the DEX containing the executing code (frame `dex_index`).
//! - **Exception execution**: `throw`, host-materialized exceptions
//!   (divide-by-zero, null deref, bounds, …) unwind frames through
//!   DEX try/catch tables (including catch-all/finally), delivered to
//!   the handler by `move-exception`.
//! - **Class initialization**: `<clinit>` frames run on first active use
//!   (static field access, `new-instance`, `invoke-static`), superclass
//!   first, with same-thread recursion protection.
//! - **GC**: mark-sweep over all thread stacks + statics, run at step
//!   boundaries when the heap crosses a threshold (later: concurrent).
//! - **Threads**: cooperative scheduler over real thread objects/stacks.
//!   `Thread.start` registers a runnable stack; `yield`/`sleep`/`join`
//!   switch stacks. This models semantics for the app ladder; true
//!   parallel OS threads sharing the heap are a later phase.
//!
//! Host stubs remain as the fallback for `native` methods declared by
//! the framework and for single-DEX execution without a framework.
//! Not yet: monitors, invokedynamic, reflection beyond `Class` basics,
//! true parallel threads, JIT (see plan Fase 6).

pub mod jit;

use dex::{slot_width, DexFile, MethodRef};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    /// Heap reference; 0 is null.
    Ref(u32),
}

impl Default for Value {
    fn default() -> Self {
        Value::Int(0)
    }
}

#[derive(Debug)]
pub enum HeapObject {
    /// Legacy single-DEX string representation (used when no framework
    /// `java.lang.String` class is loaded).
    Str(String),
    /// Legacy single-DEX StringBuilder representation (see `Str`).
    StringBuilder(String),
    PrintStream,
    Class(String),
    Instance {
        class: String,
        fields: Vec<Value>,
    },
    Array {
        component: String,
        elems: Vec<Value>,
    },
}

impl HeapObject {
    fn descriptor(&self) -> String {
        match self {
            HeapObject::Str(_) => "Ljava/lang/String;".to_owned(),
            HeapObject::StringBuilder(_) => "Ljava/lang/StringBuilder;".to_owned(),
            HeapObject::PrintStream => "Ljava/io/PrintStream;".to_owned(),
            HeapObject::Class(_) => "Ljava/lang/Class;".to_owned(),
            HeapObject::Instance { class, .. } => class.clone(),
            HeapObject::Array { component, .. } => component.clone(),
        }
    }
}

#[derive(Debug)]
pub enum VmError {
    Dex(dex::DexError),
    InvalidIndex {
        what: &'static str,
        index: u32,
    },
    RegisterOutOfBounds {
        reg: u16,
        len: usize,
    },
    NullPointer {
        op: &'static str,
    },
    UnsupportedOpcode {
        op: u8,
        pc: usize,
    },
    UnsupportedMethod {
        class: String,
        name: String,
        signature: String,
    },
    UnsupportedField(String),
    EntryNotFound(String),
    ClassNotFound(String),
    TypeMismatch {
        expected: &'static str,
        found: String,
    },
    Arithmetic(&'static str),
    ArrayAccess {
        index: i32,
        len: usize,
    },
    ClassCast {
        found: String,
    },
    NegativeArraySize,
    /// A Java-level exception object to be unwound through handlers.
    Thrown(Value),
    FallOffEnd {
        method: String,
    },
    StepLimitExceeded,
    InvalidState(&'static str),
    UncaughtException(String),
    Io(String),
    /// Native (Fase 5) execution failed: ELF load/relocate/call.
    Native(String),
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VmError::Dex(e) => write!(f, "{e}"),
            VmError::InvalidIndex { what, index } => write!(f, "invalid {what} index {index}"),
            VmError::RegisterOutOfBounds { reg, len } => {
                write!(
                    f,
                    "register v{reg} out of bounds (frame has {len} registers)"
                )
            }
            VmError::NullPointer { op } => write!(f, "null pointer dereference in {op}"),
            VmError::UnsupportedOpcode { op, pc } => {
                write!(f, "unsupported opcode {op:#04x} at pc {pc}")
            }
            VmError::UnsupportedMethod {
                class,
                name,
                signature,
            } => {
                write!(f, "unsupported method {class}->{name}{signature}")
            }
            VmError::UnsupportedField(field) => write!(f, "unsupported field {field}"),
            VmError::EntryNotFound(c) => write!(f, "entry point main not found in {c}"),
            VmError::ClassNotFound(c) => write!(f, "class not found: {c}"),
            VmError::TypeMismatch { expected, found } => {
                write!(f, "type mismatch: expected {expected}, found {found}")
            }
            VmError::Arithmetic(w) => write!(f, "arithmetic exception: {w}"),
            VmError::ArrayAccess { index, len } => {
                write!(f, "array index {index} out of bounds for length {len}")
            }
            VmError::ClassCast { found } => write!(f, "class cast failed for {found}"),
            VmError::NegativeArraySize => write!(f, "negative array size"),
            VmError::Thrown(_) => write!(f, "thrown Java exception"),
            VmError::FallOffEnd { method } => write!(f, "execution fell off the end of {method}"),
            VmError::StepLimitExceeded => write!(f, "step limit exceeded (possible infinite loop)"),
            VmError::InvalidState(w) => write!(f, "invalid VM state: {w}"),
            VmError::UncaughtException(what) => write!(f, "uncaught exception: {what}"),
            VmError::Io(e) => write!(f, "host IO error: {e}"),
            VmError::Native(what) => write!(f, "native execution failed: {what}"),
        }
    }
}

impl std::error::Error for VmError {}

impl From<dex::DexError> for VmError {
    fn from(e: dex::DexError) -> Self {
        VmError::Dex(e)
    }
}

type Result<T> = std::result::Result<T, VmError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GcStats {
    pub before: usize,
    pub after: usize,
    pub reclaimed: usize,
}

fn value_kind(v: Value) -> &'static str {
    match v {
        Value::Int(_) => "int",
        Value::Long(_) => "long",
        Value::Float(_) => "float",
        Value::Double(_) => "double",
        Value::Ref(_) => "ref",
    }
}

fn as_i32(v: Value) -> Result<i32> {
    match v {
        Value::Int(i) => Ok(i),
        Value::Long(l) => Ok(l as i32),
        Value::Float(f) => Ok(f as i32),
        Value::Double(d) => Ok(d as i32),
        Value::Ref(0) => Ok(0),
        other => Err(VmError::TypeMismatch {
            expected: "int",
            found: value_kind(other).to_owned(),
        }),
    }
}

fn as_i64(v: Value) -> Result<i64> {
    match v {
        Value::Int(i) => Ok(i64::from(i)),
        Value::Long(l) => Ok(l),
        Value::Float(f) => Ok(f as i64),
        Value::Double(d) => Ok(d as i64),
        Value::Ref(0) => Ok(0),
        other => Err(VmError::TypeMismatch {
            expected: "long",
            found: value_kind(other).to_owned(),
        }),
    }
}

/// Registers hold raw bit patterns: a float lives in an Int slot as
/// its IEEE bits, a double in a Long slot. Readers reinterpret the
/// bits (producers store bits), matching DEX's untyped registers.
/// Numeric conversions (int-to-float etc.) convert explicitly.
fn as_f32(v: Value) -> Result<f32> {
    match v {
        Value::Float(f) => Ok(f),
        Value::Int(i) => Ok(f32::from_bits(i as u32)),
        Value::Long(l) => Ok(f32::from_bits(l as u32)),
        Value::Double(d) => Ok(d as f32),
        other => Err(VmError::TypeMismatch {
            expected: "float",
            found: value_kind(other).to_owned(),
        }),
    }
}

fn as_f64(v: Value) -> Result<f64> {
    match v {
        Value::Double(d) => Ok(d),
        Value::Long(l) => Ok(f64::from_bits(l as u64)),
        Value::Float(f) => Ok(f64::from(f)),
        Value::Int(i) => Ok(f64::from(i)), // legacy numeric fallback; doubles live in Long slots
        other => Err(VmError::TypeMismatch {
            expected: "double",
            found: value_kind(other).to_owned(),
        }),
    }
}

fn as_ref(v: Value) -> Result<u32> {
    match v {
        Value::Ref(r) => Ok(r),
        other => Err(VmError::TypeMismatch {
            expected: "ref",
            found: value_kind(other).to_owned(),
        }),
    }
}

fn default_for_type(desc: &str) -> Value {
    match desc {
        // F/D defaults are the bit patterns of 0.0f/0.0 in Int/Long slots.
        "J" | "D" => Value::Long(0),
        "Z" | "B" | "C" | "S" | "I" | "F" => Value::Int(0),
        _ => Value::Ref(0),
    }
}

fn values_equal(a: Value, b: Value) -> bool {
    match (a, b) {
        (Value::Ref(x), Value::Ref(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Long(x), Value::Long(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Double(x), Value::Double(y)) => x == y,
        _ => matches!(
            (a, b),
            (Value::Ref(0), Value::Int(0)) | (Value::Int(0), Value::Ref(0))
        ),
    }
}

fn int_binop(kind: u8, a: i32, b: i32) -> Result<i32> {
    Ok(match kind {
        0 => a.wrapping_add(b),
        1 => a.wrapping_sub(b),
        2 => a.wrapping_mul(b),
        3 => a
            .checked_div(b)
            .ok_or(VmError::Arithmetic("integer divide by zero"))?,
        4 => a
            .checked_rem(b)
            .ok_or(VmError::Arithmetic("integer divide by zero"))?,
        5 => a & b,
        6 => a | b,
        7 => a ^ b,
        8 => a.wrapping_shl((b & 31) as u32),
        9 => a.wrapping_shr((b & 31) as u32),
        10 => ((a as u32) >> ((b & 31) as u32)) as i32,
        _ => return Err(VmError::InvalidState("bad int binop kind")),
    })
}

fn long_binop(kind: u8, a: i64, b: i64) -> Result<i64> {
    Ok(match kind {
        0 => a.wrapping_add(b),
        1 => a.wrapping_sub(b),
        2 => a.wrapping_mul(b),
        3 => a
            .checked_div(b)
            .ok_or(VmError::Arithmetic("long divide by zero"))?,
        4 => a
            .checked_rem(b)
            .ok_or(VmError::Arithmetic("long divide by zero"))?,
        5 => a & b,
        6 => a | b,
        7 => a ^ b,
        8 => a.wrapping_shl((b & 63) as u32),
        9 => a.wrapping_shr((b & 63) as u32),
        10 => ((a as u64) >> ((b & 63) as u32)) as i64,
        _ => return Err(VmError::InvalidState("bad long binop kind")),
    })
}

/// Java-style `Double.toString` formatting for the common cases
/// (integral values gain a trailing `.0`; `NaN`/`Infinity` spelled out).
fn java_f64_to_string(v: f64) -> String {
    if v.is_nan() {
        return "NaN".to_owned();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

fn java_f32_to_string(v: f32) -> String {
    if v.is_nan() {
        return "NaN".to_owned();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

/// `Ljava/lang/String;` -> `java.lang.String` (arrays keep descriptor form).
fn binary_name(desc: &str) -> String {
    if desc.starts_with('[') {
        return desc.to_owned();
    }
    desc.trim_start_matches('L')
        .trim_end_matches(';')
        .replace('/', ".")
}

/// Inverse of `binary_name` for ordinary class names.
fn descriptor_from_binary(name: &str) -> String {
    if name.starts_with('[') {
        return name.to_owned();
    }
    format!("L{};", name.replace('.', "/"))
}

fn decode_utf16_units(units: &[u16]) -> String {
    let mut s = String::new();
    let mut i = 0usize;
    while i < units.len() {
        let u = units[i] as u32;
        if (0xd800..0xdc00).contains(&u)
            && i + 1 < units.len()
            && (0xdc00..0xe000).contains(&(units[i + 1] as u32))
        {
            let cp = 0x1_0000 + (((u - 0xd800) << 10) | (units[i + 1] as u32 - 0xdc00));
            s.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
            i += 2;
        } else {
            s.push(char::from_u32(u).unwrap_or('\u{fffd}'));
            i += 1;
        }
    }
    s
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum FrameKind {
    Normal,
    Clinit(String),
}

struct Frame {
    dex_index: usize,
    class: String,
    name: String,
    code: Rc<dex::CodeItem>,
    registers: Vec<Value>,
    pc: usize,
    /// Caller pc to resume at when this frame returns. For the caller
    /// frame itself, `pc` stays on the invoke instruction while the
    /// callee runs (so exception try-ranges see the invoke pc).
    resume_pc: usize,
    pending: Option<Value>,
    pending_exception: Option<Value>,
    kind: FrameKind,
}

struct NewFrame {
    dex_index: usize,
    class: String,
    name: String,
    code: dex::CodeItem,
    args: Vec<Value>,
    effective_types: Vec<String>,
    resume_pc: usize,
    kind: FrameKind,
}

fn debug_enabled() -> bool {
    static DEBUG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *DEBUG.get_or_init(|| std::env::var_os("NYAWIT_DEBUG").is_some())
}

fn kind_name(kind: InvokeKind) -> &'static str {
    match kind {
        InvokeKind::Static => "static",
        InvokeKind::Direct => "direct",
        InvokeKind::Virtual => "virtual",
        InvokeKind::Super => "super",
        InvokeKind::Interface => "interface",
    }
}

enum Flow {
    Continue(usize),
    Pushed,
    Return(Option<Value>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InvokeKind {
    Static,
    Direct,
    Virtual,
    Super,
    Interface,
}

#[derive(Debug, Clone, PartialEq)]
enum ThrStatus {
    Runnable,
    Sleeping { until: Instant },
    BlockedOnJoin(usize),
    Finished,
}

struct VmThread {
    frames: Vec<Frame>,
    status: ThrStatus,
    object_ref: Option<u32>,
    error: Option<String>,
}

enum ThrAction {
    Yield,
    Sleep(Instant),
    Join(usize),
}

#[derive(Clone, Copy)]
enum StopMode {
    AllDone,
    /// Stop when the given thread's frame count drops to `depth`
    /// (used by host-initiated calls such as Activity.onCreate).
    FrameDone {
        thread: usize,
        depth: usize,
    },
}

enum InitNeed {
    Ready,
    MarkInitialized(String),
    Push {
        dex_index: usize,
        class: String,
        code: dex::CodeItem,
    },
}

pub struct Vm<W: Write> {
    dexes: Vec<DexFile>,
    heap: Vec<HeapObject>,
    out: W,
    statics: HashMap<(String, String, String), Value>,
    threads: Vec<VmThread>,
    current: usize,
    thread_action: Option<ThrAction>,
    thread_refs: HashMap<u32, usize>,
    initialized: HashSet<String>,
    initializing: HashSet<String>,
    print_stream_ref: u32,
    file_outputs: HashMap<i32, Box<dyn Write>>,
    file_inputs: HashMap<i32, Box<dyn Read>>,
    next_fd: i32,
    /// Current Canvas target while the engine draws a frame (Fase 3).
    framebuffer: Option<gfx::Framebuffer>,
    /// APK whose resources/drawables backing Context.getResources (Fase 3).
    apk_archive: Option<apk::ApkArchive>,
    activity_finished: bool,
    invalidated: bool,
    start: Instant,
    gc_collections: u64,
    gc_reclaimed: u64,
    /// Safety budget against infinite loops in malformed/hostile code.
    pub step_limit: u64,
    /// Collect when the heap (objects) reaches this size, checked at
    /// step boundaries (never mid-instruction, so local refs stay valid).
    pub gc_threshold: usize,
    /// Names reported by System.loadLibrary (Fase 5 groundwork).
    pub loaded_libraries: Vec<String>,
    /// Host-registered JNI/native overrides keyed by "class|name|sig".
    native_handlers: HashMap<String, NativeHandler>,
    /// Host-held object references pinned and remapped across compacting GC sweeps.
    host_handles: HashMap<u64, u32>,
    next_host_handle: u64,
    /// Fase 5: loaded native `.so` images + symbol resolver (JNI bridge).
    native_executor: ndk::NativeExecutor,
}

type NativeHandler = std::rc::Rc<dyn Fn(&[Value]) -> Result<Option<Value>>>;

impl<W: Write> Vm<W> {
    pub fn new(dex: DexFile, out: W) -> Self {
        Self::new_with_dexes(vec![dex], out)
    }

    /// Load several DEX files as one classloader. Search order is the
    /// order given (callers pass the framework DEX first, then app).
    pub fn new_with_dexes(dexes: Vec<DexFile>, out: W) -> Self {
        Vm {
            dexes,
            heap: vec![HeapObject::PrintStream],
            out,
            statics: HashMap::new(),
            threads: vec![VmThread {
                frames: Vec::new(),
                status: ThrStatus::Runnable,
                object_ref: None,
                error: None,
            }],
            current: 0,
            thread_action: None,
            thread_refs: HashMap::new(),
            initialized: HashSet::new(),
            initializing: HashSet::new(),
            print_stream_ref: 1,
            file_outputs: HashMap::new(),
            file_inputs: HashMap::new(),
            next_fd: 3,
            framebuffer: None,
            apk_archive: None,
            activity_finished: false,
            invalidated: false,
            start: Instant::now(),
            gc_collections: 0,
            gc_reclaimed: 0,
            step_limit: 100_000_000,
            gc_threshold: 4096,
            loaded_libraries: Vec::new(),
            native_handlers: HashMap::new(),
            host_handles: HashMap::new(),
            next_host_handle: 1,
            native_executor: ndk::NativeExecutor::new(),
        }
    }

    /// Primary (first) DEX. Prefer `new_with_dexes` ordering awareness
    /// in new code; this remains for Fase 0/1 callers.
    pub fn dex(&self) -> &DexFile {
        &self.dexes[0]
    }

    pub fn into_writer(self) -> W {
        self.out
    }

    pub fn heap_len(&self) -> usize {
        self.heap.len()
    }

    pub fn gc_collections(&self) -> u64 {
        self.gc_collections
    }

    pub fn gc_reclaimed(&self) -> u64 {
        self.gc_reclaimed
    }

    // ---------- main entry / scheduler loop ----------

    /// Run `Class.main(String[])` found across the loaded DEX files.
    pub fn run_main(&mut self, class_desc: &str) -> Result<()> {
        if self.find_class_any(class_desc).is_none() {
            return Err(VmError::ClassNotFound(class_desc.to_owned()));
        }
        let sig = "([Ljava/lang/String;)V";
        let (dex_index, _defining, code_opt) = self
            .find_method_entry(class_desc, "main", sig)
            .ok_or_else(|| VmError::EntryNotFound(class_desc.to_owned()))?;
        let code = code_opt.ok_or_else(|| VmError::EntryNotFound(class_desc.to_owned()))?;

        if self.threads.is_empty() {
            self.threads.push(VmThread {
                frames: Vec::new(),
                status: ThrStatus::Runnable,
                object_ref: None,
                error: None,
            });
            self.current = 0;
        }
        let args_ref = self.alloc(HeapObject::Array {
            component: "[Ljava/lang/String;".to_owned(),
            elems: Vec::new(),
        });
        self.push_frame_to(
            0,
            NewFrame {
                dex_index,
                class: class_desc.to_owned(),
                name: "main".to_owned(),
                code,
                args: vec![Value::Ref(args_ref)],
                effective_types: vec!["[Ljava/lang/String;".to_owned()],
                resume_pc: 0,
                kind: FrameKind::Normal,
            },
        )?;

        self.run_scheduler(StopMode::AllDone)
    }

    fn run_scheduler(&mut self, stop: StopMode) -> Result<()> {
        let mut steps: u64 = 0;
        loop {
            if let StopMode::FrameDone { thread, depth } = stop {
                if self.threads[thread].frames.len() <= depth {
                    break;
                }
                // A host-initiated call may push frames onto a thread
                // that a previous AllDone run marked Finished (e.g.
                // drawing after run_main). Revive it for this call.
                if self.threads[thread].status == ThrStatus::Finished {
                    self.threads[thread].status = ThrStatus::Runnable;
                }
            }
            // Wake due sleepers.
            let now = Instant::now();
            for t in &mut self.threads {
                if let ThrStatus::Sleeping { until } = t.status {
                    if until <= now {
                        t.status = ThrStatus::Runnable;
                    }
                }
            }
            if self.heap.len() >= self.gc_threshold {
                self.collect_garbage();
            }
            if self.threads.iter().all(|t| t.status == ThrStatus::Finished) {
                break;
            }
            let cur = self.current;
            let cur_status = self.threads[cur].status.clone();
            let cur_frames_empty = self.threads[cur].frames.is_empty();
            if cur_status != ThrStatus::Runnable || cur_frames_empty {
                if cur_frames_empty && cur_status != ThrStatus::Finished {
                    self.finish_current_thread();
                }
                match self.pick_next_runnable() {
                    Some(n) => {
                        self.current = n;
                        continue;
                    }
                    None => {
                        if self.threads.iter().all(|t| t.status == ThrStatus::Finished) {
                            break;
                        }
                        let earliest = self
                            .threads
                            .iter()
                            .filter_map(|t| match t.status {
                                ThrStatus::Sleeping { until } => Some(until),
                                _ => None,
                            })
                            .min();
                        if let Some(deadline) = earliest {
                            let d = deadline.saturating_duration_since(Instant::now());
                            if !d.is_zero() {
                                std::thread::sleep(d);
                            }
                            continue;
                        }
                        return Err(VmError::InvalidState("all threads blocked (deadlock)"));
                    }
                }
            }

            let (code, pc, dex_index, method_name) = {
                let frame = self.threads[cur]
                    .frames
                    .last()
                    .expect("non-empty checked above");
                (
                    frame.code.clone(),
                    frame.pc,
                    frame.dex_index,
                    format!("{};->{}", frame.class, frame.name),
                )
            };
            if pc >= code.insns.len() {
                return Err(VmError::FallOffEnd {
                    method: method_name,
                });
            }
            steps += 1;
            if steps > self.step_limit {
                return Err(VmError::StepLimitExceeded);
            }

            match self.step(&code, pc, dex_index) {
                Err(e) => {
                    if debug_enabled() {
                        let stack: Vec<String> = self.threads[self.current]
                            .frames
                            .iter()
                            .rev()
                            .map(|f| format!("{}->{}@pc{}", f.class, f.name, f.pc))
                            .collect();
                        eprintln!("[vm] {e} | stack: {}", stack.join(" <- "));
                    }
                    let exc = self.materialize_exception(e)?;
                    if self.unwind_to_handler(exc) {
                        continue;
                    }
                    let msg = self.describe_exception(exc);
                    if self.current == 0 {
                        return Err(VmError::UncaughtException(msg));
                    }
                    self.threads[self.current].error = Some(msg);
                    self.threads[self.current].frames.clear();
                    continue;
                }
                Ok(Flow::Continue(next)) => {
                    if let Some(f) = self.threads[self.current].frames.last_mut() {
                        f.pc = next;
                    }
                    if let Some(action) = self.thread_action.take() {
                        self.apply_thread_action(action);
                    }
                }
                Ok(Flow::Pushed) => {
                    if let Some(action) = self.thread_action.take() {
                        self.apply_thread_action(action);
                    }
                }
                Ok(Flow::Return(v)) => {
                    let popped = self.threads[self.current].frames.pop();
                    if let Some(popped) = popped {
                        if let FrameKind::Clinit(c) = &popped.kind {
                            self.initialized.insert(c.clone());
                            self.initializing.remove(c);
                        }
                        if let Some(caller) = self.threads[self.current].frames.last_mut() {
                            caller.pc = popped.resume_pc;
                            caller.pending = v;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    // ---------- host-facing API used by the engine (Fase 3) ----------

    pub fn add_dex(&mut self, dex: DexFile) {
        self.dexes.push(dex);
    }

    pub fn set_apk_archive(&mut self, archive: apk::ApkArchive) {
        self.apk_archive = Some(archive);
    }

    fn ensure_main_thread(&mut self) {
        if self.threads.is_empty() {
            self.threads.push(VmThread {
                frames: Vec::new(),
                status: ThrStatus::Runnable,
                object_ref: None,
                error: None,
            });
            self.current = 0;
        }
    }

    /// Run `<clinit>` for `class` (and superclasses) if needed.
    pub fn initialize_class(&mut self, class: &str) -> Result<()> {
        self.ensure_main_thread();
        loop {
            let depth = self.threads[self.current].frames.len();
            match self.maybe_init(class)? {
                Some(_) => {
                    self.run_scheduler(StopMode::FrameDone {
                        thread: self.current,
                        depth,
                    })?;
                }
                None => break,
            }
        }
        Ok(())
    }

    /// Allocate an instance of `class` after initializing it.
    pub fn instantiate(&mut self, class: &str) -> Result<Value> {
        self.initialize_class(class)?;
        Ok(Value::Ref(self.alloc_new_instance(class)))
    }

    fn method_proto_params(
        &self,
        dex_index: usize,
        defining: &str,
        name: &str,
        sig: &str,
    ) -> Option<Vec<String>> {
        let dex = &self.dexes[dex_index];
        let def = dex.find_class(defining)?;
        let data = def.class_data.as_ref()?;
        for m in data.all_methods() {
            let mref = dex.method_at(m.method_idx).ok()?;
            if mref.class == defining && mref.name == name && mref.signature() == sig {
                return Some(mref.proto.params.clone());
            }
        }
        None
    }

    fn call_on_thread(&mut self, spec: NewFrame) -> Result<Option<Value>> {
        if debug_enabled() {
            eprintln!(
                "[vm] call_on_thread {}->{} args={:?}",
                spec.class, spec.name, spec.args
            );
        }
        let thread = self.current;
        let depth_before = self.threads[thread].frames.len();
        self.push_frame_to(thread, spec)?;
        self.run_scheduler(StopMode::FrameDone {
            thread,
            depth: depth_before,
        })?;
        if depth_before == 0 {
            return Ok(None);
        }
        Ok(self.threads[thread]
            .frames
            .get_mut(depth_before - 1)
            .and_then(|f| f.pending.take()))
    }

    /// Invoke a virtual/interface method on `receiver` from host code,
    /// running the scheduler until it returns. `args` must include the
    /// receiver as element 0 (like a DEX invoke instruction). Used by
    /// the engine for Activity lifecycle and View measure/layout/draw/touch.
    pub fn call_virtual(
        &mut self,
        receiver: Value,
        name: &str,
        sig: &str,
        args: &[Value],
    ) -> Result<Option<Value>> {
        let runtime_desc = self.descriptor_of(receiver);
        let unsupported = || VmError::UnsupportedMethod {
            class: runtime_desc.clone(),
            name: name.to_owned(),
            signature: sig.to_owned(),
        };
        let (dex_index, defining, code_opt) = self
            .find_method_entry(&runtime_desc, name, sig)
            .ok_or_else(unsupported)?;
        let code = code_opt.ok_or_else(unsupported)?;
        let mut effective = vec![runtime_desc];
        if let Some(params) = self.method_proto_params(dex_index, &defining, name, sig) {
            effective.extend(params);
        }
        self.call_on_thread(NewFrame {
            dex_index,
            class: defining,
            name: name.to_owned(),
            code,
            args: args.to_vec(),
            effective_types: effective,
            resume_pc: 0,
            kind: FrameKind::Normal,
        })
    }

    /// Invoke a static method from host code (after class initialization).
    pub fn call_static(
        &mut self,
        class: &str,
        name: &str,
        sig: &str,
        args: &[Value],
    ) -> Result<Option<Value>> {
        self.initialize_class(class)?;
        let unsupported = || VmError::UnsupportedMethod {
            class: class.to_owned(),
            name: name.to_owned(),
            signature: sig.to_owned(),
        };
        let (dex_index, defining, code_opt) = self
            .find_method_entry(class, name, sig)
            .ok_or_else(unsupported)?;
        let code = code_opt.ok_or_else(unsupported)?;
        let effective = self
            .method_proto_params(dex_index, &defining, name, sig)
            .unwrap_or_default();
        self.call_on_thread(NewFrame {
            dex_index,
            class: defining,
            name: name.to_owned(),
            code,
            args: args.to_vec(),
            effective_types: effective,
            resume_pc: 0,
            kind: FrameKind::Normal,
        })
    }

    pub fn get_static_field(&mut self, class: &str, name: &str, type_desc: &str) -> Result<Value> {
        self.initialize_class(class)?;
        Ok(self
            .statics
            .get(&(class.to_owned(), name.to_owned(), type_desc.to_owned()))
            .copied()
            .unwrap_or_else(|| default_for_type(type_desc)))
    }

    pub fn begin_frame(&mut self, width: u32, height: u32, bg: u32) {
        self.begin_frame_hidpi(width, height, 1.0, bg);
    }

    pub fn begin_frame_hidpi(&mut self, logical_w: u32, logical_h: u32, scale: f32, bg: u32) {
        let s = scale.max(1.0);
        let pw = ((logical_w as f32) * s).round().max(1.0) as u32;
        let ph = ((logical_h as f32) * s).round().max(1.0) as u32;
        if let Some(fb) = &mut self.framebuffer {
            if fb.width == pw && fb.height == ph && (fb.scale - s).abs() < 0.001 {
                fb.clear(bg);
                return;
            }
        }
        self.framebuffer = Some(gfx::Framebuffer::new_hidpi(logical_w, logical_h, s, bg));
    }

    pub fn framebuffer(&self) -> Option<&gfx::Framebuffer> {
        self.framebuffer.as_ref()
    }

    pub fn framebuffer_mut(&mut self) -> Option<&mut gfx::Framebuffer> {
        self.framebuffer.as_mut()
    }

    pub fn take_framebuffer(&mut self) -> Option<gfx::Framebuffer> {
        self.framebuffer.take()
    }

    /// Pin a heap reference as a GC root and return a compaction-safe handle.
    pub fn pin_root(&mut self, r: u32) -> u64 {
        if r == 0 {
            return 0;
        }
        let h = self.next_host_handle;
        self.next_host_handle += 1;
        self.host_handles.insert(h, r);
        h
    }

    /// Resolve the current (post-compaction) heap reference for a pinned handle.
    pub fn get_root(&self, handle: u64) -> u32 {
        self.host_handles.get(&handle).copied().unwrap_or(0)
    }

    /// Release a previously pinned host GC root handle.
    pub fn unpin_root(&mut self, handle: u64) {
        self.host_handles.remove(&handle);
    }

    /// Allocate a framework `android.graphics.Canvas` (constructor runs,
    /// so its Java translation-stack fields are initialized).
    pub fn create_canvas_obj(&mut self) -> Result<Value> {
        let v = self.instantiate("Landroid/graphics/Canvas;")?;
        let handle = match v {
            Value::Ref(r) => self.pin_root(r),
            _ => 0,
        };
        let res = self.call_virtual(v, "<init>", "()V", &[v]);
        let live_ref = self.get_root(handle);
        self.unpin_root(handle);
        res?;
        Ok(Value::Ref(live_ref))
    }

    pub fn consume_activity_finished(&mut self) -> bool {
        std::mem::replace(&mut self.activity_finished, false)
    }

    pub fn consume_invalidate(&mut self) -> bool {
        std::mem::replace(&mut self.invalidated, false)
    }

    fn finish_current_thread(&mut self) {
        let idx = self.current;
        if self.threads[idx].status != ThrStatus::Finished {
            self.threads[idx].status = ThrStatus::Finished;
            for t in &mut self.threads {
                if t.status == ThrStatus::BlockedOnJoin(idx) {
                    t.status = ThrStatus::Runnable;
                }
            }
        }
    }

    fn pick_next_runnable(&self) -> Option<usize> {
        let cur = self.current;
        let mut order = (cur + 1..self.threads.len()).chain(0..cur);
        order.find(|&i| {
            self.threads[i].status == ThrStatus::Runnable && !self.threads[i].frames.is_empty()
        })
    }

    fn apply_thread_action(&mut self, action: ThrAction) {
        match action {
            ThrAction::Yield => {
                if let Some(n) = self.pick_next_runnable() {
                    self.current = n;
                }
            }
            ThrAction::Sleep(until) => {
                self.threads[self.current].status = ThrStatus::Sleeping { until };
                if let Some(n) = self.pick_next_runnable() {
                    self.current = n;
                }
            }
            ThrAction::Join(idx) => {
                if idx < self.threads.len() && self.threads[idx].status != ThrStatus::Finished {
                    self.threads[self.current].status = ThrStatus::BlockedOnJoin(idx);
                    if let Some(n) = self.pick_next_runnable() {
                        self.current = n;
                    }
                }
            }
        }
    }

    // ---------- heap / frame helpers ----------

    fn alloc(&mut self, obj: HeapObject) -> u32 {
        self.heap.push(obj);
        self.heap.len() as u32
    }

    fn obj(&self, r: u32) -> Result<&HeapObject> {
        self.heap
            .get((r - 1) as usize)
            .ok_or(VmError::InvalidState("dangling heap reference"))
    }

    fn obj_mut(&mut self, r: u32) -> Result<&mut HeapObject> {
        self.heap
            .get_mut((r - 1) as usize)
            .ok_or(VmError::InvalidState("dangling heap reference"))
    }

    fn cur_frame(&self) -> Result<&Frame> {
        self.threads[self.current]
            .frames
            .last()
            .ok_or(VmError::InvalidState("no frame"))
    }

    fn cur_frame_mut(&mut self) -> Result<&mut Frame> {
        self.threads[self.current]
            .frames
            .last_mut()
            .ok_or(VmError::InvalidState("no frame"))
    }

    fn reg(&self, idx: u16) -> Result<Value> {
        let frame = self.cur_frame()?;
        frame
            .registers
            .get(idx as usize)
            .copied()
            .ok_or(VmError::RegisterOutOfBounds {
                reg: idx,
                len: frame.registers.len(),
            })
    }

    fn set_reg(&mut self, idx: u16, v: Value) -> Result<()> {
        let frame = self.cur_frame_mut()?;
        let len = frame.registers.len();
        let slot = frame
            .registers
            .get_mut(idx as usize)
            .ok_or(VmError::RegisterOutOfBounds { reg: idx, len })?;
        *slot = v;
        Ok(())
    }

    fn set_wide(&mut self, idx: u16, v: Value) -> Result<()> {
        self.set_reg(idx, v)?;
        let _ = self.set_reg(idx + 1, v);
        Ok(())
    }

    fn make_frame(&self, spec: NewFrame) -> Result<Frame> {
        let regs_len = spec.code.registers_size as usize;
        let ins = spec.code.ins_size as usize;
        if ins > regs_len {
            return Err(VmError::InvalidState("ins_size exceeds registers_size"));
        }
        let mut registers = vec![Value::Int(0); regs_len];
        let mut pos = regs_len - ins;
        for (i, arg) in spec.args.iter().enumerate() {
            if pos >= regs_len {
                return Err(VmError::InvalidState("too many arguments for frame"));
            }
            registers[pos] = *arg;
            pos += spec
                .effective_types
                .get(i)
                .map(|t| slot_width(t))
                .unwrap_or(1);
        }
        Ok(Frame {
            dex_index: spec.dex_index,
            class: spec.class,
            name: spec.name,
            code: Rc::new(spec.code),
            registers,
            pc: 0,
            resume_pc: spec.resume_pc,
            pending: None,
            pending_exception: None,
            kind: spec.kind,
        })
    }

    fn push_frame_to(&mut self, thread_idx: usize, spec: NewFrame) -> Result<()> {
        let frame = self.make_frame(spec)?;
        self.threads[thread_idx].frames.push(frame);
        Ok(())
    }

    fn advance_top(&mut self, next_pc: usize) {
        if let Some(f) = self.threads[self.current].frames.last_mut() {
            f.pc = next_pc;
        }
    }

    // ---------- GC (mark-sweep) ----------

    /// Mark-sweep collection. Roots: every thread's frame registers /
    /// pending results / pending exceptions, static fields, the host
    /// `System.out` stream, and `Thread` object refs. References are
    /// remapped in place; heap indices are stable across allocations,
    /// so this may only run at step boundaries (see `run_main`).
    pub fn collect_garbage(&mut self) -> GcStats {
        let before = self.heap.len();
        let mut marked = vec![false; before];
        let mut stack: Vec<u32> = Vec::new();
        let push_ref = |v: Value, stack: &mut Vec<u32>| {
            if let Value::Ref(r) = v {
                if r != 0 {
                    stack.push(r);
                }
            }
        };
        for t in &self.threads {
            if let Some(r) = t.object_ref {
                stack.push(r);
            }
            for f in &t.frames {
                for v in &f.registers {
                    push_ref(*v, &mut stack);
                }
                if let Some(v) = f.pending {
                    push_ref(v, &mut stack);
                }
                if let Some(v) = f.pending_exception {
                    push_ref(v, &mut stack);
                }
            }
        }
        for v in self.statics.values() {
            push_ref(*v, &mut stack);
        }
        for &r in self.host_handles.values() {
            if r != 0 {
                stack.push(r);
            }
        }
        stack.push(self.print_stream_ref);

        while let Some(r) = stack.pop() {
            let idx = (r - 1) as usize;
            if idx >= before || marked[idx] {
                continue;
            }
            marked[idx] = true;
            match &self.heap[idx] {
                HeapObject::Instance { fields, .. } => {
                    for v in fields {
                        push_ref(*v, &mut stack);
                    }
                }
                HeapObject::Array { elems, .. } => {
                    for v in elems {
                        push_ref(*v, &mut stack);
                    }
                }
                _ => {}
            }
        }

        let mut remap = vec![0u32; before + 1];
        let mut new_heap: Vec<HeapObject> = Vec::with_capacity(before);
        let old_heap = std::mem::take(&mut self.heap);
        for (i, obj) in old_heap.into_iter().enumerate() {
            if marked[i] {
                remap[i + 1] = new_heap.len() as u32 + 1;
                new_heap.push(obj);
            }
        }
        fn map_value(map: &[u32], v: &mut Value) {
            if let Value::Ref(r) = *v {
                if r != 0 {
                    *v = Value::Ref(map[r as usize]);
                }
            }
        }
        for obj in &mut new_heap {
            match obj {
                HeapObject::Instance { fields, .. } => {
                    for v in fields.iter_mut() {
                        map_value(&remap, v);
                    }
                }
                HeapObject::Array { elems, .. } => {
                    for v in elems.iter_mut() {
                        map_value(&remap, v);
                    }
                }
                _ => {}
            }
        }
        for t in &mut self.threads {
            if let Some(r) = t.object_ref {
                t.object_ref = Some(remap[r as usize]);
            }
            for f in &mut t.frames {
                for v in &mut f.registers {
                    map_value(&remap, v);
                }
                if let Some(v) = &mut f.pending {
                    map_value(&remap, v);
                }
                if let Some(v) = &mut f.pending_exception {
                    map_value(&remap, v);
                }
            }
        }
        for v in self.statics.values_mut() {
            map_value(&remap, v);
        }
        for r in self.host_handles.values_mut() {
            if *r != 0 {
                *r = remap[*r as usize];
            }
        }
        self.print_stream_ref = remap[self.print_stream_ref as usize];
        // Thread object refs recorded at start() must follow the move.
        self.thread_refs = self
            .thread_refs
            .iter()
            .map(|(old_ref, idx)| (remap[*old_ref as usize], *idx))
            .collect();

        let after = new_heap.len();
        self.heap = new_heap;
        self.gc_collections += 1;
        self.gc_reclaimed += (before - after) as u64;
        GcStats {
            before,
            after,
            reclaimed: before - after,
        }
    }

    // ---------- string / class / exception constructors ----------

    fn has_framework_class(&self, desc: &str) -> bool {
        self.find_class_any(desc).is_some()
    }

    fn alloc_byte_array(&mut self, bytes: &[u8]) -> u32 {
        let elems: Vec<Value> = bytes
            .iter()
            .map(|b| Value::Int(i32::from(*b as i8)))
            .collect();
        self.alloc(HeapObject::Array {
            component: "[B".to_owned(),
            elems,
        })
    }

    fn set_string_value(&mut self, r: u32, content: &str) {
        let br = self.alloc_byte_array(content.as_bytes());
        self.set_field_by_name(r, "value", Value::Ref(br));
    }

    /// Allocate a `java.lang.String` for `s`: a framework String instance
    /// (byte[] field) when the framework is loaded, else the legacy host
    /// string object used in single-DEX mode.
    fn alloc_string(&mut self, s: &str) -> u32 {
        if self.has_framework_class("Ljava/lang/String;") {
            let r = self.alloc_new_instance("Ljava/lang/String;");
            self.set_string_value(r, s);
            r
        } else {
            self.alloc(HeapObject::Str(s.to_owned()))
        }
    }

    fn alloc_class(&mut self, desc: &str) -> u32 {
        if self.has_framework_class("Ljava/lang/Class;") {
            let r = self.alloc_new_instance("Ljava/lang/Class;");
            let name = self.alloc_string(&binary_name(desc));
            self.set_field_by_name(r, "name", Value::Ref(name));
            r
        } else {
            self.alloc(HeapObject::Class(desc.to_owned()))
        }
    }

    fn make_exception(&mut self, desc: &str, message: &str) -> Value {
        let r = self.alloc_new_instance(desc);
        if self
            .instance_layout(desc)
            .iter()
            .any(|(_, n, _)| n == "detailMessage")
        {
            let mr = self.alloc_string(message);
            self.set_field_by_name(r, "detailMessage", Value::Ref(mr));
        }
        Value::Ref(r)
    }

    fn describe_exception(&self, exc: Value) -> String {
        let desc = self.descriptor_of(exc);
        let shown = binary_name(&desc);
        if let Value::Ref(r) = exc {
            if r != 0 {
                if let Some(msg_val) = self.get_field_by_name(r, "detailMessage") {
                    if let Ok(msg) = self.string_of(msg_val) {
                        if !msg.is_empty() {
                            return format!("{shown}: {msg}");
                        }
                    }
                }
            }
        }
        shown
    }

    fn descriptor_of(&self, v: Value) -> String {
        match v {
            Value::Ref(0) => "Ljava/lang/Object;".to_owned(),
            Value::Ref(r) => self
                .obj(r)
                .map(|o| o.descriptor())
                .unwrap_or_else(|_| "Ljava/lang/Object;".to_owned()),
            _ => "Ljava/lang/Object;".to_owned(),
        }
    }

    fn string_of(&self, v: Value) -> Result<String> {
        match v {
            Value::Ref(0) => Ok("null".to_owned()),
            Value::Ref(r) => Ok(match self.obj(r)? {
                HeapObject::Str(s) => s.clone(),
                HeapObject::StringBuilder(s) => s.clone(),
                HeapObject::Instance { class, .. } => {
                    if class == "Ljava/lang/String;" {
                        match self.get_field_by_name(r, "value") {
                            Some(Value::Ref(br)) if br != 0 => match self.obj(br) {
                                Ok(HeapObject::Array { elems, .. }) => {
                                    let bytes: Vec<u8> = elems
                                        .iter()
                                        .map(|e| as_i32(*e).unwrap_or(0) as u8)
                                        .collect();
                                    String::from_utf8_lossy(&bytes).into_owned()
                                }
                                _ => String::new(),
                            },
                            _ => String::new(),
                        }
                    } else if class == "Ljava/lang/StringBuilder;" {
                        match self.get_field_by_name(r, "value") {
                            Some(inner) => self.string_of(inner)?,
                            None => String::new(),
                        }
                    } else if class == "Ljava/lang/Class;" {
                        match self.get_field_by_name(r, "name") {
                            Some(inner) => self.string_of(inner)?,
                            None => class.clone(),
                        }
                    } else if self.is_instance_of(class, "Ljava/lang/Throwable;") {
                        match self.get_field_by_name(r, "detailMessage") {
                            Some(inner) => {
                                let msg = self.string_of(inner)?;
                                if msg.is_empty() {
                                    class.clone()
                                } else {
                                    format!("{class}: {msg}")
                                }
                            }
                            None => class.clone(),
                        }
                    } else {
                        class.clone()
                    }
                }
                other => other.descriptor(),
            }),
            Value::Int(i) => Ok(i.to_string()),
            Value::Long(l) => Ok(l.to_string()),
            Value::Float(f) => Ok(java_f32_to_string(f)),
            Value::Double(d) => Ok(java_f64_to_string(d)),
        }
    }

    // ---------- class / method resolution across DEX files ----------

    fn find_class_any(&self, desc: &str) -> Option<(usize, &dex::ClassDef)> {
        self.dexes
            .iter()
            .enumerate()
            .find_map(|(i, d)| d.find_class(desc).map(|def| (i, def)))
    }

    fn find_method_entry_in_class(
        &self,
        dex_index: usize,
        class: &str,
        name: &str,
        sig: &str,
    ) -> Option<Option<dex::CodeItem>> {
        let dex = &self.dexes[dex_index];
        let def = dex.find_class(class)?;
        let data = def.class_data.as_ref()?;
        for m in data.all_methods() {
            let mref = dex.method_at(m.method_idx).ok()?;
            if mref.class == class && mref.name == name && mref.signature() == sig {
                return Some(m.code.clone());
            }
        }
        None
    }

    /// Returns `(dex_index, defining_class, Option<code>)` where
    /// `code == None` means the method exists but is native/abstract.
    fn find_method_entry(
        &self,
        start_class: &str,
        name: &str,
        sig: &str,
    ) -> Option<(usize, String, Option<dex::CodeItem>)> {
        let mut current = Some(start_class.to_owned());
        let mut seen: HashSet<String> = HashSet::new();
        while let Some(c) = current {
            if !seen.insert(c.clone()) {
                break;
            }
            for idx in 0..self.dexes.len() {
                if let Some(code) = self.find_method_entry_in_class(idx, &c, name, sig) {
                    return Some((idx, c.clone(), code));
                }
            }
            current = self
                .find_class_any(&c)
                .and_then(|(_, def)| def.superclass.clone());
        }
        None
    }

    fn instance_layout(&self, class: &str) -> Vec<(String, String, String)> {
        fn chain<W2: Write>(
            vm: &Vm<W2>,
            class: &str,
            out: &mut Vec<String>,
            seen: &mut HashSet<String>,
        ) {
            if !seen.insert(class.to_owned()) {
                return;
            }
            if let Some((_, def)) = vm.find_class_any(class) {
                if let Some(super_desc) = &def.superclass {
                    let super_desc = super_desc.clone();
                    chain(vm, &super_desc, out, seen);
                }
            }
            out.push(class.to_owned());
        }
        let mut order = Vec::new();
        chain(self, class, &mut order, &mut HashSet::new());
        let mut layout = Vec::new();
        for c in &order {
            if let Some((idx, def)) = self.find_class_any(c) {
                if let Some(cd) = &def.class_data {
                    for f in &cd.instance_fields {
                        if let Ok(fr) = self.dexes[idx].field_at(f.field_idx) {
                            layout.push((c.clone(), fr.name.clone(), fr.type_.clone()));
                        }
                    }
                }
            }
        }
        layout
    }

    fn find_field_slot_by_name(&self, class: &str, name: &str) -> Option<usize> {
        self.instance_layout(class)
            .iter()
            .position(|(_, n, _)| n == name)
    }

    pub fn get_field_by_name(&self, r: u32, name: &str) -> Option<Value> {
        if r == 0 {
            return None;
        }
        let HeapObject::Instance { class, fields } = self.obj(r).ok()? else {
            return None;
        };
        let slot = self.find_field_slot_by_name(class, name)?;
        fields.get(slot).copied()
    }

    fn set_field_by_name(&mut self, r: u32, name: &str, v: Value) -> bool {
        let class = match self.obj(r) {
            Ok(HeapObject::Instance { class, .. }) => class.clone(),
            _ => return false,
        };
        let Some(slot) = self.find_field_slot_by_name(&class, name) else {
            return false;
        };
        if let Ok(HeapObject::Instance { fields, .. }) = self.obj_mut(r) {
            if slot >= fields.len() {
                fields.resize(slot + 1, Value::Int(0));
            }
            fields[slot] = v;
            true
        } else {
            false
        }
    }

    fn is_instance_of(&self, obj_desc: &str, target: &str) -> bool {
        if target == "Ljava/lang/Object;" || target == obj_desc {
            return true;
        }
        if target.starts_with('[') && obj_desc.starts_with('[') {
            return true;
        }
        let mut current = self
            .find_class_any(obj_desc)
            .and_then(|(_, def)| def.superclass.clone());
        let mut seen: HashSet<String> = HashSet::new();
        while let Some(c) = current {
            if c == target {
                return true;
            }
            if !seen.insert(c.clone()) {
                break;
            }
            current = self
                .find_class_any(&c)
                .and_then(|(_, def)| def.superclass.clone());
        }
        false
    }

    // ---------- class initialization ----------

    fn init_need(&self, class: &str) -> InitNeed {
        if self.initialized.contains(class) || self.initializing.contains(class) {
            return InitNeed::Ready;
        }
        let Some((dex_index, def)) = self.find_class_any(class) else {
            return InitNeed::Ready;
        };
        let superclass = def.superclass.clone();
        if let Some(super_desc) = &superclass {
            if superclass.as_deref() != Some("Ljava/lang/Object;") {
                match self.init_need(super_desc) {
                    InitNeed::Ready | InitNeed::MarkInitialized(_) => {}
                    need @ InitNeed::Push { .. } => return need,
                }
            }
        }
        // Find <clinit>()V in this exact class (not inherited).
        let clinit = def.class_data.as_ref().and_then(|data| {
            data.all_methods().find_map(|m| {
                let mref = self.dexes[dex_index].method_at(m.method_idx).ok()?;
                if mref.name == "<clinit>" && mref.signature() == "()V" {
                    m.code.clone()
                } else {
                    None
                }
            })
        });
        match clinit {
            Some(code) => InitNeed::Push {
                dex_index,
                class: class.to_owned(),
                code,
            },
            None => InitNeed::MarkInitialized(class.to_owned()),
        }
    }

    /// If `class` needs initialization, push its (or a superclass's)
    /// `<clinit>` frame and return `Some(Pushed)`; the caller instruction
    /// is *not* advanced, so it re-executes after initialization.
    fn maybe_init(&mut self, class: &str) -> Result<Option<Flow>> {
        match self.init_need(class) {
            InitNeed::Ready => Ok(None),
            InitNeed::MarkInitialized(c) => {
                self.initialized.insert(c);
                Ok(None)
            }
            InitNeed::Push {
                dex_index,
                class: init_class,
                code,
            } => {
                let resume_pc = self.threads[self.current]
                    .frames
                    .last()
                    .map(|f| f.pc)
                    .unwrap_or(0);
                self.initializing.insert(init_class.clone());
                self.push_frame_to(
                    self.current,
                    NewFrame {
                        dex_index,
                        class: init_class.clone(),
                        name: "<clinit>".to_owned(),
                        code,
                        args: Vec::new(),
                        effective_types: Vec::new(),
                        resume_pc,
                        kind: FrameKind::Clinit(init_class),
                    },
                )?;
                Ok(Some(Flow::Pushed))
            }
        }
    }

    // ---------- exception materialization / unwinding ----------

    fn materialize_exception(&mut self, e: VmError) -> Result<Value> {
        Ok(match e {
            // `throw null` (also the form d8 emits for
            // `throw new NullPointerException()`): the runtime
            // raises a fresh NullPointerException.
            VmError::Thrown(Value::Ref(0) | Value::Int(0)) => {
                self.make_exception("Ljava/lang/NullPointerException;", "")
            }
            VmError::Thrown(v) => v,
            VmError::Arithmetic(msg) => {
                let text = if msg.contains("zero") {
                    "/ by zero"
                } else {
                    msg
                };
                self.make_exception("Ljava/lang/ArithmeticException;", text)
            }
            VmError::ArrayAccess { index, len } => self.make_exception(
                "Ljava/lang/ArrayIndexOutOfBoundsException;",
                &format!("Index {index} out of bounds for length {len}"),
            ),
            VmError::NullPointer { op } => self.make_exception(
                "Ljava/lang/NullPointerException;",
                &format!("null receiver in {op}"),
            ),
            VmError::ClassCast { found } => {
                self.make_exception("Ljava/lang/ClassCastException;", &found)
            }
            VmError::NegativeArraySize => self.make_exception(
                "Ljava/lang/NegativeArraySizeException;",
                "negative array size",
            ),
            other => return Err(other),
        })
    }

    /// Search the current thread's stack for a matching handler.
    /// On success the handling frame's pc is at the handler address and
    /// `pending_exception` holds the exception for `move-exception`.
    fn unwind_to_handler(&mut self, exc: Value) -> bool {
        let exc_desc = self.descriptor_of(exc);
        let cur = self.current;
        loop {
            let (pc, dex_index, code) = match self.threads[cur].frames.last() {
                Some(f) => (f.pc, f.dex_index, f.code.clone()),
                None => return false,
            };
            let mut found_addr: Option<u32> = None;
            for t in &code.tries {
                let start = t.start_addr as usize;
                let end = start + t.insn_count as usize;
                if pc >= start && pc < end {
                    if let Some(h) = code.handlers.get(t.handler_index) {
                        for (type_idx, addr) in &h.entries {
                            match type_idx {
                                None => {
                                    found_addr = Some(*addr);
                                    break;
                                }
                                Some(idx) => {
                                    let tdesc = self.dexes[dex_index]
                                        .type_at(*idx)
                                        .unwrap_or("")
                                        .to_owned();
                                    if tdesc == exc_desc || self.is_instance_of(&exc_desc, &tdesc) {
                                        found_addr = Some(*addr);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    break;
                }
            }
            if let Some(addr) = found_addr {
                if let Some(frame) = self.threads[cur].frames.last_mut() {
                    frame.pc = addr as usize;
                    frame.pending = None;
                    frame.pending_exception = Some(exc);
                }
                return true;
            }
            // Pop this frame and keep searching in the caller. The
            // caller's pc still points at its invoke instruction, which
            // is exactly what its try ranges expect.
            if let Some(popped) = self.threads[cur].frames.pop() {
                if let FrameKind::Clinit(c) = &popped.kind {
                    self.initializing.remove(c);
                }
            }
        }
    }

    // ---------- host stubs / native bridge ----------

    fn byte_array_of(&self, v: Value) -> Result<Vec<u8>> {
        let r = as_ref(v)?;
        if r == 0 {
            return Err(VmError::NullPointer { op: "byte[]" });
        }
        match self.obj(r)? {
            HeapObject::Array { elems, .. } => {
                let mut out = Vec::with_capacity(elems.len());
                for e in elems {
                    out.push(as_i32(*e)? as u8);
                }
                Ok(out)
            }
            _ => Err(VmError::TypeMismatch {
                expected: "byte[]",
                found: "non-array".to_owned(),
            }),
        }
    }

    fn bitmap_pixels(&self, v: Value) -> Option<(u32, u32, Vec<u32>)> {
        let r = as_ref(v).ok()?;
        if r == 0 {
            return None;
        }
        let w = as_i32(self.get_field_by_name(r, "width")?).ok()? as u32;
        let h = as_i32(self.get_field_by_name(r, "height")?).ok()? as u32;
        let px_ref = as_ref(self.get_field_by_name(r, "pixels")?).ok()?;
        if px_ref == 0 {
            return None;
        }
        let elems = match self.obj(px_ref).ok()? {
            HeapObject::Array { elems, .. } => elems.clone(),
            _ => return None,
        };
        Some((
            w,
            h,
            elems
                .iter()
                .map(|e| as_i32(*e).unwrap_or(0) as u32)
                .collect(),
        ))
    }

    fn thrown(&mut self, desc: &str, message: &str) -> VmError {
        let v = self.make_exception(desc, message);
        VmError::Thrown(v)
    }

    fn start_thread(&mut self, thread_ref: u32) -> Result<()> {
        if self.thread_refs.contains_key(&thread_ref) {
            return Ok(()); // already started (Java would throw; idempotent here)
        }
        let target = self.get_field_by_name(thread_ref, "target");
        let receiver = match target {
            Some(Value::Ref(r)) if r != 0 => r,
            _ => thread_ref,
        };
        let runtime_desc = self.descriptor_of(Value::Ref(receiver));
        let (dex_index, defining, code_opt) =
            self.find_method_entry(&runtime_desc, "run", "()V")
                .ok_or(VmError::InvalidState("Thread.run method not found"))?;
        let code = code_opt.ok_or(VmError::InvalidState("Thread.run has no code"))?;
        let frame = self.make_frame(NewFrame {
            dex_index,
            class: defining,
            name: "run".to_owned(),
            code,
            args: vec![Value::Ref(receiver)],
            effective_types: vec![runtime_desc],
            resume_pc: 0,
            kind: FrameKind::Normal,
        })?;
        let idx = self.threads.len();
        self.threads.push(VmThread {
            frames: vec![frame],
            status: ThrStatus::Runnable,
            object_ref: Some(thread_ref),
            error: None,
        });
        self.thread_refs.insert(thread_ref, idx);
        Ok(())
    }

    pub fn register_native(&mut self, class: &str, name: &str, sig: &str, handler: NativeHandler) {
        let class = if class.starts_with('L') {
            class.to_string()
        } else {
            format!("L{};", class.replace('.', "/"))
        };
        self.native_handlers
            .insert(format!("{class}|{name}|{sig}"), handler);
    }

    fn native_key(mref: &MethodRef) -> String {
        format!("{}|{}|{}", mref.class, mref.name, mref.signature())
    }

    pub fn jni_mangled_name(mref: &MethodRef) -> String {
        let cls = mref
            .class
            .trim_start_matches('L')
            .trim_end_matches(';')
            .replace('/', "_");
        format!("Java_{}_{}", cls, mref.name)
    }

    /// Fase 5: load native libraries from an APK's lib/<abi>/ entries into
    /// the VM's native executor (parse + relocate + symbol resolution).
    pub fn load_native_libs_from_apk(&mut self, apk_bytes: &[u8]) {
        if let Ok(archive) = apk::ApkArchive::parse(apk_bytes) {
            if !archive.info.native_libraries.is_empty() && !archive.info.abis.is_empty() {
                if let Ok(abi) = ndk::select_abi(&archive.info.abis) {
                    let prefix = format!("lib/{}/", abi.android_name());
                    let mut libs: Vec<(String, Vec<u8>)> = Vec::new();
                    for path in &archive.info.native_libraries {
                        if !path.starts_with(&prefix) || !path.ends_with(".so") {
                            continue;
                        }
                        if let Ok(Some(bytes)) = archive.read_entry(path) {
                            if bytes.get(0..4) == Some(b"\x7fELF") {
                                let name = path.rsplit('/').next().unwrap_or(path).to_string();
                                libs.push((name, bytes));
                            }
                        }
                    }
                    if !libs.is_empty() {
                        if let Ok(loaded) = ndk::loader::load_named_libs(&libs, 0x7000_0000) {
                            for (name, image, _report) in loaded {
                                self.native_executor.add_image(name, image);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Fase 5: expose the native executor for inspection/testing.
    pub fn native_executor(&self) -> &ndk::NativeExecutor {
        &self.native_executor
    }

    pub fn native_executor_mut(&mut self) -> &mut ndk::NativeExecutor {
        &mut self.native_executor
    }

    /// Fase 5: call `JNI_OnLoad` for a loaded native library.
    pub fn call_jni_on_load(&mut self, lib_name: &str, vm_ptr: u64, reserved: u64) -> Result<i32> {
        self.native_executor
            .call_jni_on_load(lib_name, vm_ptr, reserved)
            .map_err(|e| VmError::Native(e.to_string()))
    }

    /// Host implementations for `native` methods declared by the
    /// framework, plus legacy single-DEX stubs. Returns `None` only in
    /// the sense that every miss becomes `Some(Err(UnsupportedMethod))`
    /// (this is only consulted after DEX lookup failed to find code).
    fn try_host(&mut self, mref: &MethodRef, args: &[Value]) -> Option<Result<Option<Value>>> {
        if debug_enabled() && mref.name.to_lowercase().contains("draw") {
            eprintln!("[vm] try_host {} args={:?}", mref.describe(), args);
        }
        // Fase 5 (JNI/NDK groundwork): explicit host-registered native handler.
        let key = Self::native_key(mref);
        if let Some(handler) = self.native_handlers.get(&key).cloned() {
            return Some(handler(args));
        }
        if mref.name == "loadLibrary"
            && (mref.class == "Ljava/lang/System;" || mref.class == "Ljava/lang/Runtime;")
        {
            let name = match args.last() {
                Some(Value::Ref(r)) => self.string_of(Value::Ref(*r)).unwrap_or_default(),
                _ => String::new(),
            };
            if !name.is_empty() {
                self.loaded_libraries.push(name.clone());
                // Fase 5: call JNI_OnLoad if the library was loaded into the executor.
                let _ = self.call_jni_on_load(&name, 0x1234, 0);
            }
            return Some(Ok(None));
        }
        // Fase 5 (JNI bridge): dispatch Java `native` methods through
        // (1) dynamically registered `RegisterNatives` entries from JNI_OnLoad,
        // or (2) mangled `Java_<class>_<method>` symbols in loaded `.so` files.
        let sig = mref.signature();
        let target_addr = self
            .native_executor
            .resolve_registered(&mref.class, &mref.name, &sig)
            .or_else(|| {
                ndk::resolve_jni_native(&mref.class, &mref.name, &sig, |sym| {
                    self.native_executor.resolve(sym)
                })
                .ok()
                .and_then(|b| b.address)
            });
        if let Some(addr) = target_addr {
            // Skip implicit `this` for instance methods? In our VM `args` holds
            // the method arguments starting with `this` for instance calls and
            // plain params for static calls. Convert scalar Value slots to u64.
            let mut raw_args: Vec<u64> = Vec::with_capacity(args.len());
            for a in args {
                match a {
                    Value::Int(v) => raw_args.push(*v as i64 as u64),
                    Value::Long(v) => raw_args.push(*v as u64),
                    Value::Float(v) => raw_args.push(v.to_bits() as u64),
                    Value::Double(v) => raw_args.push(v.to_bits()),
                    Value::Ref(r) => raw_args.push(*r as u64),
                }
            }
            return match self
                .native_executor
                .call_jni_method(addr, &mref.class, &raw_args)
            {
                Ok(ret) => {
                    let out = if sig.ends_with(")V") {
                        None
                    } else if sig.ends_with(")J") {
                        Some(Value::Long(ret as i64))
                    } else if sig.ends_with(")F") {
                        Some(Value::Float(f32::from_bits(ret as u32)))
                    } else if sig.ends_with(")D") {
                        Some(Value::Double(f64::from_bits(ret)))
                    } else {
                        Some(Value::Int(ret as i32))
                    };
                    Some(Ok(out))
                }
                Err(e) => Some(Err(VmError::Native(e.to_string()))),
            };
        }
        let sig = mref.signature();
        let this = args.first().copied();
        let result: Result<Option<Value>> = (|| match mref.class.as_str() {
            "Ljava/lang/Object;" => match (mref.name.as_str(), sig.as_str()) {
                ("<init>", "()V") => Ok(None),
                ("toString", "()Ljava/lang/String;") => {
                    let text = match this {
                        Some(Value::Ref(r)) if r != 0 => match self.obj(r)? {
                            HeapObject::Str(s) => s.clone(),
                            HeapObject::StringBuilder(s) => s.clone(),
                            other => format!("{}@{:x}", binary_name(&other.descriptor()), r),
                        },
                        _ => "null".to_owned(),
                    };
                    let out_ref = self.alloc_string_prefixed(&text);
                    Ok(Some(Value::Ref(out_ref)))
                }
                ("hashCode", "()I") => Ok(Some(Value::Int(match this {
                    Some(Value::Ref(r)) => r as i32,
                    _ => 0,
                }))),
                ("equals", "(Ljava/lang/Object;)Z") => {
                    Ok(Some(Value::Int(i32::from(this == args.get(1).copied()))))
                }
                ("getClass", "()Ljava/lang/Class;") => {
                    let desc = self.descriptor_of(this.unwrap_or(Value::Ref(0)));
                    let r = self.alloc_class(&desc);
                    Ok(Some(Value::Ref(r)))
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/lang/String;" => match mref.name.as_str() {
                "<init>" => {
                    let r =
                        as_ref(this.ok_or(VmError::InvalidState("String.<init> without this"))?)?;
                    let content = match sig.as_str() {
                        "()V" => String::new(),
                        "([B)V" | "([BLjava/lang/String;)V" => {
                            let bytes = self.byte_array_of(args[1])?;
                            String::from_utf8_lossy(&bytes).into_owned()
                        }
                        "([BIILjava/lang/String;)V" | "([BII)V" => {
                            let bytes = self.byte_array_of(args[1])?;
                            let off = as_i32(args[2])?.max(0) as usize;
                            let len = as_i32(args[3])?.max(0) as usize;
                            let end = (off + len).min(bytes.len());
                            let slice = if off <= end {
                                &bytes[off..end]
                            } else {
                                &[][..]
                            };
                            String::from_utf8_lossy(slice).into_owned()
                        }
                        "([C)V" => {
                            let ar = as_ref(args[1])?;
                            let units: Vec<u16> = match self.obj(ar)? {
                                HeapObject::Array { elems, .. } => elems
                                    .iter()
                                    .map(|e| as_i32(*e).unwrap_or(0) as u16)
                                    .collect(),
                                _ => Vec::new(),
                            };
                            decode_utf16_units(&units)
                        }
                        "(Ljava/lang/String;)V" => self.string_of(args[1])?,
                        _ => return Err(unsupported(mref)),
                    };
                    match self.obj(r)? {
                        HeapObject::Str(_) => {
                            if let HeapObject::Str(s) = self.obj_mut(r)? {
                                *s = content;
                            }
                        }
                        HeapObject::Instance { .. } => {
                            self.set_string_value(r, &content);
                        }
                        _ => {}
                    }
                    Ok(None)
                }
                "length" if sig == "()I" => {
                    let s = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    Ok(Some(Value::Int(s.encode_utf16().count() as i32)))
                }
                "isEmpty" if sig == "()Z" => {
                    let s = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    Ok(Some(Value::Int(i32::from(s.is_empty()))))
                }
                "equals" if sig == "(Ljava/lang/Object;)Z" => {
                    if matches!(args[1], Value::Ref(0)) {
                        return Ok(Some(Value::Int(0)));
                    }
                    let a = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    let b = self.string_of(args[1])?;
                    Ok(Some(Value::Int(i32::from(a == b))))
                }
                "toString" if sig == "()Ljava/lang/String;" => Ok(this),
                "getBytes" if sig.starts_with("()") || sig.starts_with("(Ljava/lang/String;)") => {
                    let s = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    let r = self.alloc_byte_array(s.as_bytes());
                    Ok(Some(Value::Ref(r)))
                }
                "charAt" if sig == "(I)C" => {
                    let s = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    let idx = as_i32(args[1])?;
                    let units: Vec<u16> = s.encode_utf16().collect();
                    match units.get(idx as usize) {
                        Some(u) => Ok(Some(Value::Int(i32::from(*u)))),
                        None => Err(self.thrown(
                            "Ljava/lang/StringIndexOutOfBoundsException;",
                            &format!("String index out of range: {idx}"),
                        )),
                    }
                }
                "substring"
                    if sig == "(I)Ljava/lang/String;" || sig == "(II)Ljava/lang/String;" =>
                {
                    let s = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    let chars: Vec<char> = s.chars().collect();
                    let start = as_i32(args[1])?;
                    let end = if sig.starts_with("(II)") {
                        as_i32(args[2])?
                    } else {
                        chars.len() as i32
                    };
                    if start < 0 || end < start || end as usize > chars.len() {
                        return Err(self.thrown(
                            "Ljava/lang/StringIndexOutOfBoundsException;",
                            &format!("begin {start}, end {end}, length {}", chars.len()),
                        ));
                    }
                    let sub: String = chars[start as usize..end as usize].iter().collect();
                    let r = self.alloc_string(&sub);
                    Ok(Some(Value::Ref(r)))
                }
                "nativeDecodeBytes" if sig == "([BII)[B" => {
                    let bytes = self.byte_array_of(args[0])?;
                    let off = as_i32(args[1])?.max(0) as usize;
                    let len = as_i32(args[2])?.max(0) as usize;
                    let end = (off + len).min(bytes.len());
                    let slice = if off <= end {
                        &bytes[off..end]
                    } else {
                        &[][..]
                    };
                    let decoded = String::from_utf8_lossy(slice).into_owned();
                    let r = self.alloc_byte_array(decoded.as_bytes());
                    Ok(Some(Value::Ref(r)))
                }
                "nativeEncodeChars" if sig == "([C)[B" => {
                    let ar = as_ref(args[0])?;
                    let units: Vec<u16> = match self.obj(ar)? {
                        HeapObject::Array { elems, .. } => elems
                            .iter()
                            .map(|e| as_i32(*e).unwrap_or(0) as u16)
                            .collect(),
                        _ => Vec::new(),
                    };
                    let decoded = decode_utf16_units(&units);
                    let r = self.alloc_byte_array(decoded.as_bytes());
                    Ok(Some(Value::Ref(r)))
                }
                "subSequence" if sig == "(II)Ljava/lang/CharSequence;" => {
                    let s = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    let chars: Vec<char> = s.chars().collect();
                    let start = as_i32(args[1])?;
                    let end = as_i32(args[2])?;
                    if start < 0 || end < start || end as usize > chars.len() {
                        return Err(self.thrown(
                            "Ljava/lang/StringIndexOutOfBoundsException;",
                            &format!("begin {start}, end {end}, length {}", chars.len()),
                        ));
                    }
                    let sub: String = chars[start as usize..end as usize].iter().collect();
                    let r = self.alloc_string(&sub);
                    Ok(Some(Value::Ref(r)))
                }
                "indexOf" if sig == "(Ljava/lang/String;)I" => {
                    let hay = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    let needle = self.string_of(args[1])?;
                    let hc: Vec<char> = hay.chars().collect();
                    let nc: Vec<char> = needle.chars().collect();
                    let mut found = -1i32;
                    if nc.is_empty() {
                        found = 0;
                    } else if nc.len() <= hc.len() {
                        for i in 0..=hc.len() - nc.len() {
                            if hc[i..i + nc.len()] == nc[..] {
                                found = i as i32;
                                break;
                            }
                        }
                    }
                    Ok(Some(Value::Int(found)))
                }
                "valueOf" if sig.starts_with('(') => {
                    let text = match sig.as_str() {
                        "(I)Ljava/lang/String;" => as_i32(args[0])?.to_string(),
                        "(J)Ljava/lang/String;" => as_i64(args[0])?.to_string(),
                        "(D)Ljava/lang/String;" => java_f64_to_string(as_f64(args[0])?),
                        "(F)Ljava/lang/String;" => java_f32_to_string(as_f32(args[0])?),
                        "(Z)Ljava/lang/String;" => (as_i32(args[0])? != 0).to_string(),
                        "(C)Ljava/lang/String;" => char::from_u32(as_i32(args[0])? as u32)
                            .unwrap_or('\u{fffd}')
                            .to_string(),
                        "(Ljava/lang/Object;)Ljava/lang/String;" => {
                            if matches!(args[0], Value::Ref(0)) {
                                "null".to_owned()
                            } else {
                                self.string_of(args[0])?
                            }
                        }
                        _ => return Err(unsupported(mref)),
                    };
                    let r = self.alloc_string(&text);
                    Ok(Some(Value::Ref(r)))
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/lang/StringBuilder;" => match mref.name.as_str() {
                "<init>" => {
                    let r = as_ref(
                        this.ok_or(VmError::InvalidState("StringBuilder.<init> without this"))?,
                    )?;
                    let init = match sig.as_str() {
                        "()V" => String::new(),
                        "(Ljava/lang/String;)V" => self.string_of(args[1])?,
                        _ => return Err(unsupported(mref)),
                    };
                    match self.obj(r)? {
                        HeapObject::StringBuilder(_) => {
                            if let HeapObject::StringBuilder(s) = self.obj_mut(r)? {
                                *s = init;
                            }
                        }
                        HeapObject::Instance { .. } => {
                            let sr = self.alloc_string(&init);
                            self.set_field_by_name(r, "value", Value::Ref(sr));
                        }
                        _ => {}
                    }
                    Ok(None)
                }
                "append" => {
                    let r = as_ref(this.ok_or(VmError::InvalidState("append without this"))?)?;
                    let piece = match sig.as_str() {
                        "(Ljava/lang/String;)Ljava/lang/StringBuilder;" => {
                            self.string_of(args[1])?
                        }
                        "(I)Ljava/lang/StringBuilder;" => as_i32(args[1])?.to_string(),
                        "(J)Ljava/lang/StringBuilder;" => as_i64(args[1])?.to_string(),
                        "(C)Ljava/lang/StringBuilder;" => {
                            let cp = as_i32(args[1])? as u32;
                            char::from_u32(cp).unwrap_or('\u{fffd}').to_string()
                        }
                        _ => return Err(unsupported(mref)),
                    };
                    match self.obj(r)? {
                        HeapObject::StringBuilder(_) => {
                            if let HeapObject::StringBuilder(s) = self.obj_mut(r)? {
                                s.push_str(&piece);
                            }
                        }
                        HeapObject::Instance { .. } => {
                            let cur = self.string_of(Value::Ref(r))?;
                            let sr = self.alloc_string(&format!("{cur}{piece}"));
                            self.set_field_by_name(r, "value", Value::Ref(sr));
                        }
                        _ => {}
                    }
                    Ok(Some(Value::Ref(r)))
                }
                "toString" if sig == "()Ljava/lang/String;" => {
                    let s = self.string_of(this.unwrap_or(Value::Ref(0)))?;
                    let r = self.alloc_string(&s);
                    Ok(Some(Value::Ref(r)))
                }
                "nativeConcat"
                    if sig == "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;" =>
                {
                    let a = self.string_of(args[0])?;
                    let b = self.string_of(args[1])?;
                    let r = self.alloc_string(&format!("{a}{b}"));
                    Ok(Some(Value::Ref(r)))
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/io/PrintStream;" if mref.name == "println" => {
                let text = match sig.as_str() {
                    "()V" => String::new(),
                    "(Ljava/lang/String;)V" | "(Ljava/lang/Object;)V" => self.string_of(args[1])?,
                    "(I)V" => as_i32(args[1])?.to_string(),
                    "(J)V" => as_i64(args[1])?.to_string(),
                    "(Z)V" => (as_i32(args[1])? != 0).to_string(),
                    "(C)V" => char::from_u32(as_i32(args[1])? as u32)
                        .unwrap_or('\u{fffd}')
                        .to_string(),
                    "(F)V" => java_f32_to_string(as_f32(args[1])?),
                    "(D)V" => java_f64_to_string(as_f64(args[1])?),
                    _ => return Err(unsupported(mref)),
                };
                let mut line = text.into_bytes();
                line.push(b'\n');
                self.out
                    .write_all(&line)
                    .map_err(|e| VmError::Io(e.to_string()))?;
                Ok(None)
            }
            "Ljava/io/PrintStream;" if mref.name == "nativeWrite" && sig == "([BZ)V" => {
                let bytes = self.byte_array_of(args[1])?;
                let to_err = as_i32(args[2])? != 0;
                if to_err {
                    let mut err = std::io::stderr().lock();
                    err.write_all(&bytes)
                        .map_err(|e| VmError::Io(e.to_string()))?;
                    let _ = err.flush();
                } else {
                    self.out
                        .write_all(&bytes)
                        .map_err(|e| VmError::Io(e.to_string()))?;
                    let _ = self.out.flush();
                }
                Ok(None)
            }
            "Ljava/lang/Integer;" => match (mref.name.as_str(), sig.as_str()) {
                ("toString", "(I)Ljava/lang/String;") => {
                    let s = as_i32(args[0])?.to_string();
                    let r = self.alloc_string(&s);
                    Ok(Some(Value::Ref(r)))
                }
                ("parseInt", "(Ljava/lang/String;)I") => {
                    let s = self.string_of(args[0])?;
                    match s.parse::<i32>() {
                        Ok(v) => Ok(Some(Value::Int(v))),
                        Err(_) => Err(self.thrown(
                            "Ljava/lang/NumberFormatException;",
                            &format!("For input string: \"{s}\""),
                        )),
                    }
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/lang/Long;" => match (mref.name.as_str(), sig.as_str()) {
                ("toString", "(J)Ljava/lang/String;") => {
                    let s = as_i64(args[0])?.to_string();
                    let r = self.alloc_string(&s);
                    Ok(Some(Value::Ref(r)))
                }
                ("parseLong", "(Ljava/lang/String;)J") => {
                    let s = self.string_of(args[0])?;
                    match s.parse::<i64>() {
                        Ok(v) => Ok(Some(Value::Long(v))),
                        Err(_) => Err(self.thrown(
                            "Ljava/lang/NumberFormatException;",
                            &format!("For input string: \"{s}\""),
                        )),
                    }
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/lang/Math;" if mref.name == "pow" && sig == "(DD)D" => {
                let r = as_f64(args[0])?.powf(as_f64(args[1])?);
                Ok(Some(Value::Long(r.to_bits() as i64)))
            }
            "Ljava/lang/System;" => match (mref.name.as_str(), sig.as_str()) {
                ("currentTimeMillis", "()J") => {
                    let ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    Ok(Some(Value::Long(ms)))
                }
                ("nanoTime", "()J") => {
                    Ok(Some(Value::Long(self.start.elapsed().as_nanos() as i64)))
                }
                ("arraycopy", "(Ljava/lang/Object;ILjava/lang/Object;II)V") => {
                    let src_ref = as_ref(args[0])?;
                    let src_pos = as_i32(args[1])?;
                    let dst_ref = as_ref(args[2])?;
                    let dst_pos = as_i32(args[3])?;
                    let len = as_i32(args[4])?;
                    if src_ref == 0 || dst_ref == 0 {
                        return Err(
                            self.thrown("Ljava/lang/NullPointerException;", "arraycopy null")
                        );
                    }
                    let copied: Vec<Value> = match self.obj(src_ref)? {
                        HeapObject::Array { elems, .. } => {
                            if src_pos < 0 || len < 0 || src_pos + len > elems.len() as i32 {
                                return Err(self.thrown(
                                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                                    "arraycopy source range",
                                ));
                            }
                            elems[src_pos as usize..(src_pos + len) as usize].to_vec()
                        }
                        _ => {
                            return Err(
                                self.thrown("Ljava/lang/ArrayStoreException;", "arraycopy source")
                            )
                        }
                    };
                    match self.obj_mut(dst_ref)? {
                        HeapObject::Array { elems, .. } => {
                            if dst_pos < 0 || dst_pos + len > elems.len() as i32 {
                                return Err(self.thrown(
                                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                                    "arraycopy destination range",
                                ));
                            }
                            elems[dst_pos as usize..(dst_pos + len) as usize]
                                .copy_from_slice(&copied);
                        }
                        _ => {
                            return Err(self.thrown(
                                "Ljava/lang/ArrayStoreException;",
                                "arraycopy destination",
                            ))
                        }
                    }
                    Ok(None)
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/lang/Thread;" => match (mref.name.as_str(), sig.as_str()) {
                ("startNative", "(Ljava/lang/Thread;)V") => {
                    let r = as_ref(args[0])?;
                    self.start_thread(r)?;
                    Ok(None)
                }
                ("joinNative", "(Ljava/lang/Thread;)V") => {
                    let r = as_ref(args[0])?;
                    if let Some(idx) = self.thread_refs.get(&r).copied() {
                        self.thread_action = Some(ThrAction::Join(idx));
                    }
                    Ok(None)
                }
                ("sleep", "(J)V") => {
                    let ms = as_i64(args[0])?.max(0) as u64;
                    self.thread_action =
                        Some(ThrAction::Sleep(Instant::now() + Duration::from_millis(ms)));
                    Ok(None)
                }
                ("yield", "()V") => {
                    self.thread_action = Some(ThrAction::Yield);
                    Ok(None)
                }
                ("currentThread", "()Ljava/lang/Thread;") => {
                    let cur = self.current;
                    if self.threads[cur].object_ref.is_none() {
                        let r = self.alloc_new_instance("Ljava/lang/Thread;");
                        self.threads[cur].object_ref = Some(r);
                        self.thread_refs.insert(r, cur);
                    }
                    Ok(Some(Value::Ref(self.threads[cur].object_ref.unwrap())))
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/lang/Class;" => match (mref.name.as_str(), sig.as_str()) {
                ("getSimpleName", "()Ljava/lang/String;") => {
                    let nm = match this {
                        Some(Value::Ref(r)) if r != 0 => match self.get_field_by_name(r, "name") {
                            Some(v) => self.string_of(v)?,
                            None => match self.obj(r)? {
                                HeapObject::Class(d) => binary_name(d),
                                other => binary_name(&other.descriptor()),
                            },
                        },
                        _ => String::new(),
                    };
                    let simple = nm.rsplit('.').next().unwrap_or(&nm).to_owned();
                    let r = self.alloc_string(&simple);
                    Ok(Some(Value::Ref(r)))
                }
                ("forName", "(Ljava/lang/String;)Ljava/lang/Class;") => {
                    let nm = self.string_of(args[0])?;
                    let desc = descriptor_from_binary(&nm);
                    if self.find_class_any(&desc).is_some() {
                        let r = self.alloc_class(&desc);
                        Ok(Some(Value::Ref(r)))
                    } else {
                        Err(self.thrown("Ljava/lang/ClassNotFoundException;", &nm))
                    }
                }
                ("isInstance", "(Ljava/lang/Object;)Z") => {
                    let class_name = match this {
                        Some(Value::Ref(r)) if r != 0 => match self.get_field_by_name(r, "name") {
                            Some(v) => self.string_of(v)?,
                            None => match self.obj(r)? {
                                HeapObject::Class(d) => d.clone(),
                                other => other.descriptor(),
                            },
                        },
                        _ => return Err(unsupported(mref)),
                    };
                    let desc = descriptor_from_binary(&class_name);
                    let result = match args[1] {
                        Value::Ref(0) => 0,
                        v => {
                            let od = self.descriptor_of(v);
                            i32::from(self.is_instance_of(&od, &desc))
                        }
                    };
                    Ok(Some(Value::Int(result)))
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/lang/Throwable;"
                if mref.name == "nativeToString" && sig == "()Ljava/lang/String;" =>
            {
                let shown = this.map(|v| self.describe_exception(v)).unwrap_or_default();
                let r = self.alloc_string(&shown);
                Ok(Some(Value::Ref(r)))
            }
            "Ljava/io/FileOutputStream;" => match mref.name.as_str() {
                "openNative" if sig == "(Ljava/lang/String;)I" => {
                    let path = self.string_of(args[0])?;
                    match std::fs::File::create(&path) {
                        Ok(f) => {
                            let fd = self.next_fd;
                            self.next_fd += 1;
                            self.file_outputs.insert(fd, Box::new(f));
                            Ok(Some(Value::Int(fd)))
                        }
                        Err(e) => Err(self.thrown("Ljava/io/IOException;", &e.to_string())),
                    }
                }
                "writeNative" if sig == "([B)V" => {
                    let r = as_ref(this.ok_or(VmError::InvalidState("writeNative without this"))?)?;
                    let fd = self
                        .get_field_by_name(r, "fd")
                        .map(as_i32)
                        .transpose()?
                        .unwrap_or(-1);
                    let bytes = self.byte_array_of(args[1])?;
                    match self.file_outputs.get_mut(&fd) {
                        Some(w) => match w.write_all(&bytes) {
                            Ok(()) => Ok(None),
                            Err(e) => Err(self.thrown("Ljava/io/IOException;", &e.to_string())),
                        },
                        None => Err(self.thrown("Ljava/io/IOException;", "stream closed")),
                    }
                }
                "closeNative" if sig == "()V" => {
                    let r = as_ref(this.ok_or(VmError::InvalidState("closeNative without this"))?)?;
                    let fd = self
                        .get_field_by_name(r, "fd")
                        .map(as_i32)
                        .transpose()?
                        .unwrap_or(-1);
                    self.file_outputs.remove(&fd);
                    Ok(None)
                }
                _ => Err(unsupported(mref)),
            },
            "Ljava/io/FileInputStream;" => match mref.name.as_str() {
                "openNative" if sig == "(Ljava/lang/String;)I" => {
                    let path = self.string_of(args[0])?;
                    match std::fs::File::open(&path) {
                        Ok(f) => {
                            let fd = self.next_fd;
                            self.next_fd += 1;
                            self.file_inputs.insert(fd, Box::new(f));
                            Ok(Some(Value::Int(fd)))
                        }
                        Err(e) => Err(self.thrown("Ljava/io/IOException;", &e.to_string())),
                    }
                }
                "readNative" if sig == "()I" => {
                    let r = as_ref(this.ok_or(VmError::InvalidState("readNative without this"))?)?;
                    let fd = self
                        .get_field_by_name(r, "fd")
                        .map(as_i32)
                        .transpose()?
                        .unwrap_or(-1);
                    match self.file_inputs.get_mut(&fd) {
                        Some(rd) => {
                            let mut buf = [0u8; 1];
                            match rd.read(&mut buf) {
                                Ok(0) => Ok(Some(Value::Int(-1))),
                                Ok(_) => Ok(Some(Value::Int(i32::from(buf[0])))),
                                Err(e) => Err(self.thrown("Ljava/io/IOException;", &e.to_string())),
                            }
                        }
                        None => Err(self.thrown("Ljava/io/IOException;", "stream closed")),
                    }
                }
                "closeNative" if sig == "()V" => {
                    let r = as_ref(this.ok_or(VmError::InvalidState("closeNative without this"))?)?;
                    let fd = self
                        .get_field_by_name(r, "fd")
                        .map(as_i32)
                        .transpose()?
                        .unwrap_or(-1);
                    self.file_inputs.remove(&fd);
                    Ok(None)
                }
                _ => Err(unsupported(mref)),
            },
            "Landroid/graphics/Canvas;" => match mref.name.as_str() {
                "nativeDrawRect" if sig == "(FFFFI)V" => {
                    if debug_enabled() {
                        eprintln!(
                            "[vm] nativeDrawRect fb={:?} args={:?}",
                            self.framebuffer.as_ref().map(|f| (f.width, f.height)),
                            &args[1..]
                        );
                    }
                    if let Some(fb) = self.framebuffer.as_mut() {
                        fb.fill_rect(
                            as_f32(args[1])?,
                            as_f32(args[2])?,
                            as_f32(args[3])?,
                            as_f32(args[4])?,
                            as_i32(args[5])? as u32,
                        );
                    }
                    Ok(None)
                }
                "nativeDrawRoundRect" if sig == "(FFFFFI)V" => {
                    if let Some(fb) = self.framebuffer.as_mut() {
                        let (l, t, r, b) = (
                            as_f32(args[1])?,
                            as_f32(args[2])?,
                            as_f32(args[3])?,
                            as_f32(args[4])?,
                        );
                        fb.fill_round_rect(
                            l,
                            t,
                            r - l,
                            b - t,
                            as_f32(args[5])?,
                            as_i32(args[6])? as u32,
                        );
                    }
                    Ok(None)
                }
                "nativeDrawText" if sig == "(Ljava/lang/String;FFLandroid/graphics/Paint;)V" => {
                    let text = self.string_of(args[1])?;
                    let (x, y) = (as_f32(args[2])?, as_f32(args[3])?);
                    let (color, size) = match as_ref(args[4]) {
                        Ok(pr) if pr != 0 => {
                            let c = self
                                .get_field_by_name(pr, "color")
                                .and_then(|v| as_i32(v).ok())
                                .unwrap_or(0xFF00_0000u32 as i32)
                                as u32;
                            let s = self
                                .get_field_by_name(pr, "textSize")
                                .and_then(|v| as_f32(v).ok())
                                .unwrap_or(14.0);
                            (c, s)
                        }
                        _ => (0xFF00_0000, 14.0),
                    };
                    if let Some(fb) = self.framebuffer.as_mut() {
                        fb.draw_text(&text, x, y, size, color);
                    }
                    Ok(None)
                }
                "nativeDrawBitmap" if sig == "(Landroid/graphics/Bitmap;FF)V" => {
                    let bmp = self.bitmap_pixels(args[1]);
                    if let (Some((w, h, pixels)), Some(fb)) = (bmp, self.framebuffer.as_mut()) {
                        fb.draw_bitmap_scaled(
                            &pixels,
                            w,
                            h,
                            as_f32(args[2])?,
                            as_f32(args[3])?,
                            w as f32,
                            h as f32,
                        );
                    }
                    Ok(None)
                }
                "nativeDrawBitmapScaled" if sig == "(Landroid/graphics/Bitmap;FFFF)V" => {
                    let bmp = self.bitmap_pixels(args[1]);
                    if let (Some((w, h, pixels)), Some(fb)) = (bmp, self.framebuffer.as_mut()) {
                        fb.draw_bitmap_scaled(
                            &pixels,
                            w,
                            h,
                            as_f32(args[2])?,
                            as_f32(args[3])?,
                            as_f32(args[4])?,
                            as_f32(args[5])?,
                        );
                    }
                    Ok(None)
                }
                _ => Err(unsupported(mref)),
            },
            "Landroid/content/Context;"
                if mref.name == "getResources" && sig == "()Landroid/content/res/Resources;" =>
            {
                let r = self.alloc_new_instance("Landroid/content/res/Resources;");
                Ok(Some(Value::Ref(r)))
            }
            "Landroid/content/res/Resources;" => match mref.name.as_str() {
                "getString" if sig == "(I)Ljava/lang/String;" => {
                    let id = as_i32(args[1])? as u32;
                    let found = self
                        .apk_archive
                        .as_ref()
                        .and_then(|a| a.resources.as_ref())
                        .and_then(|r| r.lookup_string(id));
                    match found {
                        Some(s) => {
                            let r = self.alloc_string(&s);
                            Ok(Some(Value::Ref(r)))
                        }
                        None => Err(self.thrown(
                            "Landroid/content/res/Resources$NotFoundException;",
                            &format!("Resource ID #0x{id:08x}"),
                        )),
                    }
                }
                "getIdentifier"
                    if sig == "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I" =>
                {
                    let name = self.string_of(args[1])?;
                    let typ = self.string_of(args[2])?;
                    let id = self
                        .apk_archive
                        .as_ref()
                        .and_then(|a| a.resources.as_ref())
                        .and_then(|r| r.lookup_id_by_name(&typ, &name))
                        .unwrap_or(0);
                    Ok(Some(Value::Int(id as i32)))
                }
                "getDrawable" if sig == "(I)Landroid/graphics/drawable/Drawable;" => {
                    let id = as_i32(args[1])? as u32;
                    let decoded: Option<(u32, u32, Vec<u32>)> = {
                        match self.apk_archive.as_ref() {
                            Some(a) => {
                                let path = a.resources.as_ref().and_then(|r| r.lookup_string(id));
                                path.and_then(|p| a.read_entry(&p).ok().flatten())
                                    .and_then(|bytes| gfx::decode_png(&bytes))
                            }
                            None => None,
                        }
                    };
                    let bitmap_ref = match decoded {
                        Some((w, h, pixels)) => {
                            let br = self.alloc_new_instance("Landroid/graphics/Bitmap;");
                            let arr = self.alloc(HeapObject::Array {
                                component: "[I".to_owned(),
                                elems: pixels.iter().map(|p| Value::Int(*p as i32)).collect(),
                            });
                            self.set_field_by_name(br, "width", Value::Int(w as i32));
                            self.set_field_by_name(br, "height", Value::Int(h as i32));
                            self.set_field_by_name(br, "pixels", Value::Ref(arr));
                            br
                        }
                        None => 0,
                    };
                    let dr = self.alloc_new_instance("Landroid/graphics/drawable/Drawable;");
                    self.set_field_by_name(dr, "bitmap", Value::Ref(bitmap_ref));
                    Ok(Some(Value::Ref(dr)))
                }
                _ => Err(unsupported(mref)),
            },
            "Landroid/view/View;" if mref.name == "nativeInvalidate" && sig == "()V" => {
                self.invalidated = true;
                Ok(None)
            }
            "Landroid/app/Activity;" if mref.name == "finish" && sig == "()V" => {
                self.activity_finished = true;
                Ok(None)
            }
            _ => Err(unsupported(mref)),
        })();
        Some(result)
    }

    /// Small indirection so Object.toString's alloc path reads clearly.
    fn alloc_string_prefixed(&mut self, s: &str) -> u32 {
        self.alloc_string(s)
    }

    fn invoke(
        &mut self,
        kind: InvokeKind,
        mref: &MethodRef,
        args: Vec<Value>,
        next_pc: usize,
    ) -> Result<Flow> {
        let is_static = kind == InvokeKind::Static;
        let sig = mref.signature();

        let mut effective: Vec<String> = Vec::new();
        if !is_static {
            effective.push(mref.class.clone());
        }
        effective.extend(mref.proto.params.iter().cloned());

        let start_class = match kind {
            InvokeKind::Virtual | InvokeKind::Interface => match args.first() {
                Some(Value::Ref(r)) if *r != 0 => match self.obj(*r) {
                    Ok(HeapObject::Instance { class, .. }) => class.clone(),
                    _ => mref.class.clone(),
                },
                _ => mref.class.clone(),
            },
            _ => mref.class.clone(),
        };

        // DEX method with code wins; a native/abstract entry (code None)
        // falls through to the host/native bridge below.
        if debug_enabled() && mref.name.to_lowercase().contains("draw") {
            eprintln!(
                "[vm] invoke {} {}->{} args={:?}",
                kind_name(kind),
                mref.class,
                mref.describe(),
                args
            );
        }
        if let Some((dex_index, defining, Some(code))) =
            self.find_method_entry(&start_class, &mref.name, &sig)
        {
            // Caller pc stays on the invoke instruction; resume_pc
            // (the next instruction) is applied when the callee
            // returns. This keeps try-range checks correct.
            self.push_frame_to(
                self.current,
                NewFrame {
                    dex_index,
                    class: defining,
                    name: mref.name.clone(),
                    code,
                    args,
                    effective_types: effective,
                    resume_pc: next_pc,
                    kind: FrameKind::Normal,
                },
            )?;
            return Ok(Flow::Pushed);
        }

        if let Some(host_result) = self.try_host(mref, &args) {
            let ret = host_result?;
            if let Some(f) = self.threads[self.current].frames.last_mut() {
                f.pending = ret;
            }
            self.advance_top(next_pc);
            return Ok(Flow::Continue(next_pc));
        }

        Err(VmError::UnsupportedMethod {
            class: mref.class.clone(),
            name: mref.name.clone(),
            signature: sig,
        })
    }

    // ---------- instruction helpers ----------

    fn word(&self, code: &dex::CodeItem, pc: usize, off: usize) -> Result<u16> {
        code.insns
            .get(pc + off)
            .copied()
            .ok_or(VmError::InvalidState("instruction word out of bounds"))
    }

    fn regs_35c(unit0: u16, unit2: u16) -> Vec<u16> {
        // Verified against dexdump on generated samples: count is the
        // high nibble of unit0, registers are unit2 nibbles low->high,
        // fifth register is bits 8-11 of unit0.
        let count = ((unit0 >> 12) & 0xf) as usize;
        let all = [
            unit2 & 0xf,
            (unit2 >> 4) & 0xf,
            (unit2 >> 8) & 0xf,
            (unit2 >> 12) & 0xf,
            (unit0 >> 8) & 0xf,
        ];
        all.iter().take(count).copied().collect()
    }

    fn args_from_regs(
        &self,
        mref: &MethodRef,
        is_static: bool,
        regs: &[u16],
    ) -> Result<Vec<Value>> {
        let mut values = Vec::with_capacity(regs.len());
        let mut i = 0usize;
        let take = |i: &mut usize| -> Result<Value> {
            let r = regs
                .get(*i)
                .copied()
                .ok_or(VmError::InvalidState("invoke argument missing"))?;
            *i += 1;
            self.reg(r)
        };
        if !is_static {
            values.push(take(&mut i)?);
        }
        for p in &mref.proto.params {
            let v = take(&mut i)?;
            values.push(v);
            if slot_width(p) == 2 {
                let _ = take(&mut i)?;
            }
        }
        Ok(values)
    }

    fn array_of(&self, v: Value, op: &'static str) -> Result<&HeapObject> {
        let r = as_ref(v)?;
        if r == 0 {
            return Err(VmError::NullPointer { op });
        }
        let obj = self.obj(r)?;
        match obj {
            HeapObject::Array { .. } => Ok(obj),
            _ => Err(VmError::TypeMismatch {
                expected: "array",
                found: obj.descriptor(),
            }),
        }
    }

    fn switch_target(
        &self,
        code: &dex::CodeItem,
        pc: usize,
        key: i32,
        packed: bool,
    ) -> Result<Option<usize>> {
        let off = ((self.word(code, pc, 2)? as u32) << 16 | self.word(code, pc, 1)? as u32) as i32;
        let payload_pc = (pc as i32 + off) as usize;
        let w = |i: usize| -> Result<u16> {
            code.insns
                .get(payload_pc + i)
                .copied()
                .ok_or(VmError::InvalidState("switch payload out of bounds"))
        };
        let ident = w(0)?;
        let expect_ident: u16 = if packed { 0x0100 } else { 0x0200 };
        if ident != expect_ident {
            return Err(VmError::InvalidState("bad switch payload ident"));
        }
        let size = w(1)? as usize;
        let i32_at = |units: usize, u: &dyn Fn(usize) -> Result<u16>| -> Result<u32> {
            Ok((u(units + 1)? as u32) << 16 | u(units)? as u32)
        };
        let target =
            |idx: usize, base_units: usize, u: &dyn Fn(usize) -> Result<u16>| -> Result<usize> {
                let rel = i32_at(base_units + 2 * idx, u)? as i32;
                Ok((pc as i32 + rel) as usize)
            };
        if packed {
            let first_key = i32_at(2, &w)?;
            let idx = (key as i64 - first_key as i64) as u32;
            if (idx as usize) < size {
                return Ok(Some(target(idx as usize, 4, &w)?));
            }
            Ok(None)
        } else {
            for i in 0..size {
                if i32_at(2 + 2 * i, &w)? as i32 == key {
                    return Ok(Some(target(i, 2 + 2 * size, &w)?));
                }
            }
            Ok(None)
        }
    }

    fn fill_array_data(&mut self, code: &dex::CodeItem, pc: usize, dest: Value) -> Result<()> {
        let r = as_ref(dest)?;
        if r == 0 {
            return Err(VmError::NullPointer {
                op: "fill-array-data",
            });
        }
        let off = ((self.word(code, pc, 2)? as u32) << 16 | self.word(code, pc, 1)? as u32) as i32;
        let payload_pc = (pc as i32 + off) as usize;
        let src = |i: usize| -> Result<u16> {
            code.insns
                .get(payload_pc + i)
                .copied()
                .ok_or(VmError::InvalidState(
                    "fill-array-data payload out of bounds",
                ))
        };
        if src(0)? != 0x0300 {
            return Err(VmError::InvalidState("bad fill-array-data payload ident"));
        }
        let elem_width = src(1)? as usize;
        let size = ((src(3)? as u32) << 16 | src(2)? as u32) as usize;
        let mut data: Vec<u8> = Vec::with_capacity(size.saturating_mul(elem_width));
        let total_units = size.saturating_mul(elem_width).div_ceil(2);
        for i in 0..total_units {
            let unit = src(4 + i)?;
            data.push((unit & 0xff) as u8);
            data.push((unit >> 8) as u8);
        }
        data.truncate(size.saturating_mul(elem_width));
        let obj = self.obj_mut(r)?;
        let HeapObject::Array { component, elems } = obj else {
            return Err(VmError::TypeMismatch {
                expected: "array",
                found: "non-array".to_owned(),
            });
        };
        if elems.len() < size {
            let dflt = default_for_type(component);
            elems.resize(size, dflt);
        }
        for i in 0..size {
            let chunk = &data[i * elem_width..(i + 1) * elem_width];
            let get = |n: usize| -> u64 {
                let mut v: u64 = 0;
                for (j, b) in chunk.iter().take(n).enumerate() {
                    v |= (*b as u64) << (8 * j);
                }
                v
            };
            elems[i] = match (elem_width, component.as_str()) {
                (1, "Z") | (1, "B") => Value::Int(get(1) as u8 as i8 as i32),
                (1, _) => Value::Int(get(1) as i32),
                (2, "C") => Value::Int(get(2) as u16 as i32),
                (2, _) => Value::Int(get(2) as u16 as i16 as i32),
                (4, _) => Value::Int(get(4) as u32 as i32),
                (_, _) => Value::Long(get(8) as i64),
            };
        }
        Ok(())
    }

    // ---------- main step ----------

    fn step(&mut self, code: &dex::CodeItem, pc: usize, dex_index: usize) -> Result<Flow> {
        let unit0 = self.word(code, pc, 0)?;
        if debug_enabled() {
            if let Ok(frame) = self.cur_frame() {
                if frame.name.to_lowercase().contains("draw") {
                    eprintln!(
                        "[vm] step {}->{} @{} op={:#04x} unit0={unit0:#06x}",
                        frame.class,
                        frame.name,
                        pc,
                        unit0 & 0xff
                    );
                }
            }
        }
        let op = (unit0 & 0xff) as u8;
        let next = pc + dex::opcode::width(op).max(1);
        let a_nib = (unit0 >> 8) & 0xf;
        let b_nib = (unit0 >> 12) & 0xf;
        let aa = (unit0 >> 8) & 0xff;

        match op {
            // ---- moves ----
            0x01 | 0x04 | 0x07 => {
                let v = self.reg(b_nib)?;
                self.set_reg(a_nib, v)?;
            }
            0x02 | 0x05 | 0x08 => {
                let dest = aa;
                let src = self.word(code, pc, 1)?;
                let v = self.reg(src)?;
                self.set_reg(dest, v)?;
            }
            0x03 | 0x06 | 0x09 => {
                let dest = self.word(code, pc, 1)?;
                let src = self.word(code, pc, 2)?;
                let v = self.reg(src)?;
                self.set_reg(dest, v)?;
            }
            0x0a..=0x0c => {
                let pending = self
                    .cur_frame_mut()?
                    .pending
                    .take()
                    .ok_or(VmError::InvalidState(
                        "move-result without a preceding call result",
                    ))?;
                self.set_reg(aa, pending)?;
            }
            0x0d => {
                let exc =
                    self.cur_frame_mut()?
                        .pending_exception
                        .take()
                        .ok_or(VmError::InvalidState(
                            "move-exception without a pending exception",
                        ))?;
                self.set_reg(aa, exc)?;
            }
            // ---- returns ----
            0x0e => return Ok(Flow::Return(None)),
            0x0f..=0x11 => {
                let v = self.reg(aa)?;
                return Ok(Flow::Return(Some(v)));
            }
            // ---- constants ----
            0x12 => {
                let lit = ((unit0 >> 12) as i32) << 28 >> 28;
                self.set_reg(a_nib, Value::Int(lit))?;
            }
            0x13 => {
                let lit = self.word(code, pc, 1)? as i16 as i32;
                self.set_reg(aa, Value::Int(lit))?;
            }
            0x14 => {
                let lit =
                    (self.word(code, pc, 1)? as u32) | ((self.word(code, pc, 2)? as u32) << 16);
                self.set_reg(aa, Value::Int(lit as i32))?;
            }
            0x15 => {
                let lit = (self.word(code, pc, 1)? as i32) << 16;
                self.set_reg(aa, Value::Int(lit))?;
            }
            0x16 => {
                let lit = i64::from(self.word(code, pc, 1)? as i16);
                self.set_wide(aa, Value::Long(lit))?;
            }
            0x17 => {
                let lit = i64::from(
                    (self.word(code, pc, 1)? as u32 | ((self.word(code, pc, 2)? as u32) << 16))
                        as i32,
                );
                self.set_wide(aa, Value::Long(lit))?;
            }
            0x18 => {
                let mut v: u64 = 0;
                for i in 0..4 {
                    v |= (self.word(code, pc, 1 + i)? as u64) << (16 * i);
                }
                self.set_wide(aa, Value::Long(v as i64))?;
            }
            0x19 => {
                let lit = (self.word(code, pc, 1)? as i64) << 48;
                self.set_wide(aa, Value::Long(lit))?;
            }
            0x1a => {
                let idx = self.word(code, pc, 1)? as u32;
                let s = self.dexes[dex_index].string_at(idx)?.to_owned();
                let r = self.alloc_string(&s);
                self.set_reg(aa, Value::Ref(r))?;
            }
            0x1b => {
                let idx = self.word(code, pc, 1)? as u32 | ((self.word(code, pc, 2)? as u32) << 16);
                let s = self.dexes[dex_index].string_at(idx)?.to_owned();
                let r = self.alloc_string(&s);
                self.set_reg(aa, Value::Ref(r))?;
            }
            0x1c => {
                let idx = self.word(code, pc, 1)? as u32;
                let desc = self.dexes[dex_index].type_at(idx)?.to_owned();
                let r = self.alloc_class(&desc);
                self.set_reg(aa, Value::Ref(r))?;
            }
            // ---- monitors: not yet implemented (Fase 2 threads are cooperative) ----
            0x1d | 0x1e => return Err(VmError::UnsupportedOpcode { op, pc }),
            // ---- type checks ----
            0x1f => {
                let idx = self.word(code, pc, 1)? as u32;
                let target = self.dexes[dex_index].type_at(idx)?.to_owned();
                let v = self.reg(aa)?;
                if !matches!(v, Value::Ref(0)) {
                    let r = as_ref(v)?;
                    let desc = self.obj(r)?.descriptor();
                    if !self.is_instance_of(&desc, &target) {
                        return Err(VmError::ClassCast { found: desc });
                    }
                }
            }
            0x20 => {
                let dest = a_nib;
                let src = b_nib;
                let idx = self.word(code, pc, 1)? as u32;
                let target = self.dexes[dex_index].type_at(idx)?.to_owned();
                let v = self.reg(src)?;
                let result = match v {
                    Value::Ref(0) => 0,
                    Value::Ref(r) => {
                        let desc = self.obj(r)?.descriptor();
                        i32::from(self.is_instance_of(&desc, &target))
                    }
                    _ => 0,
                };
                self.set_reg(dest, Value::Int(result))?;
            }
            0x21 => {
                let v = self.reg(b_nib)?;
                let len = match self.array_of(v, "array-length")? {
                    HeapObject::Array { elems, .. } => elems.len() as i32,
                    _ => unreachable!(),
                };
                self.set_reg(a_nib, Value::Int(len))?;
            }
            // ---- allocation ----
            0x22 => {
                let idx = self.word(code, pc, 1)? as u32;
                let desc = self.dexes[dex_index].type_at(idx)?.to_owned();
                if let Some(flow) = self.maybe_init(&desc)? {
                    return Ok(flow);
                }
                let r = self.alloc_new_instance(&desc);
                self.set_reg(aa, Value::Ref(r))?;
            }
            0x23 => {
                let dest = a_nib;
                let size_reg = b_nib;
                let idx = self.word(code, pc, 1)? as u32;
                let component = self.dexes[dex_index].type_at(idx)?.to_owned();
                let size = as_i32(self.reg(size_reg)?)?;
                if size < 0 {
                    return Err(VmError::NegativeArraySize);
                }
                let elem_desc = component.strip_prefix('[').unwrap_or(&component);
                let elems = vec![default_for_type(elem_desc); size as usize];
                let r = self.alloc(HeapObject::Array { component, elems });
                self.set_reg(dest, Value::Ref(r))?;
            }
            0x24 | 0x25 => {
                let (regs_list, type_idx) = if op == 0x24 {
                    let u2 = self.word(code, pc, 2)?;
                    (Self::regs_35c(unit0, u2), self.word(code, pc, 1)? as u32)
                } else {
                    let count = ((unit0 >> 8) & 0xff) as usize;
                    let first = self.word(code, pc, 2)?;
                    let list: Vec<u16> = (0..count as u16).map(|i| first + i).collect();
                    (list, self.word(code, pc, 1)? as u32)
                };
                let component = self.dexes[dex_index].type_at(type_idx)?.to_owned();
                let mut elems = Vec::with_capacity(regs_list.len());
                for r in &regs_list {
                    elems.push(self.reg(*r)?);
                }
                let r = self.alloc(HeapObject::Array { component, elems });
                if let Some(f) = self.threads[self.current].frames.last_mut() {
                    f.pending = Some(Value::Ref(r));
                }
            }
            0x26 => {
                let dest = self.reg(aa)?;
                self.fill_array_data(code, pc, dest)?;
            }
            0x27 => {
                let v = self.reg(aa)?;
                return Err(VmError::Thrown(v));
            }
            // ---- branches ----
            0x28 => {
                let off = (unit0 >> 8) as u8 as i8 as i32;
                return Ok(Flow::Continue((pc as i32 + off) as usize));
            }
            0x29 => {
                let off = self.word(code, pc, 1)? as i16 as i32;
                return Ok(Flow::Continue((pc as i32 + off) as usize));
            }
            0x2a => {
                let off = ((self.word(code, pc, 2)? as u32) << 16 | self.word(code, pc, 1)? as u32)
                    as i32;
                return Ok(Flow::Continue((pc as i32 + off) as usize));
            }
            0x2b | 0x2c => {
                let key = as_i32(self.reg(aa)?)?;
                if let Some(target) = self.switch_target(code, pc, key, op == 0x2b)? {
                    return Ok(Flow::Continue(target));
                }
            }
            // ---- compares producing -1/0/1 ----
            0x2d..=0x31 => {
                let dest = aa;
                let unit1 = self.word(code, pc, 1)?;
                let (ra, rb) = (unit1 & 0xff, (unit1 >> 8) & 0xff);
                let (va, vb) = (self.reg(ra)?, self.reg(rb)?);
                let cmp: i32 = match op {
                    0x2d | 0x2e => cmp_ord(as_f32(va)?, as_f32(vb)?, op == 0x2d),
                    0x2f | 0x30 => cmp_ord(as_f64(va)?, as_f64(vb)?, op == 0x2f),
                    _ => match as_i64(va)?.cmp(&as_i64(vb)?) {
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => 1,
                    },
                };
                self.set_reg(dest, Value::Int(cmp))?;
            }
            // ---- conditional branches, two-register (22t) ----
            0x32..=0x37 => {
                let off = self.word(code, pc, 1)? as i16 as i32;
                let (va, vb) = (self.reg(a_nib)?, self.reg(b_nib)?);
                let take = match op {
                    0x32 => values_equal(va, vb),
                    0x33 => !values_equal(va, vb),
                    0x34 => as_i64(va)? < as_i64(vb)?,
                    0x35 => as_i64(va)? >= as_i64(vb)?,
                    0x36 => as_i64(va)? > as_i64(vb)?,
                    _ => as_i64(va)? <= as_i64(vb)?,
                };
                if take {
                    return Ok(Flow::Continue((pc as i32 + off) as usize));
                }
            }
            // ---- conditional branches, zero-test (21t) ----
            0x38..=0x3d => {
                let off = self.word(code, pc, 1)? as i16 as i32;
                let v = self.reg(aa)?;
                // -1/0/1 for </==/> 0; 2 = unordered (NaN).
                let cmp: i32 = match v {
                    Value::Ref(r) => i32::from(r != 0),
                    Value::Int(i) => match i.cmp(&0) {
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => 1,
                    },
                    Value::Long(l) => match l.cmp(&0) {
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => 1,
                    },
                    Value::Float(f) => f.partial_cmp(&0.0).map_or(2, |o| match o {
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => 1,
                    }),
                    Value::Double(d) => d.partial_cmp(&0.0).map_or(2, |o| match o {
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                        std::cmp::Ordering::Greater => 1,
                    }),
                };
                let take = match op {
                    0x38 => cmp == 0,
                    0x39 => cmp != 0,
                    0x3a => cmp == -1,
                    0x3b => cmp == 0 || cmp == 1,
                    0x3c => cmp == 1,
                    _ => cmp == -1 || cmp == 0,
                };
                if take {
                    return Ok(Flow::Continue((pc as i32 + off) as usize));
                }
            }
            // ---- array access (23x) ----
            0x44..=0x51 => {
                let unit1 = self.word(code, pc, 1)?;
                let rb = unit1 & 0xff;
                let rc = (unit1 >> 8) & 0xff;
                if op <= 0x4a {
                    let arr_v = self.reg(rb)?;
                    let obj = self.array_of(arr_v, "aget")?;
                    let HeapObject::Array { elems, .. } = obj else {
                        unreachable!()
                    };
                    let index = as_i32(self.reg(rc)?)?;
                    let v = elems
                        .get(index as usize)
                        .copied()
                        .ok_or(VmError::ArrayAccess {
                            index,
                            len: elems.len(),
                        })?;
                    self.set_reg(aa, v)?;
                } else {
                    let src = self.reg(aa)?;
                    let arr_v = self.reg(rb)?;
                    let r = as_ref(arr_v)?;
                    if r == 0 {
                        return Err(VmError::NullPointer { op: "aput" });
                    }
                    let index = as_i32(self.reg(rc)?)?;
                    match self.obj_mut(r)? {
                        HeapObject::Array { elems, .. } => {
                            let len = elems.len();
                            let slot = elems
                                .get_mut(index as usize)
                                .ok_or(VmError::ArrayAccess { index, len })?;
                            *slot = src;
                        }
                        other => {
                            return Err(VmError::TypeMismatch {
                                expected: "array",
                                found: other.descriptor(),
                            })
                        }
                    }
                }
            }
            // ---- instance fields (22c) ----
            0x52..=0x5f => {
                let field_idx = self.word(code, pc, 1)? as u32;
                let fref = self.dexes[dex_index].field_at(field_idx)?.clone();
                if op <= 0x58 {
                    let obj_v = self.reg(b_nib)?;
                    let r = as_ref(obj_v)?;
                    if r == 0 {
                        return Err(VmError::NullPointer { op: "iget" });
                    }
                    let v = match self.obj(r)? {
                        HeapObject::Instance { class, fields } => {
                            let layout = self.instance_layout(class);
                            let slot = find_field_slot(&layout, &fref.class, &fref.name)
                                .ok_or_else(|| VmError::UnsupportedField(fref.describe()))?;
                            fields.get(slot).copied().unwrap_or(Value::Int(0))
                        }
                        other => {
                            return Err(VmError::TypeMismatch {
                                expected: "instance",
                                found: other.descriptor(),
                            })
                        }
                    };
                    self.set_reg(a_nib, v)?;
                } else {
                    let src = self.reg(a_nib)?;
                    let obj_v = self.reg(b_nib)?;
                    let r = as_ref(obj_v)?;
                    if r == 0 {
                        return Err(VmError::NullPointer { op: "iput" });
                    }
                    let instance_class = match self.obj(r)? {
                        HeapObject::Instance { class, .. } => class.clone(),
                        other => {
                            return Err(VmError::TypeMismatch {
                                expected: "instance",
                                found: other.descriptor(),
                            })
                        }
                    };
                    let layout = self.instance_layout(&instance_class);
                    let slot = find_field_slot(&layout, &fref.class, &fref.name)
                        .ok_or_else(|| VmError::UnsupportedField(fref.describe()))?;
                    match self.obj_mut(r)? {
                        HeapObject::Instance { fields, .. } => {
                            if slot >= fields.len() {
                                fields.resize(slot + 1, Value::Int(0));
                            }
                            fields[slot] = src;
                        }
                        other => {
                            return Err(VmError::TypeMismatch {
                                expected: "instance",
                                found: other.descriptor(),
                            })
                        }
                    }
                }
            }
            // ---- static fields (21c) ----
            0x60..=0x6d => {
                let field_idx = self.word(code, pc, 1)? as u32;
                let fref = self.dexes[dex_index].field_at(field_idx)?.clone();
                if let Some(flow) = self.maybe_init(&fref.class)? {
                    return Ok(flow);
                }
                if op <= 0x66 {
                    let v = if fref.class == "Ljava/lang/System;"
                        && fref.name == "out"
                        && fref.type_ == "Ljava/io/PrintStream;"
                        && !self.has_framework_class("Ljava/lang/System;")
                    {
                        Value::Ref(self.print_stream_ref)
                    } else if let Some(v) = self.statics.get(&(
                        fref.class.clone(),
                        fref.name.clone(),
                        fref.type_.clone(),
                    )) {
                        *v
                    } else {
                        default_for_type(&fref.type_)
                    };
                    self.set_reg(aa, v)?;
                } else {
                    let v = self.reg(aa)?;
                    self.statics.insert(
                        (fref.class.clone(), fref.name.clone(), fref.type_.clone()),
                        v,
                    );
                }
            }
            // ---- invokes ----
            0x6e..=0x72 | 0x74..=0x78 => {
                let is_range = op >= 0x74;
                let kind = match op & 0x7f {
                    0x6e | 0x74 => InvokeKind::Virtual,
                    0x6f | 0x75 => InvokeKind::Super,
                    0x70 | 0x76 => InvokeKind::Direct,
                    0x71 | 0x77 => InvokeKind::Static,
                    _ => InvokeKind::Interface,
                };
                let method_idx = self.word(code, pc, 1)? as u32;
                let mref = self.dexes[dex_index].method_at(method_idx)?.clone();
                if kind == InvokeKind::Static {
                    if let Some(flow) = self.maybe_init(&mref.class)? {
                        return Ok(flow);
                    }
                }
                let reg_list: Vec<u16> = if is_range {
                    let count = ((unit0 >> 8) & 0xff) as usize;
                    let first = self.word(code, pc, 2)?;
                    (0..count).map(|i| first + i as u16).collect()
                } else {
                    let u2 = self.word(code, pc, 2)?;
                    Self::regs_35c(unit0, u2)
                };
                let args = self.args_from_regs(&mref, kind == InvokeKind::Static, &reg_list)?;
                return self.invoke(kind, &mref, args, next);
            }
            // ---- unary ops and conversions (12x) ----
            // Block starts at 0x7b neg-int (verified with dexdump, Fase 2).
            0x7b..=0x8f => {
                let v = self.reg(b_nib)?;
                let out = match op {
                    0x7b => Value::Int(as_i32(v)?.wrapping_neg()),
                    0x7c => Value::Int(!as_i32(v)?),
                    0x7d => Value::Long(as_i64(v)?.wrapping_neg()),
                    0x7e => Value::Long(!as_i64(v)?),
                    0x7f => Value::Int((-as_f32(v)?).to_bits() as i32),
                    0x80 => Value::Long((-as_f64(v)?).to_bits() as i64),
                    0x81 => Value::Long(i64::from(as_i32(v)?)),
                    0x82 => Value::Int((as_i32(v)? as f32).to_bits() as i32),
                    0x83 => Value::Long(f64::from(as_i32(v)?).to_bits() as i64),
                    0x84 => Value::Int(as_i64(v)? as i32),
                    0x85 => Value::Int((as_i64(v)? as f32).to_bits() as i32),
                    0x86 => Value::Long((as_i64(v)? as f64).to_bits() as i64),
                    0x87 => Value::Int(as_f32(v)? as i32),
                    0x88 => Value::Long(as_f32(v)? as i64),
                    0x89 => Value::Long(f64::from(as_f32(v)?).to_bits() as i64),
                    0x8a => Value::Int(as_f64(v)? as i32),
                    0x8b => Value::Long(as_f64(v)? as i64),
                    0x8c => Value::Int((as_f64(v)? as f32).to_bits() as i32),
                    0x8d => Value::Int(as_i32(v)? as i8 as i32),
                    0x8e => Value::Int(as_i32(v)? as u16 as i32),
                    _ => Value::Int(as_i32(v)? as i16 as i32), // 0x8f int-to-short
                };
                self.set_reg(a_nib, out)?;
            }
            // ---- binary ops (23x) ----
            0x90..=0xaf => {
                let unit1 = self.word(code, pc, 1)?;
                let (ra, rb) = (unit1 & 0xff, (unit1 >> 8) & 0xff);
                let result = self.binop_values(op, self.reg(ra)?, self.reg(rb)?)?;
                self.set_reg(aa, result)?;
            }
            // ---- binary ops /2addr (12x) ----
            0xb0..=0xcf => {
                let base_op = op - 0x20;
                let cur = self.reg(a_nib)?;
                let rhs = self.reg(b_nib)?;
                let result = self.binop_values(base_op, cur, rhs)?;
                self.set_reg(a_nib, result)?;
            }
            // ---- literal binops lit16 (22s) / lit8 (22b) ----
            // lit16: d0..d7 (8 ops); lit8: d8..e2 (11 ops incl. shifts,
            // verified with dexdump shl-int/lit8 at 0xe0 in Fase 3).
            0xd0..=0xe2 => {
                let (dest, src, lit, kind): (u16, u16, i32, u8) = if op <= 0xd7 {
                    let lit = self.word(code, pc, 1)? as i16 as i32;
                    (a_nib, b_nib, lit, op - 0xd0)
                } else {
                    let unit1 = self.word(code, pc, 1)?;
                    let src = unit1 & 0xff;
                    let lit = ((unit1 >> 8) & 0xff) as u8 as i8 as i32;
                    (aa, src, lit, op - 0xd8)
                };
                let v = as_i32(self.reg(src)?)?;
                let result = if kind == 1 {
                    lit.wrapping_sub(v)
                } else {
                    int_binop(kind, v, lit)?
                };
                self.set_reg(dest, Value::Int(result))?;
            }
            0x00 => {}
            _ => return Err(VmError::UnsupportedOpcode { op, pc }),
        }
        Ok(Flow::Continue(next))
    }

    fn binop_values(&self, op: u8, a: Value, b: Value) -> Result<Value> {
        Ok(match op {
            0x90..=0x9a => Value::Int(int_binop(op - 0x90, as_i32(a)?, as_i32(b)?)?),
            0x9b..=0xa5 => Value::Long(long_binop(op - 0x9b, as_i64(a)?, as_i64(b)?)?),
            0xa6..=0xaa => {
                let (x, y) = (as_f32(a)?, as_f32(b)?);
                let r = match op {
                    0xa6 => x + y,
                    0xa7 => x - y,
                    0xa8 => x * y,
                    0xa9 => x / y,
                    _ => x % y,
                };
                Value::Int(r.to_bits() as i32)
            }
            0xab..=0xaf => {
                let (x, y) = (as_f64(a)?, as_f64(b)?);
                let r = match op {
                    0xab => x + y,
                    0xac => x - y,
                    0xad => x * y,
                    0xae => x / y,
                    _ => x % y,
                };
                Value::Long(r.to_bits() as i64)
            }
            _ => return Err(VmError::UnsupportedOpcode { op, pc: 0 }),
        })
    }

    fn alloc_new_instance(&mut self, desc: &str) -> u32 {
        match desc {
            "Ljava/lang/String;" if !self.has_framework_class(desc) => {
                self.alloc(HeapObject::Str(String::new()))
            }
            "Ljava/lang/StringBuilder;" if !self.has_framework_class(desc) => {
                self.alloc(HeapObject::StringBuilder(String::new()))
            }
            _ => {
                let layout = self.instance_layout(desc);
                let fields = layout.iter().map(|(_, _, t)| default_for_type(t)).collect();
                self.alloc(HeapObject::Instance {
                    class: desc.to_owned(),
                    fields,
                })
            }
        }
    }
}

fn unsupported(mref: &MethodRef) -> VmError {
    VmError::UnsupportedMethod {
        class: mref.class.clone(),
        name: mref.name.clone(),
        signature: mref.signature(),
    }
}

fn find_field_slot(layout: &[(String, String, String)], class: &str, name: &str) -> Option<usize> {
    layout
        .iter()
        .position(|(c, n, _)| c == class && n == name)
        .or_else(|| layout.iter().position(|(_, n, _)| n == name))
}

fn cmp_ord<T: PartialOrd>(a: T, b: T, less_is_nan: bool) -> i32 {
    match a.partial_cmp(&b) {
        Some(std::cmp::Ordering::Less) => -1,
        Some(std::cmp::Ordering::Equal) => 0,
        Some(std::cmp::Ordering::Greater) => 1,
        None => {
            if less_is_nan {
                -1
            } else {
                1
            }
        }
    }
}

/// Convenience: parse DEX bytes and run `L<class>;`.main, capturing stdout.
pub fn run_main_capture(dex_bytes: &[u8], class_desc: &str) -> Result<String> {
    let dex = DexFile::parse(dex_bytes)?;
    let mut vm = Vm::new(dex, Vec::new());
    vm.run_main(class_desc)?;
    let bytes = vm.into_writer();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Convenience: as `run_main_capture`, but with several DEX files
/// (framework first, then app) loaded as one classloader.
pub fn run_main_capture_multi(dex_bytes_list: &[&[u8]], class_desc: &str) -> Result<String> {
    let mut dexes = Vec::with_capacity(dex_bytes_list.len());
    for b in dex_bytes_list {
        dexes.push(DexFile::parse(b)?);
    }
    let mut vm = Vm::new_with_dexes(dexes, Vec::new());
    vm.run_main(class_desc)?;
    let bytes = vm.into_writer();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
