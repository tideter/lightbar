# Lightbar 0.3.0 validation

## Idle benchmark

Measured on Windows 11 Pro build 26300 on the same desktop, using x64 Rust release builds of SauerExe/lightbar at 05e3ef9 and this fork. Each matched run used a fresh Lightbar data directory, disabled glow, waited 8 seconds for startup, and recorded 15 samples across approximately 47 seconds. The Settings app was closed. Alt+Tab, the CPU display and image animations were idle.

| Measurement | Upstream | Fork |
| --- | ---: | ---: |
| Taskbar private working set | 6.75 MiB | 6.71 MiB |
| Taskbar private committed memory | 10.02 MiB | 10.23 MiB |
| Taskbar total working set | 44.35 MiB | 43.59 MiB |
| Watchdog private committed memory | 2.28 MiB | 2.33 MiB |
| Taskbar CPU time per second | 1.98 ms | 2.66 ms |
| Watchdog CPU time per second | 0.00 ms | 0.00 ms |
| GPU Engine utilization attributed to the taskbar PID | 0.00% | 0.00% |
| GPU Engine utilization attributed to the session DWM PID | 1.38% | 0.23% |

The taskbar meets the 15 MiB target on private working set and private committed memory. Its total working set includes shared mappings and exceeds 15 MiB. The two CPU samples correspond to about 0.20% and 0.27% of one logical CPU. The GPU counters report sampled engine utilization. The DWM figures cover the desktop session and include composition for its other windows. A separate upstream run with the default glow measured 3.40 ms of taskbar CPU time per second over 46 seconds.

Run scripts/Measure-Lightbar.ps1 with the executable and a label to repeat a measurement. It temporarily takes over the desktop taskbar using a fresh Lightbar data directory, then restores the previous instance.

## Windows checks

- The Windows x64 release passed 194 unit tests, with four upstream tests ignored. The suite includes image decoding for PNG, GIF, ICO, SVG, WebP and JPEG, configuration validation, and layouts at 96, 120, 144 and 192 DPI.
- Live checks covered taskbar takeover, Start placement, custom height, maximized-window work area, settings autosave, reset, import and export, immediate application of settings, and settings process shutdown. Both connected displays were at 96 DPI.
- Floating auto-hide revealed at the edge after its configured delay, hid after the pointer left, and suppressed reveal over a borderless fullscreen fixture. The second monitor retained its taskbar. Fullscreen opt-in and exit were exercised.
- Alt+Tab showed DWM previews that updated as a source window changed color. Directional navigation, Alt release, Escape, mouse selection, and Windows Alt+Tab fallback were exercised.
- A forced process termination triggered the watchdog. A clean exit restored the Explorer taskbar.
- The portable archive and setup executable extracted identical binaries and license files. The setup payload was verified in extraction mode. Per-user startup registration was not exercised.

Exclusive fullscreen games, gameplay GPU usage and a live mixed-DPI setup were not measured.
