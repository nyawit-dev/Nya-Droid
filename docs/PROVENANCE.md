# PROVENANCE — clean-room log

Policy (plan §1.3, §9.1): implement from specifications and black-box
observation. Never copy code or assets from AOSP or reference projects
into this repository. Anything consulted is recorded here.

## Fase 0 (2026-12-30)

| Source | What was taken from it | Copied? |
|---|---|---|
| DEX file format specification (`source.android.com/docs/core/runtime/dex-format`) | Header layout, id sections, class defs/data, code items, map list, MUTF-8 strings, Adler-32 header checksum | No — parser written from the spec |
| Dalvik bytecode instruction-format descriptions (published spec knowledge) | Opcode numbers, instruction widths/formats, register encoding | No — and see correction below |
| `dexdump` output (Android SDK build-tools 35.0.1) on self-generated sample programs | Black-box verification of opcode numbers/formats used by the VM and printer | No code taken; output used as a test oracle |
| `javac` (Android Studio bundled JBR, OpenJDK 25) + `d8` (SDK build-tools 35.0.1, Apache-2.0 tool) | Building `examples/hello/hello.dex` and `examples/calc/calc.dex` from original Java sources written for this project | Tools only; generated `.dex` fixtures are build artifacts of our own sources |
| Adler-32 algorithm (zlib/RFC 1950 general algorithm knowledge) | Header checksum verification | No code taken |

Reference projects listed in plan §10 (Tinydroid, Shiraz, RustyDroid,
dalvikvm, Gesher, Waydroid, Wine) were **not** consulted for code or
design details in Fase 0; they remain landscape references only unless
a future entry here says otherwise.

### Corrections established empirically during Fase 0

Initial opcode guesses for the allocation/branch block were wrong.
Verified with `dexdump` on generated probes (kept out of the repo;
regenerable from any shell with javac+d8):

- `0x24` filled-new-array, `0x25` filled-new-array/range,
  `0x26` fill-array-data, `0x27` throw, `0x28` goto,
  `0x29` goto/16, `0x2a` goto/32, `0x2b` packed-switch,
  `0x2c` sparse-switch, `0x2d..0x30` float/double compares,
  `0x31` cmp-long, `0x32..0x37` if-eq..if-le, `0x38..0x3d` if-*z.
- `array-length` (0x21) is format 12x (1 code unit), not 23x.
- 35c invoke register list: count = high nibble of unit 0, registers
  are unit 2 nibbles low→high, fifth register is bits 8–11 of unit 0.

These are encoded in `crates/dex/src/opcode.rs`.

### Environment note

The `.dex` fixtures committed under `examples/` were generated on the
project owner's Windows machine (Android Studio Canary JBR OpenJDK
25.0.5.1, `javac --release 8`, SDK build-tools 35.0.1 `d8`). They are
regenerable on any OS with `examples/build-samples.ps1` (Windows) or
`examples/build-samples.sh` (Linux/macOS); CI does not regenerate them.

## Fase 1 (2026-12-30)

| Source | What was taken from it | Copied? |
|---|---|---|
| ZIP/APK container format knowledge + the `zip` crate v2.6.1 (MIT, see `THIRD_PARTY.md`) | Opening APKs (STORED and DEFLATE entries — sample manifest is deflated) | Dependency only, recorded in THIRD_PARTY.md |
| Binary XML (AXML) format descriptions | Chunk types, string pools, start/end elements, typed values | No — parser written from the spec |
| `aapt dump xmltree` / `aapt dump badging` output (SDK build-tools) on self-generated + local SDK overlay APKs | Black-box oracles: android attribute resource ids (`versionCode=0x0101021b`, `minSdkVersion=0x0101020c`, …) and badging fields to match | No code taken |
| Byte-level inspection of self-generated `resources.arsc` + an SDK overlay APK, cross-checked with `aapt2 dump resources` | arsc layout: package header fields at +268/+276, entry offsets at chunk `header_size`, entries at `entries_start + offset`, string values in the global pool | No code taken |
| `javac -source 8` + `d8` + `aapt2 link` + `aapt add` + `zipalign` (build-tools, script picks newest installed) | Building `examples/apk-sample/sample.apk` from original sources in that directory | Tools only; fixture is our own build artifact |

Corrections established empirically during Fase 1:

- AXML chunk types are: string pool 0x0001, resource map **0x0180**,
  namespace start 0x0100, namespace end 0x0101, start element 0x0102,
  end element 0x0103, cdata 0x0104. (Our first guess was off by one.)
- `Res_value` type codes: dimension = 0x05, fraction = 0x06,
  boolean = 0x12; 0x1c..0x1f are colors, not dimension/fraction.
- Type chunks with flag 0x02 (sparse, found in real SDK overlay APKs
  built by newer aapt2): offset array holds u16 offsets in 4-byte
  units from `entries_start`; entries are compact 8 bytes
  `[key u16][value-size u8][dataType u8][data u32]`. Covered by a
  synthetic regression test (`crates/apk/tests/resources_sparse.rs`)
  plus manual `nyctl inspect` vs `aapt dump badging` comparisons on
  6 local SDK overlay APKs (all fields matched; those APKs were used
  as local oracles only and are not committed).
- `aapt dump badging` synthesizes an implied `android.hardware.faketouch`
  feature for apps that do not declare it; `nyctl inspect` reports
  declared manifest data only.

## Fase 2 (2026-12-30)

| Source | What was taken from it | Copied? |
|---|---|---|
| Published DEX bytecode descriptions + `dexdump` output on generated samples | Exception/tries layout, `<clinit>` and frame semantics, unop/conversion opcodes | No code taken; dexdump used as oracle |
| `javac` + `d8` (build tools) | Building `framework/framework.dex` and `examples/fase2/app.dex` from original Java sources written for this project (`framework/src`, `examples/fase2`) | Tools only |

Framework scope (all original clean-room Java in `framework/src`):
`java.lang` Object/String/StringBuilder/Math/Integer/Long/System/
Throwable + exception hierarchy/Class/Thread/Runnable;
`java.util` ArrayList/HashMap/Objects/Optional/NoSuchElementException;
`java.io` streams (OutputStream/InputStream/ByteArrayOutputStream/
PrintStream/File/FileInputStream/FileOutputStream/IOException).
Primitives are `native` methods implemented by the VM host; there is
no libcore/OpenJDK code in these sources.

Corrections established empirically during Fase 2:

- TryItem is 8 bytes (`start_addr u32, insn_count u16, handler_off
  u16`) and `handler_off` is relative to the start of the encoded
  catch-handler list that follows the tries. Verified against
  dexdump on a generated try/catch/finally sample.
- The unop/conversion block starts at 0x7b (`neg-int`); conversions
  end at `int-to-short` (0x8f). (Our Fase 0 table was off by one.)
- d8 optimizes `throw new NullPointerException()` into
  `const/4 0; throw` (throwing null yields an NPE at runtime);
  the VM materializes that case accordingly.
- DEX registers are untyped bit patterns: floats/doubles are stored
  as IEEE bits in Int/Long slots and reinterpreted by float/double
  operations (found via `Math.pow` returning Infinity under numeric
  conversion). Frame/invoke handling preserves the patterns.
- Constructors cannot be `native` in Java: framework `String`
  constructors delegate to private native decode/encode helpers.

Threading note: `java.lang.Thread` runs on a cooperative scheduler
over per-thread frame stacks (`start`/`yield`/`sleep`/`join`), not
parallel OS threads sharing the heap; that is a deliberate Fase 2
scope limit (see plan Fase 2 risk note) and is documented in
`crates/vm/src/lib.rs`.

## Fase 3 (2026-12-30)

| Source | What was taken from it | Copied? |
|---|---|---|
| Published Android UI API knowledge (View measure/layout/draw protocol, MotionEvent, MeasureSpec packing) + `dexdump` on generated samples | Clean-room `android.*` framework classes in `framework/src/android` (View/ViewGroup/TextView/Button/ImageView/LinearLayout/FrameLayout/Activity/Context/Resources/Bundle, graphics Canvas/Paint/Bitmap/Drawable) | No AOSP code; all Java sources are original |
| `javac` + `d8` (build tools) | Rebuilding `framework/framework.dex` and `examples/fase3/app3.dex` from original sources | Tools only |
| wgpu/winit/fontdb/fontdue/png/pollster crates (see THIRD_PARTY.md) | Window surface presentation, system-font discovery, glyph rasterization, PNG decode/encode | Dependencies only |

Corrections/notes established empirically during Fase 3:

- `shl/shr/ushr-int/lit8` exist at 0xe0/0xe1/0xe2 (the lit8 family has
  11 ops; lit16 has 8). Found via MeasureSpec bit-packing failing with
  "unsupported opcode 0xe0", verified with dexdump.
- Sample/current APKs compiled against android.jar reference
  `java.lang.CharSequence` (e.g. `TextView.setText(CharSequence)`);
  the framework therefore includes CharSequence and String implements
  it. AndroidX/Jetpack Compose remain out of scope for Fase 3.
- Host-initiated VM calls (`call_virtual`) after `run_main` completes
  must revive the main thread from Finished, otherwise the scheduler
  exits without executing the new frame (found by the draw test).
- WGSL local variable named `sampler` is a reserved keyword and
  panics wgpu validation; presenter shader uses `frame_samp`.
- Text rendering uses fontdue behind the gfx abstraction for Fase 3
  (Latin, no shaping); plan §3.5's swash+rustybuzz remains the target
  for complex-script shaping in a later phase.
- Windowed boot was verified locally on Windows (real GPU surface,
  ~62 fps steady in a debug build over a 4 s run); macOS/Linux windowed
  paths are compile-verified here and run-verified via CI artifacts
  only after the repo is pushed.

## Fase 4 (2026-12-30)

| Source | What was taken from it | Copied? |
|---|---|---|
| Black-box observation of real `adb` client (platform-tools 37.0.4) connecting to a local TCP listener on Windows | ADB wire facts: client sends `CNXN` (0x4e584e43) version 0x01000001 / maxdata 0x100000 with `host::features=...` identity; device replies with `CNXN` + `device::ro.product.*;features=...` banner; services opened via `OPEN` carry `shell:<cmd>`, `exec:<cmd>`, `sync:`; stream data flows in `WRTE`/`OKAY`/`CLSE` packets (24-byte little-endian header: cmd,arg0,arg1,data_len,data_crc32,magic=cmd^0xffffffff); `adb install` (modern) streams APK bytes over `exec:cmd package install -S <size>` | No code copied; only observed on-the-wire behavior |
| Published ADB protocol knowledge (packet names/fields as exercised above) | Minimal device-side server implementing CNXN/OPEN/OKAY/WRTE/CLSE, shell/exec command dispatch, and sync SEND/STAT for push | No AOSP/adb source copied; implementation is original |

Notes:
- `adb install` on modern platform-tools uses streaming install
  (`exec:cmd package 'install' -S <n>` + raw APK bytes on the stream),
  not only legacy push+pm; the server supports both the streaming form
  and a simple `pm install <path>` shell path.
- Forward/reverse port tunneling is handled by the host adb server, not
  the device daemon, so it is out of scope for the device-side crate.
- The VM/file handles inside the engine are not `Send` (boxed trait
  objects), so the ADB server runs connections sequentially (MVP).

## Fase 5 (Linux x86_64 execution groundwork, 2026-12-30)

| Source | What was taken from it | Copied? |
|---|---|---|
| ELF64 format (public spec) + Android ABI naming (`arm64-v8a`, `x86_64`) | Clean-room parser/loader (ELF header/PHDR/SHDR/dynamic/dynsym/rela, PT_LOAD mapping, DT_NEEDED) and host-ABI selection | No third-party code copied; implementation original |
| System V AMD64 ABI + Linux `mmap`/`mprotect` semantics (public) | `NativeExecutor` guest→host address translation, anonymous `mmap` of PT_LOAD, file-data copy, W^X `mprotect` RX, and raw `call_address` via inline asm (`rdi/rsi/rdx/rcx/r8/r9`, `rax` return) | No OS/bionic source copied; specs only |
| Android JNI naming convention + minimal JNI layout (public spec) | `JNI_OnLoad` call with a minimal `JavaVM`/`JNIEnv` stub (`JniInvokeInterface::GetEnv`), `JNIEnv` reference model, `JNIFunctionTable` skeleton | No AOSP code copied |
| Public NDK bionic/libc symbol names (`malloc`, `pthread_*`, `dlopen`, `__android_log_print`, etc.) | Shim classification table (`builtin_shims`) + supported/missing symbol reporter | No bionic source copied; names only |
| Hand-written C harness (`examples/fase5/jni-harness`) | Minimal `JNI_OnLoad`/`Java_NativeApp_add`/`harness_add` to prove real execution on Linux CI | Original harness, no copied code |

Notes:
- Relocation application is implemented for common RELA types (x86_64
  RELATIVE/GLOB_DAT/JUMP_SLOT/64, AArch64 RELATIVE/GLOB_DAT/JUMP_SLOT/ABS64).
- **Linux x86_64 now executes natively**: `NativeExecutor::map_segments` does
  anonymous `mmap` per PT_LOAD page range, copies file contents into the
  mapping, and `mprotect`s executable pages RX (W^X); `call_address` performs
  a real SysV AMD64 call (up to 6 register args, `rax` return).  The guest
  address space uses `base + ph.vaddr`, consistent with symbol resolution.
- `JNI_OnLoad` is invoked through a minimal `JavaVM` stub whose `GetEnv`
  returns a `JNIEnv`; a C harness (`examples/fase5/jni-harness`) is built on
  Linux CI and executed end-to-end by `crates/ndk/tests/jni_harness.rs`
  (asserts `JNI_OnLoad` returns `JNI_VERSION_1_6` and that
  `harness_add(20,22)` returns 42 via `call_address`).
- Regression test `guest_vaddr_maps_to_host_with_base_offset` guards the
  guest-vs-relative address bug (segments recorded at `base + ph.vaddr`).
- `JNIFunctionTable` entries (FindClass, GetMethodID, CallVoidMethod,
  NewStringUTF, RegisterNatives, etc.) are present as optional closures but
  not yet bound to real native calls (per-OS JNIEnv binding remains).
- macOS (arm64-v8a) and Windows (x86_64 ELF / PE) execution paths are still
  `ExecutionError::NotImplemented` and pending; the M5 gate requires them
  verified on those OS runtimes (CI matrix is wired to build/run the harness
  on ubuntu-latest).  Not claimed fully M5-complete until macOS+Windows
  execution is implemented and verified.

## Template for future entries

Add a row per source consulted: source, what was learned, and an
explicit "copied? no" (or, if a permissive dependency is adopted, the
license and `THIRD_PARTY.md` entry).
