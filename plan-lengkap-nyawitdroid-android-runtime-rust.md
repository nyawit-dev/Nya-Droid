# Rencana Proyek Penuh — NyawitDroid

**Runtime Android native berbasis Rust untuk macOS, Windows, dan Linux**

| | |
|---|---|
| Versi dokumen | 1.1 — 30 Desember 2026 |
| Status | Draft untuk persetujuan pemilik proyek |
| Bahasa implementasi | Rust (core) + Java (framework API) |
| Platform target | **macOS · Windows · Linux** (x86_64 & ARM64) |
| Model lisensi | 100% milik pemilik proyek (clean-room) |
| Metode pengukuran kemajuan | **Scope gates (milestone demo), bukan tanggal** |

---

## 0. Ringkasan Eksekutif

**Apa yang dibangun.** Runtime Android native — "Wine untuk aplikasi Android" — yang menjalankan APK sebagai proses native di host **tanpa virtual machine dan tanpa kernel tamu**, berjalan di **macOS, Windows, dan Linux**, dengan pengalaman pengguna setara iOS Simulator (jendela device, launcher, system UI, multi-instance, CLI ala `simctl`) dan dukungan **multi-versi SDK Android** melalui "SDK image" yang dipasang bergantian.

**Mengapa proyek ini layak.** (1) Emulator Android berat karena arsitekturnya (VM penuh); pendekatan compatibility layer terbukti memungkinkan (Tinydroid, Shiraz, Gesher). (2) Pemain yang ada masing-masing lemah di satu sisi: lisensi restriktif, satu OS saja, atau tidak multi-SDK. Posisi "open-license + tiga OS + UX simulator penuh + multi-SDK" masih kosong.

**Definisi selesai (v1.0)** — north-star demo yang harus jalan mulus di **ketiga OS**:

```bash
$ nyctl image install api33              # pasang SDK image pertama
$ nyctl create --name "Pixel 7" --api 33 --profile phone
$ nyctl boot "Pixel 7"                   # < 2 detik sampai launcher tampil
$ nyctl install markor.apk               # atau drag-drop ke jendela
$ nyctl launch org.oseemarkor...         # atau tap ikon di launcher
```

- Android Studio / Flutter / React Native mendeteksinya sebagai device biasa via ADB (`install`, `logcat`, screenshot, port forwarding)
- Rotasi, resize jendela, multi-touch, soft keyboard, dark mode berfungsi
- Aplikasi dengan library native `.so` (NDK) berjalan
- Image kedua (API 34) terpasang **berdampingan** dengan API 33
- KPI kompatibilitas: ≥ 60% dari 100 aplikasi F-Droid terkurasi berjalan penuh

**Prinsip pengukuran:** proyek ini diukur dengan **milestone scope (M0–M8)**, bukan tanggal. Setiap fase diakhiri demo yang bisa dijalankan. Kecepatan mengikuti realitas; scope tidak dinegosiasikan turun diam-diam.

---

## 1. Tujuan, Non-Tujuan, dan Prinsip Kerja

### 1.1 Tujuan
1. Menjalankan APK Android (DEX + NDK `.so`) sebagai proses native di **macOS, Windows, dan Linux**
2. UX ala iOS Simulator: jendela device, launcher, system UI, input natural, multi-instance
3. Multi-API-level via SDK image swappable (mulai API 33, lalu 34, dst.)
4. Terdeteksi sebagai device biasa oleh Android Studio & toolchain via ADB
5. Codebase Rust + Java 100% milik proyek, bebas dilisensi apa pun kapan pun

### 1.2 Non-Tujuan (v1.0) — sengaja TIDAK dibangun
- Google Play Services / GMS — tidak boleh dibundel (proprietary); kompatibilitas microG = pasca-v1 dengan risiko hukum sendiri
- Aplikasi yang menuntut hardware tersertifikasi (banking, anti-cheat game, Widevine DRM)
- Kernel/HP virtual utuh — ini bukan emulator
- Root, custom ROM
- **Translasi ISA ARM64→x86_64** (APK arm-only di host x86_64) = modul pasca-v1 (§11)
- ABI `armeabi-v7a` (32-bit) — tidak didukung
- Fidelity 100% — "cukup akurat" adalah target; bahkan iOS Simulator tidak 100% akurat

### 1.3 Prinsip kerja
- **Demo-driven:** setiap fase diakhiri artifact yang bisa didemokan
- **App-driven:** API framework diimplementasikan ketika app ladder (§7.3) membutuhkannya
- **Satu level dulu:** kuasai API 33 penuh sebelum menyentuh level kedua
- **Lintas-OS sejak hari 1:** core engine murni Rust tanpa kode platform; API OS hanya lewat *host adapter* yang terdefinisi rapi (§3.4) — CI build ketiga OS sejak Fase 0
- **Provenance ketat:** semua referensi dicatat; dilarang copy-paste kode AOSP (§9.1)
- **Partial compatibility itu normal:** Tinydroid hanya 46% app jalan penuh; kalah di angka bukan kegagalan, mengecilkan scope sampai tak terpakai adalah kegagalan

---

## 2. Gambaran Produk Akhir (Spesifikasi UX)

### 2.1 Alur kerja developer harian (target experience)
1. `nyctl boot "Pixel 7"` — jendela device muncul **< 2 detik** (tanpa kernel yang di-boot)
2. Di Android Studio (di OS mana pun): tekan Run → app ter-install & ter-launch ke jendela (via ADB, seperti device fisik)
3. Hot reload / `adb logcat` / debug breakpoint (JDWP = Fase 6)
4. Ganti device: `nyctl boot "Tablet-API34"` — jendela kedua, dua instance paralel, data terpisah
5. CI: `nyctl headless --boot --install app.apk --screenshot out.png --shutdown`

### 2.2 Elemen UI yang dibangun (semuanya = aplikasi sistem di atas framework sendiri)
| Elemen | Isi |
|---|---|
| **Jendela device** | Skin/frame, scale (50/75/100%), rotasi, always-on-top opsional |
| **System UI** | Status bar (jam, baterai, sinyal), navigation bar (back / home / recents) |
| **Launcher** | Home screen, grid ikon (ambil ikon dari APK), long-press → info app, uninstall |
| **Settings mini** | Dark mode, dpi/scale, locale, timezone |
| **Input** | Mouse → touch, scroll, drag; keyboard → soft input & keyboard fisik; pinch-zoom via trackpad |
| **Device profiles** | `phone`, `phablet`, `tablet` — resolusi, dpi, RAM, rounded corner |

### 2.3 Perintah `nyctl` (CLI, padanan `simctl`)
```
nyctl image list|install|uninstall <api-level>
nyctl device list|create|delete|clone|rename
nyctl boot|shutdown|erase|reset <device>
nyctl install|uninstall|launch|terminate <app>
nyctl screenshot|record|logcat|shell
nyctl --headless ...      # CI
```

---

## 3. Arsitektur Teknis

### 3.1 Tiga lapis (inti desain — meniru model Xcode Runtimes)

```
┌────────────────────────────────────────────────────────────┐
│ LAPIS 1 — ENGINE (binary Rust tunggal, API-agnostic)      │
│  dex-vm · bionic-shim · gfx(wgpu) · ui(winit) · adb        │
│  supervisor proses · input · device profiles               │
│  → tidak peduli Android versi berapa yang berjalan         │
├────────────────────────────────────────────────────────────┤
│ LAPIS 2 — SDK IMAGES (per API level, swappable, di-download)│
│  framework.dex (android.* milik kita) · resources          │
│  system UI · launcher · settings · android.jar (untuk dev) │
│  → api33.ndimg, api34.ndimg, ...                            │
├────────────────────────────────────────────────────────────┤
│ LAPIS 3 — DEVICE INSTANCES (data, per device)             │
│  app terpasang · data app · pengaturan · screenshot state  │
└────────────────────────────────────────────────────────────┘
```

Alasan: engine tidak perlu tahu versi Android; menambah versi = menambah image, bukan mengubah engine. Sama seperti Xcode mendownload "iOS 17 Runtime" tanpa mengganti Xcode.

### 3.2 Komponen & alur data

```
APK ──► apk-loader ──► dex-vm ──► framework.dex (dari SDK image)
        (zip/AXML/       │            │
         resources.arsc) │            ▼
                        │      app code calls android.* (Java, di-VM-kan)
                        │            │
     JNI bridge ◄───────┴──── .so NDK (ABI sesuai host — §3.4)
          │
     bionic-shim → syscall host (per-OS host adapter)
                        │
     gfx: GLES ──► wgpu ──► Metal (macOS) / Vulkan / DX12 (Windows) / GL
          └──► winit jendela device · input
     adb-server ◄── Android Studio/Flutter/RN
```

### 3.3 Keputusan arsitektur kunci (ADR ringkas)
| # | Keputusan | Alasan |
|---|---|---|
| ADR-1 | VM DEX: **interpreter murni dulu**, JIT (Cranelift) belakangan | Correctness sebelum kecepatan |
| ADR-2 | Framework `android.*` ditulis **dalam Java**, dikompilasi ke DEX (d8 dari AOSP, Apache-2.0) | Framework jalan di VM yang sama dengan app, GC sama, signature API natural. Copyright framework = milik proyek |
| ADR-3 | Framework ditulis sebagai **superset ber-tag `@api(N)`**; generator membangun image per level | Satu codebase → banyak level (Fase 8) |
| ADR-4 | **Lintas-OS sejak awal**: core engine murni Rust (tanpa #ifdef platform); akses OS hanya via host adapter | Mencegah platform lock-in; biaya porting dibayar sejak awal ketika masih murah |
| ADR-5 | Grafis via **wgpu** (→ Metal / Vulkan / DX12 / GL) | Satu API grafis untuk ketiga OS — keputusan terpenting untuk tri-OS |
| ADR-6 | **ADB = satu-satunya surface tooling** | Jangan reinvent tooling; seluruh ekosistem bekerja otomatis |
| ADR-7 | GC di VM: mark-sweep sederhana (MVP) → concurrent nanti | App Android butuh GC; mulai dari yang bisa diuji |
| ADR-8 | Model proses: MVP = satu proses engine + app; evolusi = per-app proses (zygote-like) | Keamanan (APK = kode tak terpercaya); interface supervisor dirancang sejak hari 1 |
| ADR-9 | **Strategi ABI per-host-ISA:** host ARM64 memuat `arm64-v8a`; host x86_64 memuat ABI `x86_64` dari APK. Translasi ISA = modul pasca-v1 | `.so` berjalan native tanpa translasi di kedua jenis host; x86_64 tersedia di mayoritas APK modern |

### 3.4 Lapisan host per-OS (bagian tri-OS yang paling sensitif)

| Komponen | macOS | Windows | Linux |
|---|---|---|---|
| VM / framework / gfx / ui | portable murni (sama) | portable murni (sama) | portable murni (sama) |
| Loader `.so` | ELF di atas host Mach-O (custom loader) | ELF di atas host PE (custom loader) | ELF native (termudah) |
| bionic-shim | bionic → Darwin libc | bionic → Win32/UCRT (**tersulit**: emulasi POSIX) | bionic → glibc |
| JIT / code signing | entitlement `allow-jit` + notarization | code signing biasa | tanpa kendala |
| Packaging | notarized `.dmg` | signed installer (MSIX/WiX) | AppImage (+deb/rpm komunitas) |

**Urutan pengerjaan lapisan native (dalam Fase 5): Linux → macOS → Windows** — dari yang termudah ke tersulit, agar arsitektur shim teruji dulu di tanah paling ramah. Semua tetap deliverable v1.0.

### 3.5 Catatan platform spesifik lainnya
- **Font & text shaping**: `swash` + `rustybuzz` — jangan link API font OS langsung.
- **Audio**: `cpal` (portabel ketiga OS).
- **Sandbox APK**: per-OS (macOS seatbelt / Windows job object + AppContainer / Linux namespaces + seccomp) — target akhir Fase 8; MVP memakai peringatan dokumentasi.
- **Windows ARM64 & Linux ARM64**: bonus otomatis dari strategi ADR-9 (host ARM64 → muat arm64-v8a), tanpa kerja khusus selama toolchain tersedia.

---

## 4. Tech Stack & Kebijakan Dependensi

| Kebutuhan | Pilihan | Lisensi |
|---|---|---|
| Workspace, CLI | Rust stable, `clap` | MIT/Apache |
| ZIP/APK | crate `zip` | MIT |
| Parsing DEX | tulis sendiri (crate `dex`) | milik proyek |
| JIT (nanti) | `cranelift` | Apache-2.0 |
| Grafis | `wgpu` | MIT/Apache |
| Jendela & input | `winit` | Apache-2.0 |
| Font/shaping | `swash`, `rustybuzz` | MIT/Apache |
| Audio | `cpal` | Apache-2.0 |
| Codec media (nanti) | ffmpeg-sys (LGPL — **evaluasi**: modul opsional terpisah agar lisensi inti bersih) | — |
| ADB | protokol tulis sendiri; rujukan crate `adb_client` | — |
| Test | `cargo-nextest`, `cargo-fuzz`, `cargo-deny` | MIT/Apache |
| Compile framework Java | JDK + `d8` (AOSP, Apache-2.0) | — |

**Kebijakan:** hanya dependensi permissive (MIT/Apache/BSD/ISC/MPL-2.0 kasus per kasus) di jalur inti. `cargo-deny` aktif di CI sejak hari pertama. GPL/AGPL dilarang di core — kalau suatu fungsi hanya tersedia GPL, tulis ulang sendiri. `THIRD_PARTY.md` wajib.

---

## 5. Rencana Fase Detail (inti dokumen)

> ✅ = kriteria selesai (demoable). Semua fase lulus di **ketiga OS** sebelum dinyatakan selesai, kecuali disebut lain.

### Fase 0 — Persiapan & Spike DEX
**Tujuan:** fondasi repo + bukti pertama bahwa DEX bisa dieksekusi.
- Setup: workspace Cargo (struktur §Lampiran A), **CI GitHub Actions tiga OS (macOS arm64, Linux x86_64, Windows x86_64)** sejak commit pertama, `cargo-deny`, `cargo-fuzz`
- Tulis `docs/PROVENANCE.md` (log referensi yang dibaca — kunci kebijakan clean-room)
- **crate `dex`:** parser format DEX lengkap (header, string/type id, proto, field/method id, class def, code item, map list) + printer
- **crate `vm` (embrio):** interpreter DEX yang menangani subset cukup untuk `System.out.println("...")`
- Bangun `hello.dex` via javac + d8 → jalankan di interpreter sendiri
- Riset: spesifikasi DEX (`source.android.com/docs/core`), desain register machine — dicatat di PROVENANCE

✅ `cargo run -- hello.dex` mencetak teks dari bytecode di interpreter kita sendiri, di ketiga OS.

**Risiko:** format DEX lebih rumit dari dugaan → coverage fuzzer + tabel fitur per versi DEX (037–041).

---

### Fase 1 — APK Loader & Resource
**Tujuan:** membaca APK asli tanpa bantuan alat Android.
- crate `apk`: buka zip, verifikasi entry `AndroidManifest.xml`, `classes*.dex`, `resources.arsc`, `lib/<abi>/`
- Parser **AXML** (binary XML Android — tulis sendiri; belum ada crate matang)
- Parser **resources.arsc** minimal: string pool, tipe nilai umum, lookup resource by-ID
- CLI: `nyctl inspect app.apk` → cetak package, versionCode, minSdk/targetSdk, permissions, daftar activity, ikon, **daftar ABI tersedia**

✅ `nyctl inspect` pada 10 APK F-Droid acak mencetak manifest identik dengan `aapt dump badging`.

**Risiko:** arsc punya banyak fitur (config split, dynamic resource) → scope: hanya yang dipakai app ladder.

---

### Fase 2 — VM Matang + Framework Core
**Tujuan:** aplikasi Java sederhana (non-UI) jalan headless.
- VM: classloader DEX, resolusi method/field, exception handling, reflection dasar, **GC mark-sweep**, thread & scheduler mapping ke thread OS
- framework Java tulis sendiri, dikompilasi d8, di-load sebagai image:
  - `java.lang`: Object, String, StringBuilder, Math, System (out/err), Thread, Exception hierarchy
  - `java.util`: collections, Objects, Optional
  - subset `java.io` (buffer, stream memori, file via shim)
- Harness test: jalankan unit test kecil dari library Java umum di VM kita

✅ Program Java sederhana dikompilasi ke DEX dan berjalan benar di ketiga OS; unit test suite mini hijau; GC lulus stress test.

**Risiko:** *threading & GC = sumber bug paling dalam proyek ini* → TSan + stress test sejak awal; scope threading ke butuh-app-ladder dulu.

---

### Fase 3 — Jendela Device & UI Sistem (a → c)
**Tujuan:** dari headless menjadi "simulator" yang terlihat.
- **3a · Rendering & input:** winit window device; canvas render path (fill, rect, rounded, bitmap, glyph via swash); touch/scroll/drag dari mouse; pipeline present wgpu; profiling frame
- **3b · Sistem UI:** framework `android.view` + `android.widget` inti (View, ViewGroup, TextView, Button, ImageView, LinearLayout/FrameLayout, measure/draw cycle); status bar; navigation bar (back/home/recents wired ke ActivityManager mini)
- **3c · Launcher:** install APK ke instance, ambil ikon + label, grid ikon, tap → launch activity utama; recents (daftar app jalan)

✅ Buka APK F-Droid UI-sederhana (mis. Markor), launcher menampilkan ikonnya, tap → app terbuka dan UI-nya responsif di 30+ fps — **di ketiga OS**.

**Risiko:** UI toolkit Android adalah permukaan terbesar → hanya widget yang app ladder butuhkan; app Jetpack Compose ditunda (mulai dari app View-based klasik).

---

### Fase 4 — ADB & Integrasi Toolchain → **MILESTONE MVP**
**Tujuan:** Android Studio melihat NyawitDroid sebagai device.
- crate `adb`: server ADB (protokol TCP), `adb connect localhost:5555`, `install`, `logcat` (ring buffer log internal), `shell` subset (`am`, `pm`, `dumpsys` mini), screenshot via ADB, forward/reverse port
- `nyctl` resmi: `boot/install/launch/screenshot/terminate`
- Integrasi Studio/Flutter/RN: `adb devices` menampilkan device, Run → launch, logcat live
- Smoke test harian otomatis via CI: boot → install app ladder rung pertama (10 app) → screenshot → shutdown, di ketiga OS

✅ **MVP:** pengembangan app Android sehari-hari (run, debug-log, screenshot) bisa dilakukan sepenuhnya di NyawitDroid tanpa membuka emulator, di OS mana pun.

**Risiko:** keanehan protokol ADB antar-versi tooling → berkaca pada perilaku `adb` asli; log ketidaksesuaian.

---

### Fase 5 — bionic & Library NDK (per-OS) ⏚ tersulit bersama Fase 6
**Tujuan:** APK dengan `.so` native jalan. Pengerjaan per-OS dengan urutan §3.4: **Linux → macOS → Windows**.
- **5a · Linux (termudah):** loader ELF x86_64 (dynamic section, relocations, DT_NEEDED, symbol resolution) + bionic→glibc shim (syscall mapping, `pthread`, `dlfcn`, TLS, atomics)
- **5b · macOS:** loader ELF arm64 di atas host Mach-O + bionic→Darwin shim
- **5c · Windows:** loader ELF x86_64 di atas host PE + bionic→Win32/UCRT (emulasi POSIX: `futex`, thread, signal-lite) — anggaran risiko terbesar di seluruh proyek
- **JNI bridge (bersama semua OS):** java↔native method registration, tipe reference lokal/global, exception JNI
- Harness: app NDK kecil → app NDK menengah; ABI dipilih sesuai host (ADR-9)

✅ App ladder ber-`.so` (mis. LocalSend) jalan di ketiga OS (x86_64 di Linux/Windows, arm64-v8a di macOS).

**Risiko:** edge bionic (TLS, signal, `ifunc`, simbol vendor aneh) → tabel simbol-tidak-terdukung + laporan jelas; fuzz loader; jika Windows mentok di app tertentu, rilis catatan batasan — jangan tunda v1.0 karenanya.

---

### Fase 6 — Grafis Lanjut, Audio, JDWP, JIT
- **GLES via wgpu:** mapping GLES 2/3 → wgpu; surface; texture upload; shader translation (GLSL ES → WGSL)
- **Audio:** `cpal`, `AudioTrack`/`AudioManager` dasar; codec via ffmpeg sebagai modul opsional terpisah
- **JDWP debugger** — agar breakpoint Android Studio berfungsi (tertinggal di semua kompetitor!)
- **JIT Cranelift** untuk hot path; interpreter tetap ada sebagai mode aman
- Perluasan framework sesuai app ladder rung 2–3 (50 app target)

✅ Debug breakpoint di Studio; app dengan grafis/animasi menengah berjalan layak; benchmark boot & RAM tercatat (boot < 2 dtk, idle RAM < 300 MB total engine) di ketiga OS.

**Risiko:** fidelitas GLES/wgpu gaps → software fallback; bug GLSL→WGSL → corpus shader test.

---

### Fase 7 — Multi-Instance & Headless CI
- Supervisor multi-device (proses per device instance, data terpisah)
- `nyctl device create/clone/erase`; profiles (phone/phablet/tablet)
- Headless: `--headless --script` (boot, install, launch, tap koordinat, screenshot, shutdown) untuk CI
- **Packaging distribusi tiga OS:** macOS `.dmg` notarized (Hardened Runtime + `allow-jit`), Windows signed installer, Linux AppImage

✅ Dua device API 33 paralel dengan data terpisah; CI GitHub Actions menjalankan suite smoke test end-to-end di ketiga OS.

---

### Fase 8 — Multi-SDK (SDK Images) → **v1.0**
- Generator image: filter superset framework `@api(N)` → build `api33.ndimg` & `api34.ndimg` (d8 + packaging + checksum)
- `nyctl image install api34` (download/pasang lokal), `Build.VERSION.SDK_INT` per image; `android.jar` matching per level untuk developer
- Perilaku-per-level pertama yang berbeda: permission model delta, notification channel, dsb. (hanya yang disentuh app ladder)
- bionic: tabel simbol per-level (union + flag)
- Hardening: crash-report pipeline, sandbox app per-OS (§3.5), update otomatis image
- **Beta publik:** website docs, installer tiga OS, lisensi final diputuskan (§9.3)

✅ North-star demo §0 jalan penuh di ketiga OS; 100-app ladder ≥ 60%; dua API level berdampingan.

---

## 6. Urutan Milestone (scope gates — tanpa tanggal)

| Milestone | Isi | Gerbang |
|---|---|---|
| M0 | `hello.dex` dieksekusi interpreter sendiri (3 OS) | Fase 0 |
| M1 | `nyctl inspect` membaca APK asli | Fase 1 |
| M2 | App Java sederhana headless | Fase 2 |
| M3 | Jendela device + launcher — "simulator pertama" | Fase 3 |
| **M4 — MVP** | **ADB + Android Studio; dev loop penuh tanpa emulator** | **Fase 4** |
| M5 | App ber-`.so` NDK (Linux → macOS → Windows) | Fase 5 |
| M6 | GLES + JDWP + JIT; 50-app ladder | Fase 6 |
| M7 | Multi-instance + headless CI + packaging 3 OS | Fase 7 |
| M8 / v1.0 | Multi-SDK API 33+34; 100-app ladder ≥ 60%; beta publik | Fase 8 |

Setiap milestone = satu entri devlog publik (akuntabilitas + membangun audiens sejak dini). Berhenti di M4 (MVP) adalah hasil sah, bukan kegagalan.

---

## 7. Strategi Testing & Kualitas

1. **Unit per crate** — `cargo-nextest`; coverage gate untuk parser & VM.
2. **Fuzzing:** parser DEX/AXML/arsc/ELF (`cargo-fuzz`) — input APK = musuh; corpus dari APK nyata.
3. **App ladder (KPI utama proyek):** 100 aplikasi F-Droid terkurasi, diberi peringkat kompleksitas (rung 1–5: UI sederhana → NDK → grafis menengah). Setiap fase harus menaikkan rung. Dashboard pass-rate = laporan kemajuan sejati.
4. **Golden tests:** screenshot referensi per app per rung (per OS, dengan toleransi font/anti-alias).
5. **Bench:** boot time, RAM idle, FPS animasi standar — dicatat tiap rilis.
6. **CI:** GitHub Actions — **macOS arm64 + Linux x86_64 + Windows x86_64**; fuzzing harian; smoke headless setiap PR.

---

## 8. Register Risiko

| # | Risiko | Dampak | Mitigasi |
|---|---|---|---|
| R1 | Permukaan framework Android jauh lebih besar dari perkiraan | Tinggi | App-driven scope; laporan cakupan kelas; rung ladder wajib naik per fase |
| R2 | Bug threading/GC tersemai | Tinggi | TSan + stress test sejak Fase 2; scope threading minimum |
| R3 | Kompleksitas bionic/NDK melebihi perkiraan | Tinggi | Urutan Linux→macOS→Windows; tabel simbol-tak-terdukung eksplisit; mulai dari `.so` kecil |
| R4 | Emulasi POSIX di Windows (futex/signal/thread) terbukti sangat sulit | Tinggi | Anggarkan sebagai risiko terbesar; izin rilis v1.0 dengan batasan app tertentu di Windows; jangan blokir OS lain |
| R5 | Entitlement JIT / notarization / signing tiap OS menyulitkan distribusi | Sedang | Build signed sejak M7 di ketiga OS; jangan ditunda ke akhir |
| R6 | GLES→wgpu gap fidelitas | Sedang | Software fallback; corpus shader test |
| R7 | Kompetisi bergerak cepat (Tinydroid dkk.) | Sedang | Diferensiasi: lisensi terbuka + tiga OS + UX simulator + multi-SDK; devlog membangun audiens |
| R8 | Google rilis solusi resmi | Rendah | Google berfokus cloud/Windows; niche "native ringan tiga OS" tetap terlayani |
| R9 | Kelelahan (proyek skala besar) | Tinggi | Demo tiap milestone; rekor publik; scope gates membuat berhenti di titik mana pun tetap menghasilkan artefak berguna |
| R10 | Klaim legal API/hak cipta | Rendah–Sedang | Clean-room ketat + PROVENANCE; preseden Oracle v. Google (2021); konsultasi IP sebelum beta publik |

---

## 9. Legal, Lisensi, Keamanan

### 9.1 Kebijakan clean-room
- Boleh: membaca spesifikasi/format (DEX, AXML, arsc, ELF, protokol ADB), dokumentasi publik, perilaku black-box.
- Tidak boleh: menyalin kode/asset dari AOSP ke repo; jika implementasi AOSP dibaca, catat di `PROVENANCE.md` dan tulis ulang secara independen.
- Framework Java = tulisan sendiri, nama kelas/metode kompatibel (re-implementasi API — preseden fair use Oracle v. Google, AS 2021).

### 9.2 Kebijakan dependensi
Hanya permissive; `cargo-deny` CI gate; ffmpeg (LGPL) diisolasi sebagai modul opsional. Semua dependensi dicatat di `THIRD_PARTY.md`.

### 9.3 Strategi lisensi produk — putuskan di M4 (sebelum beta)
Opsi: (a) open source Apache-2.0 + dual-license komersial via CLA; (b) proprietary closed awal, dibuka bertahap; (c) source-available. Rekomendasi awal: **(b) → buka komponen engine saat ekosistem mulai tertarik**; kontribusi eksternal melalui CLA agar opsi dual-license tetap hidup.

### 9.4 Keamanan
- APK = kode tak terpercaya: sandbox proses app per-OS (macOS seatbelt / Windows AppContainer / Linux seccomp+namespaces), fuzz semua parser input.
- Peringatan eksplisit di docs: jangan jalankan APK tak dikenal sampai sandbox aktif.

### 9.5 Nama produk
- **Nama: NyawitDroid** (keputusan pemilik proyek). Binary: `nyawitdroid`; CLI pendek di dokumen ini: `nyctl`.
- Catatan singkat: elemen "Droid" terkait merek terdaftar milik Lucasfilm — lazim dipakai proyek indie, tapi untuk keputusan lisensi komersial nanti, sadari faktor ini dan lakukan pengecekan merek (USPTO/EUIPO + domain + crates.io) sebelum beta publik M8.

### 9.6 Biaya non-waktu (kecil tapi nyata)
Apple Developer Program (notarization) ±$99/thn · sertifikat code signing Windows (opsional awal, EV saat komersial) · hosting image SDK + website ±$10–30/bln · domain ±$15/thn.

---

## 10. Lanskap Referensi (apa yang dipelajari dari masing-masing)

| Proyek | Pelajaran |
|---|---|
| [Tinydroid](https://github.com/zhinea/tinydroid) | Bukti konsep single-process; metrik RAM; pemetaan kesulitan (46% app jalan penuh) |
| [Shiraz](https://github.com/spectre-oss/shiraz) | Pendekatan standalone ART di host — pembanding arsitektur hybrid vs clean-room |
| [RustyDroid](https://github.com/nadabgfccvd/RustyDroid) | Framework API native Rust — pembanding ADR-2 |
| [dalvikvm (farhaanaliii)](https://github.com/farhaanaliii/dalvikvm) | DEX VM Rust minimal |
| [Gesher](https://github.com/gesher-runtime/gesher) | Target Windows — rujukan langsung untuk Fase 5c |
| [Waydroid](https://waydro.id) | Kontainer Linux — pembanding jalur alternative di Linux |
| Wine | Pola desain compatibility layer lintas-OS (terutama cara Windows-nya) |
| AOSP (dokumentasi & format) | Sumber kebenaran format; **baca, jangan salin** (kecuali d8 sebagai tool) |

---

## 11. Pasca v1.0 (jangan disentuh sebelum M8)
- **Modul translasi ISA ARM64→x86_64** (untuk APK arm-only di host x86_64, ala Box64/FEX)
- WASM/browser mode (interpreter-only, tanpa JIT)
- Kompatibilitas microG-style (risiko hukum sendiri — riset khusus dulu)
- GPU prioritas untuk game; marketplace image lama (API 21+) untuk backward-compat testing
- Windows ARM64 & Linux ARM64 resmi (bonus dari ADR-9)

---

## Lampiran A — Struktur Repo

```
nyawitdroid/
├─ Cargo.toml              # workspace
├─ crates/
│  ├─ dex/                  # parser DEX + fuzzer corpus
│  ├─ vm/                   # interpreter, GC, (nanti) JIT
│  ├─ apk/                  # zip + AXML + resources.arsc
│  ├─ bionic/               # syscall shim + ELF loader NDK (per-OS)
│  ├─ host/                 # host adapter: window/input/audio/sandbox per-OS
│  ├─ gfx/                  # wgpu render + GLES mapping
│  ├─ adb/                  # server ADB + logcat
│  ├─ device/               # instance manager + profiles
│  ├─ engine/               # supervisor proses
│  └─ nyctl/                # CLI
├─ framework/               # sumber Java android.* (@api(N)) + generator image
├─ images/                   # definisi api33.ndimg, api34.ndimg
├─ tools/                    # image builder, conformance runner, bench
├─ tests/                    # app ladder, golden, fuzz
└─ docs/                     # ADR, PROVENANCE.md, devlog
```

## Lampiran B — Glosarium Singkat
**DEX** format bytecode Android · **ART** runtime resmi Android · **AXML** XML biner Android di APK · **resources.arsc** tabel resource APK · **bionic** libc Android · **NDK** toolkit C/C++ Android · **JNI** jembatan Java↔native · **API level** nomor versi Android (33 = Android 13, 34 = 14) · **ADB** protokol debug Android · **JDWP** protokol debugger Java · **wgpu** abstraksi GPU Rust (Metal/Vulkan/DX12/GL) · **ABI** format binary per-arsitektur (`arm64-v8a`, `x86_64`)

## Lampiran C — Lingkungan Pengembangan
- **Ketiga OS dibutuhkan untuk pengembangan penuh** (CI menangkap dua dari tiga, tapi adapter host per diuji di OS aslinya): satu Mac Apple Silicon + satu PC/VM Linux + satu PC/VM Windows
- Rust stable · JDK 17 · Android SDK cmdline-tools (d8, aapt pembanding, adb client uji)
- Per-OS: Xcode CLT (macOS) · MSVC Build Tools atau clang-cl (Windows) · toolchain C standar (Linux)
- Rekomendasi RAM mesin dev ≥ 16 GB (Studio + NyawitDroid paralel)

---

*Dokumen ini hidup: revisi di tiap milestone. Sel perubahan besar dicatat di `docs/devlog`.*
