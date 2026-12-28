# Lightbar validation

## Lightbar 0.3.7 follow-up

The Windows x64 build passed 205 unit tests. A separate playback-device test moved a private silent WASAPI session from 40% to 42%, kept the session muted and left the master endpoint volume unchanged. The portable ZIP and setup extracted identical binaries and license files.

A desktop check opened Lightbar Start 12 pixels from the left edge with centered app icons. Unit checks cover left-edge placement and Windows Start host identification. The native Windows Start window did not appear during the desktop observation, so its live position remains unverified.

## Lightbar 0.3.6 follow-up

The Windows x64 build passed 203 unit tests, with four upstream tests ignored. A pinned Steam launcher and its existing helper-owned window appeared as one taskbar button. That button restored both a minimized Steam window and a window temporarily hidden for the test. The live Steam process was unelevated. The elevated relaunch path uses the Windows consent prompt when Steam has no restorable window.

A live check selected Quit Lightbar in the normal taskbar context menu, confirmed Lightbar exited, and verified the Windows taskbar returned. The portable ZIP and setup extracted identical binaries and license files.

## Lightbar 0.3.5 follow-up

The Windows x64 build passed 202 unit tests, with four upstream tests ignored. Lightbar Start opened Windhawk using its registered Windows shortcut. CaptureGuard's desktop shortcut pointed to a deleted folder. With the shortcut corrected, CaptureGuard started. Windows reported that its existing window was hung. After the user authorized a restart, the repaired shortcut opened a visible, responsive CaptureGuard window.

The release desktop suite measured outward movement on both sides of the selected app while its center stayed fixed. Both neighbors returned to their original sizes and positions after the pointer left. Settings, auto-hide, borderless fullscreen, Alt+Tab, watchdog recovery and Explorer restoration passed on two 96 DPI displays. The portable ZIP and setup extracted identical binaries and license files.

## Lightbar 0.3.4 follow-up

The Windows x64 build passed 201 unit tests, with four upstream tests ignored. A Windows Explorer resource check returned distinct 24 px and 48 px icons for the switcher label and preview fallback at 96 DPI.

On two 96 DPI monitors, the release opened the switcher at the center of the cursor's monitor while the active window was on the other display. With fixed app pins in the test profile, moving from one side of the selected button to the other left the selected icon and both neighboring icons unchanged. The neighbors animated on entry and returned to their original size on exit. The portable ZIP and setup contained identical binaries and notices.

## Lightbar 0.3.3 follow-up

The Windows x64 release passed 200 unit tests, with four upstream tests ignored. Live testing opened Alt+Tab on the cursor's monitor while the foreground window was on the other monitor. At 35% and 0% backdrop opacity, the DWM previews retained their exact source colors. Clicking a card's close button closed the source window and removed its preview while the switcher stayed open.

Screen samples showed 19 distinct frames in a neighboring icon during dock magnification. Both adjacent icons grew, settled and returned to their original appearance after the pointer left. The release desktop suite passed fullscreen, auto-hide, settings, Alt+Tab and watchdog checks on two 96 DPI monitors. An earlier debug run timed out during the auto-hide check. The installer and portable ZIP contained identical application binaries and license files.

## Lightbar 0.3.2 follow-up

The Windows x64 build passed 198 unit tests, with four upstream tests ignored. A clean Lightbar profile imported all 10 current Windows Start pins in their exported order and exposed each pin through the custom Start menu. In the native Start check, Explorer's own taskbar stayed within its two-pixel edge strip. A delayed automatic launch was suppressed after Quit, and running the executable directly started Lightbar again.

The desktop regression run verified bottom-edge placement and maximized-window clearance, settings persistence, floating auto-hide, borderless fullscreen behavior, live DWM previews and selection in Alt+Tab, watchdog recovery, and restoration of the Explorer taskbar on exit. Both connected displays were at 96 DPI. A full reboot and elevated application window coverage remain unverified.

## Lightbar 0.3.1 follow-up

The Windows x64 build passed 197 unit tests, with four upstream tests ignored. Windows testing imported the 12 Explorer pins in their saved order and confirmed that the permanent taskbar settles at the monitor's bottom edge. The Start and Search controls remain at the leading edge even when application icons are centered.

Sonora displayed its media footer at its imported pin position. In a separate silent Windows media session, each footer button delivered the expected Previous, Play, Pause or Next event. Opening previews uses the Windows media session service on demand, and Lightbar releases the playback update subscription when the preview closes.

| Idle with the same 12 pins and glow off | 0.3.0 | 0.3.1 |
| --- | ---: | ---: |
| Taskbar private working set | 7.44 MiB | 7.12 MiB |
| Taskbar private committed memory | 10.98 MiB | 10.71 MiB |
| Taskbar total working set | 48.71 MiB | 45.85 MiB |
| Taskbar CPU time per second | 3.50 ms | 2.92 ms |
| GPU Engine utilization attributed to the taskbar PID | 0.00% | 0.00% |

These Windows x64 release builds were measured for about 40 and 43 seconds respectively, with thumbnail previews closed. The portable ZIP and setup extraction produced matching application binaries and license files.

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
