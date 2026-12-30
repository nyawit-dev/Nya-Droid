# Third-party dependencies

NyawitDroid core policy (plan §9.2): permissive licenses only, enforced
by `cargo-deny` (`deny.toml`) in CI. This file lists direct
dependencies with licenses (from `cargo metadata`, 2026-12-30).
The full transitive set (259 registry packages in `Cargo.lock`,
including per-OS platform crates pulled by wgpu/winit) is pinned in
`Cargo.lock` and gated by the same deny policy; regenerate the full
list anytime with:

```bash
cargo metadata --format-version 1 |
  jq -r '.packages[] | select(.source) | "\(.name) \(.version) \(.license)"'
```

## Direct dependencies

| Crate | Version | License | Used for |
|---|---|---|---|
| zip | 2.6.1 | MIT | Reading APK/ZIP entries (Fase 1 loader) |
| wgpu | 22.1.0 | MIT OR Apache-2.0 | GPU surface presentation (Fase 3) |
| winit | 0.29.15 | Apache-2.0 | Device window + input events (Fase 3) |
| fontdb | 0.16.2 | MIT | System font discovery for Canvas text (Fase 3) |
| fontdue | 0.9.5 | MIT OR Apache-2.0 OR Zlib | Glyph rasterization (Fase 3) |
| png | 0.18.1 | MIT OR Apache-2.0 | PNG decode (icons/bitmaps) + screenshot encode (Fase 3) |
| pollster | 0.3.0 | Apache-2.0/MIT | Blocking on wgpu adapter/device requests (Fase 3) |

Versions are pinned to the wgpu 22 / winit 0.29 API line deliberately;
upgrading them is a separate migration (winit 0.30 changed the event
loop API). Build tools used only to generate test fixtures (not linked
into the product): JDK `javac`, `d8`, `aapt2`/`aapt`, `zipalign` — see
`docs/PROVENANCE.md`.
