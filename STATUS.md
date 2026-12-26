# gpui launch research status

- State: done (research), waiting for an explicit task and branch
- Updated (UTC): 2026-12-26T01:23Z
- Phase: research only, no code or test changes
- Status branch: `status/gpui-launch`
- Task branch: `task/gpui-launch` (read only, unchanged)
- Base: `f21f2f9397f1b9b6a35f69e28db00c5abf268899`
- Upstream tip when checked (01:23Z): `TelegramMessenger/gpui` branch `telegram`, `132cf2962207ef731c596ff6a1fdf3736fd67dde` (#2696). Three merges since the base: #2694, #2695, #2696
- Last tested commit: the base, `f21f2f9397f1b9b6a35f69e28db00c5abf268899`
- Tests run at the base: 164 passed, 0 failed
  - X11: 134 passed, 0 failed
  - Wayland (Sway): 30 passed, 0 failed, 7 ignored

## Conclusion

No candidate qualifies. I found no gpui bug, confirmed or likely, that keeps people from using Telegram on Linux or Windows.

There is one possible fallback. It moves duplicate code into one place and fixes nothing that Telegram users would see. I don't recommend it over a real failure report.

## Fallback: one shared check for backdrop effect steps

- Task link: I know of no issue for it. Related merges from the last day: https://github.com/TelegramMessenger/gpui/pull/2612, https://github.com/TelegramMessenger/gpui/pull/2622, https://github.com/TelegramMessenger/gpui/pull/2624
- Evidence: code reading only.
- Problem: each GPU renderer has its own copy of the rules for a valid effect, and the copies differ. For example, Metal refuses a compute step without workgroups, while Direct3D 11 and wgpu accept it. wgpu lets steps write an image with several mip levels, and the other two refuse it.
- Effect on Telegram: none found. The effects that Loom builds pass the rules of all three renderers. For example, Loom only sends effect images with one mip level.
- Files, with lines at `132cf2962` (same as the base):
  - `crates/gpui/src/effect.rs`: 144 (`EffectTexture::validate`, the only shared check today)
  - `crates/gpui_renderer_d3d11/src/directx_renderer/effect.rs`: 429 (`prepare`), 1273 (`check_step`)
  - `crates/gpui_renderer_metal/src/metal_renderer/effect.rs`: 499 (`prepare_steps`), 1298 (`validate`)
  - `crates/gpui_renderer_wgpu/src/wgpu_renderer/effect.rs`: 545 (`prepare`), 582 (`wanted`), 852 (`layout`)
- Minimum change: one check in `crates/gpui/src/effect.rs` for the rules that don't depend on the device. Limits of a device stay in its renderer. I estimate 40 to 60 fewer lines without tests.
- Reproduction: a unit test that gives the same invalid effect to each renderer's check.
- Test plan: a unit test per rule in `gpui`, the existing tests of the three renderers, and `crates/gpui_platform/tests/renderer.rs`. The Metal and Direct3D 11 tests need a Mac and a Windows machine.
- Conflicts: none seen among public pull request heads up to #2696, judged by commit subjects. Others are merging similar changes to the same files, so the risk is real.
- Uncertain: the exact line count, and whether it applies cleanly to `main` of `zed-industries/gpui`, which I did not check.

## What I checked by hand on Linux

All with the unchanged base and small local test programs that are not in the repository.

- Typing, clicks, pop-ups, dialogs, minimize, maximize and full screen on X11 (Openbox), KDE (KWin 5.27), GNOME (Mutter 46) and Sway 1.9. Not every case ran on every desktop.
- Moving the window by its own title bar on all four, and resizing it by its edges on X11 and Sway. Clicks and typing worked afterwards.
- English, Russian, German and Arabic layouts with Ctrl shortcuts (X11 and Sway), and dead keys (X11). Korean and Chinese input with fcitx5 (X11, and most steps on Sway).
- Held keys, modifiers and mouse buttons while the focus changes (X11).
- Two monitors with different scales, and unplugging one (Sway).
- Partial redraws compared with full redraws on screen: 24 runs, 1,640 steps, 0 differences.
- Text layout compared with HarfBuzz: all 3,624 emoji sequences up to Emoji 14 correct. 85 of 11,168 text lines differ. Those I looked at are cosmetic or come from my comparison. A few were not examined.
- Code reading: I found no gpui function that Loom's bridge needs and that Linux or Windows lacks since #2696.

## Seen, but not candidates

- Wayland, Sway with fcitx5: unfinished composed text is lost when the window loses focus. gpui removes it on purpose (`crates/gpui_platform_linux/src/linux/wayland/client.rs`, line 1078 at the base).
- Sway 1.9: a click is lost when a pop-up closes under a still mouse, and a window keeps its scale after its monitor is unplugged. Both come from Sway.

## Skipped checks

- Running anything on Windows or a Mac. From Linux, `gpui_platform_windows` and `gpui_renderer_d3d11` (with tests) and `gpui_renderer_metal` pass `cargo check` for their own targets.
- The Windows backend was only partly read. I found nothing in the parts I read.
- The test suites on the three newer upstream commits. In the Linux backend they change only notifications.
- Visual tests, other suites, IBus, a real GPU, and drag and drop or middle-click paste by hand.

## Missing access and tools

- The two rules pages could not be opened from here. The coordinator read them and handles issue searches and claims:
  - https://github.com/TelegramMessenger/telegram-macos/issues/1244
  - https://github.com/TelegramMessenger/Loom/issues/3576
- Upstream issues, comments and pull request states are not readable. Public git data is.
- No Windows machine, no Mac, no Swift toolchain, so Telegram itself was not run.

## Direction

- Find one real Linux or Windows launch blocker in gpui, plus a backup. Moving duplicate platform code into one place, or removing obsolete code, is also allowed.
- Out of scope: speed work, features, API changes, dependency bugs, polish, unrelated cleanup and owned work.
- Avoid https://github.com/TelegramMessenger/Loom/issues/3769 (Ctrl and Escape in a focused web view), and the full-screen and monitor work on the media viewer.
- No implementation, claims, pull requests or posts until there is an explicit task and branch.

## Open questions

- Is there a reported Linux or Windows failure that I should reproduce?
- If not, should I do the fallback?
