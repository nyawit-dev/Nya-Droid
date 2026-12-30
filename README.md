# NyawitDroid

Runtime Android native berbasis Rust untuk macOS, Windows, dan Linux —
menjalankan APK sebagai proses native tanpa VM/kernel tamu.
Rancangan lengkap: [`plan-lengkap-nyawitdroid-android-runtime-rust.md`](plan-lengkap-nyawitdroid-android-runtime-rust.md).

## Status: Fase 0–8 (core workspace lengkap, 12 crate)

Seluruh fondasi dan modul inti dari Fase 0 hingga Fase 8 sudah
diimplementasikan di workspace Rust (clean-room, zero GPL di core):

- **Fase 0–2:** parser DEX (`crates/dex`), VM multi-DEX dengan exception/GC/`<clinit>`/cooperative thread (`crates/vm`), loader APK + AXML + `resources.arsc` (`crates/apk`), dan framework Java `java.lang/util/io` + `android.*` (`framework/framework.dex`).
- **Fase 3–4 (MVP):** framebuffer Canvas + `wgpu` presenter (`crates/gfx`), `DeviceSession` + launcher + system bars (`crates/engine`), serta server ADB device-side (`crates/adb`).
- **Fase 5 (NDK / bionic / JNI):** loader ELF64, relokasi antar-library, tabel shim bionic/libc nyata (`extern "sysv64"` di Windows x86_64, `extern "C"` di Unix), `LiveJniContext` + tabel `JNINativeInterface` 233-slot + `RegisterNatives`, dan `NativeExecutor` W^X kontigu per image untuk Linux (`mmap`/`mprotect`), macOS (`mmap`/`mprotect` + `sys_icache_invalidate`), dan Windows (`VirtualAlloc`/`VirtualProtect`/`FlushInstructionCache`). Eksekusi end-to-end SysV64 ELF64 + host shim + dispatch `native` dari DEX sudah lulus di Windows x86_64.
- **Fase 6:** translator GLSL ES → WGSL + software triangle rasterizer fallback (`crates/gfx/src/gles.rs`), audio mixer `AudioManager`/`AudioTrack` (`crates/audio`), server protokol debugger JDWP + breakpoint table (`crates/jdwp`), profiler & IR optimizer JIT (`crates/vm/src/jit.rs`), serta benchmark boot (`boot+5frames ~155ms` di debug build).
- **Fase 7:** `DeviceManager` multi-instance + profil `phone`/`phablet`/`tablet` (`crates/device`), runner skrip CI `--headless --script` (`crates/engine/src/script.rs`), tes 2 device API 33 paralel terisolasi, perintah `nyctl device`, dan skrip packaging 3 OS (`packaging/`).
- **Fase 8:** format SDK image `.ndimg` ber-checksum FNV-1a 64-bit, filter `@api(N)`, delta perilaku API 33 vs 34, `ImageManager` berdampingan, `CrashReport`, deskriptor `SandboxPolicy` (`crates/image`), klasifikasi simbol bionic per-API (`ndk::shim::classify_symbols_for_api`), dan perintah `nyctl image`.

```bash
cargo test --workspace --no-fail-fast
cargo run -- examples/hello/hello.dex
cargo run -- inspect examples/apk-sample/sample.apk
cargo run -- boot examples/apk-sample/sample.apk --headless --screenshot target/boot.png
cargo run -- device create --name "Pixel 7" --api 33 --profile phone
cargo run -- image install api33 --framework framework/framework.dex
cargo run -- image install api34 --framework framework/framework.dex
cargo run -- image list
cargo run -- adb --bind 127.0.0.1:5555 --framework framework/framework.dex --instance-dir .nyawit/instances/default
```

## Struktur Workspace

```
crates/dex/     parser DEX clean-room + printer + fuzz target
crates/vm/      interpreter DEX, GC, threads, JNI dispatch, tiered JIT IR
crates/apk/     ZIP/APK loader + AXML + resources.arsc
crates/gfx/     framebuffer canvas, wgpu presenter, GLES->WGSL + fallback rasterizer
crates/audio/   AudioManager, AudioTrack, PCM stereo mixer (pluggable backend)
crates/jdwp/    server protokol JDWP + breakpoint table
crates/engine/  DeviceSession, launcher, system bars, headless script runner
crates/adb/     server ADB device-side (CNXN/OPEN/WRTE/CLSE, shell/sync/install)
crates/ndk/     ELF64 loader, relokasi, bionic shim nyata, JNI 233-slot, W^X executor
crates/device/  multi-instance device manager + profiles (phone/phablet/tablet)
crates/image/   format SDK image .ndimg, delta API 33/34, crash report, sandbox descriptor
crates/nyctl/   CLI: run / dump / inspect / boot / device / image / adb
packaging/      skrip distribusi macOS (.dmg + entitlements), Linux (AppImage), Windows
framework/      sumber Java clean-room -> framework.dex
examples/       sampel DEX, APK, dan JNI harness C
docs/           PROVENANCE.md (clean-room log)
.github/        CI GitHub Actions lintas-OS (Linux, Windows, macOS)
```

## Sisa Verifikasi / Kerja Eksternal Menuju Beta Publik
- Eksekusi & validasi langsung di host **Linux x86_64** dan **macOS arm64** (termasuk `jni_harness.rs`, code signing/notarization `.dmg`, AppImage, dan signed installer Windows).
- Integrasi backend eksternal opsional: `cpal` (audio hardware), `cranelift` (machine-code JIT), `swash`+`rustybuzz` (text shaping skrip kompleks), serta penegakan sandbox OS nyata (Seatbelt / AppContainer / namespaces+seccomp).
- Evaluasi kompatibilitas app ladder 100 aplikasi F-Droid nyata (seperti Markor & LocalSend) dan perluasan API `android.*` / callback `Call*Method` JNI sesuai kebutuhan app ladder.

Clean-room: semua referensi dicatat di [`docs/PROVENANCE.md`](docs/PROVENANCE.md). Kode AOSP tidak disalin.
