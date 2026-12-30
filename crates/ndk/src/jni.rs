#![allow(missing_docs)]

//! JNI bridge (Fase 5).
//!
//! Provides:
//! - The Rust-side `JNIEnv` handle (local/global refs, local frames, classes,
//!   UTF-8 strings, method IDs, exceptions, `RegisterNatives` log).
//! - `JNIFunctionTable`: wired Rust closures backed by `JNIEnv`.
//! - ABI-compatible C `JniNativeEnv` / `JniNativeInterface` (233-slot table
//!   following the public JNI spec) and `JniJavaVm` / `JniInvokeInterface`
//!   so real native `.so` code can invoke `GetEnv`, `FindClass`,
//!   `RegisterNatives`, `NewStringUTF`, `GetStringUTFChars`,
//!   `ReleaseStringUTFChars`, `GetMethodID`, `GetStaticMethodID`,
//!   `ExceptionCheck`/`ExceptionOccurred`/`ExceptionClear`,
//!   `PushLocalFrame`/`PopLocalFrame`, `NewGlobalRef`/`DeleteGlobalRef`,
//!   `DeleteLocalRef`, etc.
//!
//! On Windows x86_64, Android `.so` binaries follow the System V AMD64 ABI,
//! so every C entry point in the JNI tables uses `extern "sysv64"` there and
//! `extern "C"` everywhere else.
//!
//! Clean-room: no AOSP/JNI source copied; slot indices follow the public JNI
//! specification only.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::elf::ElfError;
use crate::execute::{ExecutionError, NativeExecutor};

pub const JNI_OK: i32 = 0;
pub const JNI_ERR: i32 = -1;
pub const JNI_EINVAL: i32 = -13;
pub const JNI_VERSION_1_6: i32 = 0x0001_0006;

const JNI_NATIVE_INTERFACE_SLOTS: usize = 233;

// Public JNI specification slot indices inside JNINativeInterface.
const SLOT_GET_VERSION: usize = 4;
const SLOT_FIND_CLASS: usize = 6;
const SLOT_THROW_NEW: usize = 14;
const SLOT_EXCEPTION_OCCURRED: usize = 15;
const SLOT_EXCEPTION_DESCRIBE: usize = 16;
const SLOT_EXCEPTION_CLEAR: usize = 17;
const SLOT_FATAL_ERROR: usize = 18;
const SLOT_PUSH_LOCAL_FRAME: usize = 19;
const SLOT_POP_LOCAL_FRAME: usize = 20;
const SLOT_NEW_GLOBAL_REF: usize = 21;
const SLOT_DELETE_GLOBAL_REF: usize = 22;
const SLOT_DELETE_LOCAL_REF: usize = 23;
const SLOT_IS_SAME_OBJECT: usize = 24;
const SLOT_NEW_LOCAL_REF: usize = 25;
const SLOT_ENSURE_LOCAL_CAPACITY: usize = 26;
const SLOT_GET_METHOD_ID: usize = 33;
const SLOT_GET_STATIC_METHOD_ID: usize = 113;
const SLOT_NEW_STRING_UTF: usize = 167;
const SLOT_GET_STRING_UTF_LENGTH: usize = 168;
const SLOT_GET_STRING_UTF_CHARS: usize = 169;
const SLOT_RELEASE_STRING_UTF_CHARS: usize = 170;
const SLOT_REGISTER_NATIVES: usize = 215;
const SLOT_UNREGISTER_NATIVES: usize = 216;
const SLOT_GET_JAVA_VM: usize = 219;
const SLOT_EXCEPTION_CHECK: usize = 228;
const SLOT_GET_OBJECT_REF_TYPE: usize = 232;

/// An opaque JNI reference handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JRef(pub u64);

/// A local reference frame entry.
#[derive(Debug, Clone)]
pub struct LocalRef {
    pub handle: JRef,
    pub kind: RefKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    Object,
    Class,
    String,
    Array,
    Throwable,
}

/// A native method dynamically registered via `(*env)->RegisterNatives`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredNative {
    pub class_name: String,
    pub method_name: String,
    pub signature: String,
    /// Callable host address of the native function (`guest ABI`).
    pub fn_ptr: u64,
}

/// A JNI environment handle — one per native thread (MVP: single thread).
#[derive(Debug)]
pub struct JNIEnv {
    pub refs: HashMap<JRef, LocalRef>,
    pub global_refs: HashMap<JRef, LocalRef>,
    pub next: AtomicU64,
    pub pending_exception: Option<String>,
    pub pending_exception_ref: Option<JRef>,
    pub attached_thread: bool,
    pub vm_ptr: u64,
    /// Local reference frames pushed by `PushLocalFrame`.
    pub local_frames: Vec<Vec<JRef>>,
    /// Class name <-> JRef mappings created by `FindClass`.
    pub classes: HashMap<String, JRef>,
    pub class_names: HashMap<JRef, String>,
    /// UTF-8 strings backing `jstring` handles.
    pub strings: HashMap<JRef, String>,
    /// Pinned C strings returned by `GetStringUTFChars`.
    pub pinned_cstrs: HashMap<usize, CString>,
    /// Method IDs issued by `GetMethodID` / `GetStaticMethodID`.
    pub methods: HashMap<u64, (String, String, String)>,
    next_method_id: u64,
    /// Entries registered via `RegisterNatives`.
    pub registered: Vec<RegisteredNative>,
}

impl Default for JNIEnv {
    fn default() -> Self {
        Self::new(0)
    }
}

impl JNIEnv {
    pub fn new(vm_ptr: u64) -> Self {
        Self {
            refs: HashMap::new(),
            global_refs: HashMap::new(),
            next: AtomicU64::new(1),
            pending_exception: None,
            pending_exception_ref: None,
            attached_thread: true,
            vm_ptr,
            local_frames: Vec::new(),
            classes: HashMap::new(),
            class_names: HashMap::new(),
            strings: HashMap::new(),
            pinned_cstrs: HashMap::new(),
            methods: HashMap::new(),
            next_method_id: 1,
            registered: Vec::new(),
        }
    }

    pub fn new_local(&mut self, kind: RefKind) -> JRef {
        let h = JRef(self.next.fetch_add(1, Ordering::Relaxed));
        self.refs.insert(h, LocalRef { handle: h, kind });
        if let Some(frame) = self.local_frames.last_mut() {
            frame.push(h);
        }
        h
    }

    pub fn new_global(&mut self, src: JRef) -> JRef {
        let kind = self.resolve(src).map(|r| r.kind).unwrap_or(RefKind::Object);
        let h = JRef(self.next.fetch_add(1, Ordering::Relaxed));
        self.global_refs.insert(h, LocalRef { handle: h, kind });
        if let Some(cls) = self.class_names.get(&src).cloned() {
            self.class_names.insert(h, cls);
        }
        if let Some(s) = self.strings.get(&src).cloned() {
            self.strings.insert(h, s);
        }
        h
    }

    pub fn delete_global(&mut self, h: JRef) {
        self.global_refs.remove(&h);
        self.class_names.remove(&h);
        self.strings.remove(&h);
    }

    pub fn delete_local(&mut self, h: JRef) {
        self.refs.remove(&h);
        if !self.global_refs.contains_key(&h) {
            self.strings.remove(&h);
        }
    }

    pub fn push_local_frame(&mut self) {
        self.local_frames.push(Vec::new());
    }

    pub fn pop_local_frame(&mut self, result: JRef) -> JRef {
        if let Some(frame) = self.local_frames.pop() {
            for h in frame {
                if h != result {
                    self.delete_local(h);
                }
            }
        }
        result
    }

    pub fn resolve(&self, h: JRef) -> Option<&LocalRef> {
        self.refs.get(&h).or_else(|| self.global_refs.get(&h))
    }

    pub fn find_class(&mut self, name: &str) -> JRef {
        let normalized = name
            .trim_start_matches('L')
            .trim_end_matches(';')
            .replace('.', "/");
        if let Some(&existing) = self.classes.get(&normalized) {
            if self.resolve(existing).is_some() {
                return existing;
            }
        }
        let h = self.new_local(RefKind::Class);
        self.classes.insert(normalized.clone(), h);
        self.class_names.insert(h, normalized);
        h
    }

    pub fn get_method_id(&mut self, cls: JRef, name: &str, sig: &str) -> u64 {
        let cls_name = self.class_names.get(&cls).cloned().unwrap_or_default();
        let id = self.next_method_id;
        self.next_method_id += 1;
        self.methods
            .insert(id, (cls_name, name.to_string(), sig.to_string()));
        id
    }

    pub fn new_string_utf(&mut self, s: &str) -> JRef {
        let h = self.new_local(RefKind::String);
        self.strings.insert(h, s.to_string());
        h
    }

    pub fn get_string_utf(&self, h: JRef) -> Option<&str> {
        self.strings.get(&h).map(|s| s.as_str())
    }

    pub fn pin_string_utf_chars(&mut self, h: JRef) -> Option<*const i8> {
        let s = self.strings.get(&h)?.clone();
        let cstr = CString::new(s).ok()?;
        let ptr = cstr.as_ptr();
        self.pinned_cstrs.insert(ptr as usize, cstr);
        Some(ptr)
    }

    pub fn release_string_utf_chars(&mut self, ptr: *const i8) {
        self.pinned_cstrs.remove(&(ptr as usize));
    }

    pub fn register_natives(
        &mut self,
        cls: JRef,
        methods: &[(String, String, u64)],
    ) -> Result<(), ExecutionError> {
        let cls_name = self
            .class_names
            .get(&cls)
            .cloned()
            .unwrap_or_else(|| "unknown".to_string());
        for (name, sig, fn_ptr) in methods {
            self.registered.retain(|r| {
                !(r.class_name == cls_name && r.method_name == *name && r.signature == *sig)
            });
            self.registered.push(RegisteredNative {
                class_name: cls_name.clone(),
                method_name: name.clone(),
                signature: sig.clone(),
                fn_ptr: *fn_ptr,
            });
        }
        Ok(())
    }

    pub fn throw(&mut self, msg: impl Into<String>) {
        let h = self.new_local(RefKind::Throwable);
        self.pending_exception = Some(msg.into());
        self.pending_exception_ref = Some(h);
    }

    pub fn exception_check(&self) -> bool {
        self.pending_exception.is_some()
    }

    pub fn exception_occurred(&self) -> Option<JRef> {
        self.pending_exception_ref
    }

    pub fn exception_clear(&mut self) {
        self.pending_exception = None;
        self.pending_exception_ref = None;
    }

    pub fn ref_type(&self, h: JRef) -> i32 {
        if h.0 == 0 {
            return 0; // JNIInvalidRefType
        }
        if self.refs.contains_key(&h) {
            return 1; // JNILocalRefType
        }
        if self.global_refs.contains_key(&h) {
            return 2; // JNIGlobalRefType
        }
        0
    }
}

/// Result of attempting to bind a Java `native` method to a `.so` symbol.
#[derive(Debug, Clone)]
pub struct NativeBinding {
    /// Symbol name as it would appear in the `.so` (e.g. `Java_NativeApp_add`).
    pub symbol: String,
    /// Resolved absolute address in the loaded image (if any).
    pub address: Option<u64>,
    /// Whether this is backed by a host shim instead of real `.so` code.
    pub host_shim: bool,
}

/// Resolve a JNI mangled name to a candidate symbol address.
/// `resolver(symbol) -> Option<address>` is supplied by the per-OS executor.
pub fn resolve_jni_native<F>(
    mref_class: &str,
    mref_name: &str,
    _mref_sig: &str,
    resolver: F,
) -> Result<NativeBinding, ElfError>
where
    F: Fn(&str) -> Option<u64>,
{
    let cls = mref_class
        .trim_start_matches('L')
        .trim_end_matches(';')
        .replace('/', "_");
    let symbol = format!("Java_{}_{}", cls, mref_name);
    let address = resolver(&symbol);
    Ok(NativeBinding {
        symbol,
        address,
        host_shim: address.is_none(),
    })
}

/// Global native-method registry shared across the VM.
#[derive(Debug, Default)]
pub struct NativeRegistry {
    /// "class|name|sig" -> bound symbol + optional address.
    bindings: HashMap<String, NativeBinding>,
}

impl NativeRegistry {
    pub fn register(&mut self, key: &str, binding: NativeBinding) -> Option<NativeBinding> {
        self.bindings.insert(key.to_string(), binding)
    }

    pub fn get(&self, key: &str) -> Option<&NativeBinding> {
        self.bindings.get(key)
    }

    pub fn all(&self) -> impl Iterator<Item = (&String, &NativeBinding)> {
        self.bindings.iter()
    }
}

/// Rust-side JNI function table wired to `JNIEnv`.
#[derive(Default)]
#[allow(clippy::type_complexity)]
pub struct JNIFunctionTable {
    pub find_class: Option<Box<dyn Fn(&mut JNIEnv, &str) -> Result<JRef, ExecutionError>>>,
    pub get_method_id:
        Option<Box<dyn Fn(&mut JNIEnv, JRef, &str, &str) -> Result<u64, ExecutionError>>>,
    pub call_void_method:
        Option<Box<dyn Fn(&mut JNIEnv, JRef, u64, &[u64]) -> Result<(), ExecutionError>>>,
    pub new_string_utf: Option<Box<dyn Fn(&mut JNIEnv, &str) -> Result<JRef, ExecutionError>>>,
    pub get_string_utf_chars:
        Option<Box<dyn Fn(&mut JNIEnv, JRef) -> Result<String, ExecutionError>>>,
    pub release_string_utf_chars:
        Option<Box<dyn Fn(&mut JNIEnv, JRef, *const u8) -> Result<(), ExecutionError>>>,
    pub register_natives: Option<
        Box<dyn Fn(&mut JNIEnv, JRef, &[(String, String, u64)]) -> Result<(), ExecutionError>>,
    >,
    pub exception_occurred:
        Option<Box<dyn Fn(&mut JNIEnv) -> Result<Option<JRef>, ExecutionError>>>,
    pub exception_clear: Option<Box<dyn Fn(&mut JNIEnv) -> Result<(), ExecutionError>>>,
    pub delete_local_ref: Option<Box<dyn Fn(&mut JNIEnv, JRef) -> Result<(), ExecutionError>>>,
    pub push_local_frame: Option<Box<dyn Fn(&mut JNIEnv, i32) -> Result<(), ExecutionError>>>,
    pub pop_local_frame: Option<Box<dyn Fn(&mut JNIEnv, JRef) -> Result<JRef, ExecutionError>>>,
}

impl JNIFunctionTable {
    /// Build a table where every entry operates directly on `JNIEnv`.
    pub fn wired_to(_executor: &mut NativeExecutor) -> Self {
        Self {
            find_class: Some(Box::new(|env, name| Ok(env.find_class(name)))),
            get_method_id: Some(Box::new(|env, cls, name, sig| {
                Ok(env.get_method_id(cls, name, sig))
            })),
            call_void_method: Some(Box::new(|_env, _obj, _mid, _args| Ok(()))),
            new_string_utf: Some(Box::new(|env, s| Ok(env.new_string_utf(s)))),
            get_string_utf_chars: Some(Box::new(|env, s| {
                env.get_string_utf(s)
                    .map(|v| v.to_string())
                    .ok_or_else(|| ExecutionError::SymbolNotFound(format!("jstring {}", s.0)))
            })),
            release_string_utf_chars: Some(Box::new(|env, _s, buf| {
                env.release_string_utf_chars(buf as *const i8);
                Ok(())
            })),
            register_natives: Some(Box::new(|env, cls, methods| {
                env.register_natives(cls, methods)
            })),
            exception_occurred: Some(Box::new(|env| Ok(env.exception_occurred()))),
            exception_clear: Some(Box::new(|env| {
                env.exception_clear();
                Ok(())
            })),
            delete_local_ref: Some(Box::new(|env, h| {
                env.delete_local(h);
                Ok(())
            })),
            push_local_frame: Some(Box::new(|env, _cap| {
                env.push_local_frame();
                Ok(())
            })),
            pop_local_frame: Some(Box::new(|env, r| Ok(env.pop_local_frame(r)))),
        }
    }
}

// ---------------------------------------------------------------------------
// ABI-compatible C JNIEnv & JavaVM tables for guest .so code
// ---------------------------------------------------------------------------

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
macro_rules! jni_extern {
    (fn $name:ident ($($arg:ident : $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        unsafe extern "sysv64" fn $name ($($arg : $ty),*) $(-> $ret)? $body
    };
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
macro_rules! jni_extern {
    (fn $name:ident ($($arg:ident : $ty:ty),* $(,)?) $(-> $ret:ty)? $body:block) => {
        unsafe extern "C" fn $name ($($arg : $ty),*) $(-> $ret)? $body
    };
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub type GuestGetEnvFn = unsafe extern "sysv64" fn(*mut c_void, *mut *mut c_void, i32) -> i32;
#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
pub type GuestGetEnvFn = unsafe extern "C" fn(*mut c_void, *mut *mut c_void, i32) -> i32;

#[repr(C)]
pub struct JniInvokeInterface {
    pub reserved0: *mut c_void,
    pub reserved1: *mut c_void,
    pub reserved2: *mut c_void,
    pub destroy_java_vm: *mut c_void,
    pub attach_current_thread: *mut c_void,
    pub detach_current_thread: *mut c_void,
    pub get_env: GuestGetEnvFn,
}

#[repr(C)]
pub struct JniJavaVm {
    pub functions: *const JniInvokeInterface,
    pub env_ptr: *mut c_void,
}

#[repr(C)]
pub struct CNativeMethod {
    pub name: *const i8,
    pub signature: *const i8,
    pub fn_ptr: *const c_void,
}

/// C-facing `JNIEnv`: first field MUST be the pointer to the 233-slot
/// `JNINativeInterface` table so `(*env)->Method(env, ...)` works directly.
#[repr(C)]
pub struct JniNativeEnv {
    pub functions: *const [*const c_void; JNI_NATIVE_INTERFACE_SLOTS],
    pub state: *mut JNIEnv,
    pub java_vm: *mut c_void,
}

unsafe fn env_state<'a>(env: *mut c_void) -> Option<&'a mut JNIEnv> {
    if env.is_null() {
        return None;
    }
    let native = &mut *(env as *mut JniNativeEnv);
    native.state.as_mut()
}

jni_extern!(
    fn jni_get_version(_env: *mut c_void) -> i32 {
        JNI_VERSION_1_6
    }
);

jni_extern!(
    fn jni_find_class(env: *mut c_void, name: *const i8) -> u64 {
        let Some(st) = env_state(env) else { return 0 };
        if name.is_null() {
            return 0;
        }
        let Ok(name_s) = CStr::from_ptr(name).to_str() else {
            return 0;
        };
        st.find_class(name_s).0
    }
);

jni_extern!(
    fn jni_throw_new(env: *mut c_void, _cls: u64, msg: *const i8) -> i32 {
        let Some(st) = env_state(env) else {
            return JNI_ERR;
        };
        let msg_s = if msg.is_null() {
            ""
        } else {
            CStr::from_ptr(msg).to_str().unwrap_or("")
        };
        st.throw(msg_s);
        JNI_OK
    }
);

jni_extern!(
    fn jni_exception_occurred(env: *mut c_void) -> u64 {
        env_state(env)
            .and_then(|st| st.exception_occurred())
            .map(|h| h.0)
            .unwrap_or(0)
    }
);

jni_extern!(
    fn jni_exception_describe(env: *mut c_void) {
        if let Some(st) = env_state(env) {
            if let Some(msg) = &st.pending_exception {
                eprintln!("[jni] pending exception: {msg}");
            }
        }
    }
);

jni_extern!(
    fn jni_exception_clear(env: *mut c_void) {
        if let Some(st) = env_state(env) {
            st.exception_clear();
        }
    }
);

jni_extern!(
    fn jni_fatal_error(_env: *mut c_void, msg: *const i8) -> ! {
        if !msg.is_null() {
            let s = CStr::from_ptr(msg).to_string_lossy();
            eprintln!("[jni] FATAL: {s}");
        }
        std::process::abort()
    }
);

jni_extern!(
    fn jni_push_local_frame(env: *mut c_void, _cap: i32) -> i32 {
        let Some(st) = env_state(env) else {
            return JNI_ERR;
        };
        st.push_local_frame();
        JNI_OK
    }
);

jni_extern!(
    fn jni_pop_local_frame(env: *mut c_void, result: u64) -> u64 {
        let Some(st) = env_state(env) else { return 0 };
        st.pop_local_frame(JRef(result)).0
    }
);

jni_extern!(
    fn jni_new_global_ref(env: *mut c_void, obj: u64) -> u64 {
        if obj == 0 {
            return 0;
        }
        let Some(st) = env_state(env) else { return 0 };
        st.new_global(JRef(obj)).0
    }
);

jni_extern!(
    fn jni_delete_global_ref(env: *mut c_void, obj: u64) {
        if let Some(st) = env_state(env) {
            st.delete_global(JRef(obj));
        }
    }
);

jni_extern!(
    fn jni_delete_local_ref(env: *mut c_void, obj: u64) {
        if let Some(st) = env_state(env) {
            st.delete_local(JRef(obj));
        }
    }
);

jni_extern!(
    fn jni_is_same_object(_env: *mut c_void, a: u64, b: u64) -> u8 {
        u8::from(a == b)
    }
);

jni_extern!(
    fn jni_new_local_ref(env: *mut c_void, obj: u64) -> u64 {
        if obj == 0 {
            return 0;
        }
        let Some(st) = env_state(env) else { return 0 };
        let kind = st
            .resolve(JRef(obj))
            .map(|r| r.kind)
            .unwrap_or(RefKind::Object);
        let h = st.new_local(kind);
        if let Some(cls) = st.class_names.get(&JRef(obj)).cloned() {
            st.class_names.insert(h, cls);
        }
        if let Some(s) = st.strings.get(&JRef(obj)).cloned() {
            st.strings.insert(h, s);
        }
        h.0
    }
);

jni_extern!(
    fn jni_ensure_local_capacity(_env: *mut c_void, _cap: i32) -> i32 {
        JNI_OK
    }
);

jni_extern!(
    fn jni_get_method_id(env: *mut c_void, cls: u64, name: *const i8, sig: *const i8) -> u64 {
        let Some(st) = env_state(env) else { return 0 };
        if name.is_null() || sig.is_null() {
            return 0;
        }
        let Ok(name_s) = CStr::from_ptr(name).to_str() else {
            return 0;
        };
        let Ok(sig_s) = CStr::from_ptr(sig).to_str() else {
            return 0;
        };
        st.get_method_id(JRef(cls), name_s, sig_s)
    }
);

jni_extern!(
    fn jni_new_string_utf(env: *mut c_void, utf: *const i8) -> u64 {
        let Some(st) = env_state(env) else { return 0 };
        if utf.is_null() {
            return 0;
        }
        let s = CStr::from_ptr(utf).to_string_lossy().into_owned();
        st.new_string_utf(&s).0
    }
);

jni_extern!(
    fn jni_get_string_utf_length(env: *mut c_void, s: u64) -> i32 {
        env_state(env)
            .and_then(|st| st.get_string_utf(JRef(s)))
            .map(|v| v.len() as i32)
            .unwrap_or(0)
    }
);

jni_extern!(
    fn jni_get_string_utf_chars(env: *mut c_void, s: u64, is_copy: *mut u8) -> *const i8 {
        let Some(st) = env_state(env) else {
            return std::ptr::null();
        };
        if !is_copy.is_null() {
            *is_copy = 1;
        }
        st.pin_string_utf_chars(JRef(s)).unwrap_or(std::ptr::null())
    }
);

jni_extern!(
    fn jni_release_string_utf_chars(env: *mut c_void, _s: u64, chars: *const i8) {
        if let Some(st) = env_state(env) {
            st.release_string_utf_chars(chars);
        }
    }
);

jni_extern!(
    fn jni_register_natives(
        env: *mut c_void,
        cls: u64,
        methods: *const CNativeMethod,
        n_methods: i32,
    ) -> i32 {
        let Some(st) = env_state(env) else {
            return JNI_ERR;
        };
        if methods.is_null() || n_methods < 0 {
            return JNI_EINVAL;
        }
        let mut parsed = Vec::with_capacity(n_methods as usize);
        for i in 0..n_methods as usize {
            let m = &*methods.add(i);
            if m.name.is_null() || m.signature.is_null() {
                return JNI_EINVAL;
            }
            let Ok(name) = CStr::from_ptr(m.name).to_str() else {
                return JNI_EINVAL;
            };
            let Ok(sig) = CStr::from_ptr(m.signature).to_str() else {
                return JNI_EINVAL;
            };
            parsed.push((name.to_string(), sig.to_string(), m.fn_ptr as u64));
        }
        match st.register_natives(JRef(cls), &parsed) {
            Ok(()) => JNI_OK,
            Err(_) => JNI_ERR,
        }
    }
);

jni_extern!(
    fn jni_unregister_natives(_env: *mut c_void, _cls: u64) -> i32 {
        JNI_OK
    }
);

jni_extern!(
    fn jni_get_java_vm(env: *mut c_void, pvm: *mut *mut c_void) -> i32 {
        if env.is_null() || pvm.is_null() {
            return JNI_EINVAL;
        }
        let native = &*(env as *const JniNativeEnv);
        *pvm = native.java_vm;
        JNI_OK
    }
);

jni_extern!(
    fn jni_exception_check(env: *mut c_void) -> u8 {
        env_state(env)
            .map(|st| u8::from(st.exception_check()))
            .unwrap_or(0)
    }
);

jni_extern!(
    fn jni_get_object_ref_type(env: *mut c_void, obj: u64) -> i32 {
        env_state(env).map(|st| st.ref_type(JRef(obj))).unwrap_or(0)
    }
);

jni_extern!(
    fn java_vm_get_env(vm: *mut c_void, penv: *mut *mut c_void, _version: i32) -> i32 {
        if vm.is_null() || penv.is_null() {
            return JNI_EINVAL;
        }
        let vm_ref = &*(vm as *const JniJavaVm);
        *penv = vm_ref.env_ptr;
        JNI_OK
    }
);

fn build_native_interface_table() -> Box<[*const c_void; JNI_NATIVE_INTERFACE_SLOTS]> {
    let mut table = Box::new([std::ptr::null(); JNI_NATIVE_INTERFACE_SLOTS]);
    table[SLOT_GET_VERSION] = jni_get_version as *const () as *const c_void;
    table[SLOT_FIND_CLASS] = jni_find_class as *const () as *const c_void;
    table[SLOT_THROW_NEW] = jni_throw_new as *const () as *const c_void;
    table[SLOT_EXCEPTION_OCCURRED] = jni_exception_occurred as *const () as *const c_void;
    table[SLOT_EXCEPTION_DESCRIBE] = jni_exception_describe as *const () as *const c_void;
    table[SLOT_EXCEPTION_CLEAR] = jni_exception_clear as *const () as *const c_void;
    table[SLOT_FATAL_ERROR] = jni_fatal_error as *const () as *const c_void;
    table[SLOT_PUSH_LOCAL_FRAME] = jni_push_local_frame as *const () as *const c_void;
    table[SLOT_POP_LOCAL_FRAME] = jni_pop_local_frame as *const () as *const c_void;
    table[SLOT_NEW_GLOBAL_REF] = jni_new_global_ref as *const () as *const c_void;
    table[SLOT_DELETE_GLOBAL_REF] = jni_delete_global_ref as *const () as *const c_void;
    table[SLOT_DELETE_LOCAL_REF] = jni_delete_local_ref as *const () as *const c_void;
    table[SLOT_IS_SAME_OBJECT] = jni_is_same_object as *const () as *const c_void;
    table[SLOT_NEW_LOCAL_REF] = jni_new_local_ref as *const () as *const c_void;
    table[SLOT_ENSURE_LOCAL_CAPACITY] = jni_ensure_local_capacity as *const () as *const c_void;
    table[SLOT_GET_METHOD_ID] = jni_get_method_id as *const () as *const c_void;
    table[SLOT_GET_STATIC_METHOD_ID] = jni_get_method_id as *const () as *const c_void;
    table[SLOT_NEW_STRING_UTF] = jni_new_string_utf as *const () as *const c_void;
    table[SLOT_GET_STRING_UTF_LENGTH] = jni_get_string_utf_length as *const () as *const c_void;
    table[SLOT_GET_STRING_UTF_CHARS] = jni_get_string_utf_chars as *const () as *const c_void;
    table[SLOT_RELEASE_STRING_UTF_CHARS] =
        jni_release_string_utf_chars as *const () as *const c_void;
    table[SLOT_REGISTER_NATIVES] = jni_register_natives as *const () as *const c_void;
    table[SLOT_UNREGISTER_NATIVES] = jni_unregister_natives as *const () as *const c_void;
    table[SLOT_GET_JAVA_VM] = jni_get_java_vm as *const () as *const c_void;
    table[SLOT_EXCEPTION_CHECK] = jni_exception_check as *const () as *const c_void;
    table[SLOT_GET_OBJECT_REF_TYPE] = jni_get_object_ref_type as *const () as *const c_void;
    table
}

/// Owns a live ABI-compatible `JavaVM` + `JNIEnv` pair for synchronous native
/// invocations (`JNI_OnLoad` and Java `native` calls).
pub struct LiveJniContext {
    table_ptr: *mut [*const c_void; JNI_NATIVE_INTERFACE_SLOTS],
    invoke_ptr: *mut JniInvokeInterface,
    env_ptr: *mut JniNativeEnv,
    vm_ptr: *mut JniJavaVm,
    state_ptr: *mut JNIEnv,
}

impl LiveJniContext {
    pub fn new(vm_id: u64) -> Self {
        let table_ptr = Box::into_raw(build_native_interface_table());
        let state_ptr = Box::into_raw(Box::new(JNIEnv::new(vm_id)));
        let invoke_ptr = Box::into_raw(Box::new(JniInvokeInterface {
            reserved0: std::ptr::null_mut(),
            reserved1: std::ptr::null_mut(),
            reserved2: std::ptr::null_mut(),
            destroy_java_vm: std::ptr::null_mut(),
            attach_current_thread: std::ptr::null_mut(),
            detach_current_thread: std::ptr::null_mut(),
            get_env: java_vm_get_env,
        }));
        let env_ptr = Box::into_raw(Box::new(JniNativeEnv {
            functions: table_ptr,
            state: state_ptr,
            java_vm: std::ptr::null_mut(),
        }));
        let vm_ptr = Box::into_raw(Box::new(JniJavaVm {
            functions: invoke_ptr,
            env_ptr: env_ptr as *mut c_void,
        }));
        unsafe {
            (*env_ptr).java_vm = vm_ptr as *mut c_void;
        }
        Self {
            table_ptr,
            invoke_ptr,
            env_ptr,
            vm_ptr,
            state_ptr,
        }
    }

    pub fn java_vm_raw(&self) -> *mut c_void {
        self.vm_ptr as *mut c_void
    }

    pub fn jni_env_raw(&self) -> *mut c_void {
        self.env_ptr as *mut c_void
    }

    pub fn state_mut(&mut self) -> &mut JNIEnv {
        unsafe { &mut *self.state_ptr }
    }

    pub fn take_registered(&mut self) -> Vec<RegisteredNative> {
        std::mem::take(&mut self.state_mut().registered)
    }
}

impl Drop for LiveJniContext {
    fn drop(&mut self) {
        unsafe {
            drop(Box::from_raw(self.vm_ptr));
            drop(Box::from_raw(self.env_ptr));
            drop(Box::from_raw(self.invoke_ptr));
            drop(Box::from_raw(self.state_ptr));
            drop(Box::from_raw(self.table_ptr));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execute::NativeExecutor;

    #[test]
    fn env_local_refs() {
        let mut env = JNIEnv::new(0);
        let h1 = env.new_local(RefKind::Object);
        let h2 = env.new_local(RefKind::Class);
        assert!(env.resolve(h1).is_some());
        assert!(env.resolve(h2).is_some());
        env.delete_local(h1);
        assert!(env.resolve(h1).is_none());
        assert!(env.resolve(h2).is_some());
    }

    #[test]
    fn resolve_jni_symbol() {
        let binding = resolve_jni_native("LNativeApp;", "add", "(II)I", |sym| {
            if sym == "Java_NativeApp_add" {
                Some(0x1234)
            } else {
                None
            }
        })
        .unwrap();
        assert_eq!(binding.symbol, "Java_NativeApp_add");
        assert_eq!(binding.address, Some(0x1234));
        assert!(!binding.host_shim);
    }

    #[test]
    fn resolve_jni_symbol_missing_is_shim() {
        let binding = resolve_jni_native("LNativeApp;", "add", "(II)I", |_| None).unwrap();
        assert_eq!(binding.symbol, "Java_NativeApp_add");
        assert_eq!(binding.address, None);
        assert!(binding.host_shim);
    }

    #[test]
    fn registry_roundtrip() {
        let mut reg = NativeRegistry::default();
        let b = NativeBinding {
            symbol: "Java_NativeApp_add".into(),
            address: Some(0x1000),
            host_shim: false,
        };
        reg.register("LNativeApp;|add|(II)I", b.clone());
        assert_eq!(
            reg.get("LNativeApp;|add|(II)I").unwrap().symbol,
            "Java_NativeApp_add"
        );
        assert_eq!(reg.all().count(), 1);
    }

    #[test]
    fn function_table_wired_to_executor() {
        let mut exec = NativeExecutor::new();
        let table = JNIFunctionTable::wired_to(&mut exec);
        let mut env = JNIEnv::new(0);

        let cls = table.find_class.unwrap()(&mut env, "java/lang/String").unwrap();
        let mid = table.get_method_id.unwrap()(&mut env, cls, "length", "()I").unwrap();
        assert!(mid > 0);

        let s = table.new_string_utf.unwrap()(&mut env, "nyawit").unwrap();
        assert_eq!(
            table.get_string_utf_chars.unwrap()(&mut env, s).unwrap(),
            "nyawit"
        );

        table.register_natives.unwrap()(
            &mut env,
            cls,
            &[("nativeFn".into(), "(II)I".into(), 0xdead_beef)],
        )
        .unwrap();
        assert_eq!(env.registered.len(), 1);
        assert_eq!(env.registered[0].class_name, "java/lang/String");

        table.push_local_frame.unwrap()(&mut env, 8).unwrap();
        let temp = env.new_local(RefKind::Object);
        let kept = env.new_local(RefKind::Object);
        let popped = table.pop_local_frame.unwrap()(&mut env, kept).unwrap();
        assert_eq!(popped, kept);
        assert!(env.resolve(temp).is_none());
        assert!(env.resolve(kept).is_some());
    }

    #[test]
    fn live_jni_context_slots_and_register_natives() {
        let mut ctx = LiveJniContext::new(42);
        let vm_ptr = ctx.java_vm_raw();
        let mut env_out: *mut c_void = std::ptr::null_mut();
        unsafe {
            let vm = &*(vm_ptr as *const JniJavaVm);
            let iface = &*vm.functions;
            assert_eq!(
                (iface.get_env)(vm_ptr, &mut env_out, JNI_VERSION_1_6),
                JNI_OK
            );
            assert_eq!(env_out, ctx.jni_env_raw());

            let cls_name = b"NativeApp\0";
            let cls = jni_find_class(env_out, cls_name.as_ptr() as *const i8);
            assert!(cls > 0);

            let m_name = b"add\0";
            let m_sig = b"(II)I\0";
            let entry = CNativeMethod {
                name: m_name.as_ptr() as *const i8,
                signature: m_sig.as_ptr() as *const i8,
                fn_ptr: 0x123456 as *const c_void,
            };
            assert_eq!(jni_register_natives(env_out, cls, &entry, 1), JNI_OK);
            assert_eq!(jni_get_version(env_out), JNI_VERSION_1_6);
        }
        let regs = ctx.take_registered();
        assert_eq!(regs.len(), 1);
        assert_eq!(regs[0].class_name, "NativeApp");
        assert_eq!(regs[0].method_name, "add");
        assert_eq!(regs[0].signature, "(II)I");
        assert_eq!(regs[0].fn_ptr, 0x123456);
    }
}
