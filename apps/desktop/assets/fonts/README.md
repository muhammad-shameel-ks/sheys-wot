# Bundled fonts

All three families are redistributed under the SIL Open Font License 1.1; the licence texts sit
next to the font files. They are registered at runtime by `src/theme.rs` (`register_bundled_fonts`)
and a missing/installed-only choice falls back to the app defaults.

| File | Family | Source | Size | Licence |
|---|---|---|---|---|
| `JetBrainsMono.ttf` | JetBrains Mono | https://github.com/JetBrains/JetBrainsMono (`fonts/variable/JetBrainsMono[wght].ttf`, master) | 300,144 B | `OFL-JetBrainsMono.txt` |
| `CascadiaMono.ttf` | Cascadia Mono | https://github.com/microsoft/cascadia-code/releases/tag/v2407.24 (`ttf/CascadiaMono.ttf`) | 714,804 B | `OFL-CascadiaCode.txt` |
| `OpenMono-Regular.ttf` | OpenMono | https://github.com/anomalyco/openmono/releases/tag/v1.002 (`OpenMono-1.002/ttf/OpenMono-Regular.ttf`) | 1,252,804 B | `OFL-OpenMono.txt` |

Total added font binaries: 2,267,752 bytes (~2.2 MiB) plus ~13 KiB of licence texts.
OpenMono is OpenCode/Anomaly's own monospace family (built on Iosevka).
