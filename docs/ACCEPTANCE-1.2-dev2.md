# GearLab 1.2.0-dev.2 acceptance

Tested on 2026-12-10 in the `vivid-aspen` worktree, based on `3539e7daa8a6e9b45de7525465bc1f9a5572946d`. Upstream stable was `v0.60.1`, and the tested SolidCraft desktop and CLI both reported `0.60.1`.

- Archive `gearlab-configurator-1.2.0-dev.2.zip`
- SHA-256 `3a468b0e9f960cb057b11d416e9b636562578a4cfc26d0fad541468cbf8de973`
- Build command `python3 configurator/package_local.py "$PWD/artifacts/bindings-guidance-dev2"`
- Local evidence `SHA256SUMS`, `versions.log`, `versions-final.log`, `package-build.log`, and the logs below

The host and CLI ran with disposable settings, HOME, XDG and plugin directories. The desktop settings check used a private Linux Cage compositor. The archive digest verified after the tests, and no new CAD or compositor processes remained. See `digest-check.log` and `process-cleanup.log`.

## ZA wheel width validation

The reproduction uses `worm-family` with `worm_length_mm = 40`, `wheel_face_width_mm = 38`, and `wheel_blank_width_mm = 40`. The dialog runs the same section validation and reports the specific failure on `wheel_face_width_mm`. It tells the user to narrow the toothed rim and increase blank width for a wider body. Preview and Apply still calculate the estimated width limit after rejecting the input.

The Rust regression checks the original throat diagnostic and localized recovery text in Russian and English. It checks that dialog validation leaves the estimate absent and that full preparation returns the field error with a **25.3 mm** estimate.

On the packaged plugin, both CLI languages rejected the 38 mm input in Preview and Apply, gave the same estimate, and left no saved file. Reducing the rim to 20 mm with the blank still at 40 mm produced an exact B-rep preview in both profiles. See `za-width-ru-en.log`.

## Verification

| Command | Result | Local log |
| --- | --- | --- |
| `git diff --check` | Passed | `diff-check.log` |
| `cargo test --locked --manifest-path configurator/Cargo.toml` | 114 passed, zero failures | `cargo-test.log` |
| `python3 configurator/check_field_help.py --archive "$ZIP"` | Passed. 355 help fields, schema parity, 32 entries and a 130,172-byte manifest. | `field-help.log` |
| `solidcraft-cli plugin check "$ZIP" --json` | Passed with `ok: true` and an empty problems list. | `plugin-check.log` |
| `python3 configurator/check_build_modes.py "$ZIP"` | Passed for parts, legacy gear link and missing attachment datums. | `build-modes.log` |
| `python3 configurator/check_attached_families.py "$ZIP"` | Passed. Six families on tilted fixtures, plus oblique, hypoid, globoid and both cycloidal stator styles. The script checked native mounts and motion after saving and reopening. | `attached-families.log` |
| `SOLIDCRAFT_WINDOW_RUNNER=eframe WLR_RENDERER=gles2 python3 configurator/check_settings.py "$ZIP" --gui` | Passed with the repository test after stabilizing its pointer target. The original test timed out twice after clicking the previous Apply position. | `settings-gui-final.log`, `settings-gui.log`, `settings-gui-retry.log`, `settings-gui-diagnostic.log`, `settings-gui-stable.log` |
| `python3 configurator/check_layout.py "$ZIP" --case spur --case planetary --case cycloidal` | Passed. Preview and Apply matched in features, B-rep, poses and volumes in all three cases. | `layout.log` |
| `python3 configurator/check_za_width.py "$ZIP"` | Passed with the existing script. Invalid cases left no file. Default and wide ZA builds matched their previews and passed reopened B-rep measurements. | `za-width.log` |

The settings trace captured Apply moving from y=663 to y=631 as the help text wrapped. The repository test now waits for four consecutive matching positions of the named button before sending one real Wayland pointer click. The unchanged archive passed locale sync, precedence, restart, family alias routing, settings hooks, Apply, reopen and Cancel.

## Desktop picking evidence

The [development 1 desktop walkthrough](ACCEPTANCE-1.2-dev.md#desktop-picking-on-the-final-zip) records real viewport clicks from the earlier immutable `1.2.0-dev.1` ZIP, SHA-256 `3f47624af3d6e74889232a7ceced412f502540727f427ae7697b5d0f5b7beeb8`. Its `interface.png` and `viewport-complete.png` show the first and second cylindrical datum selections, and `viewport-picking.log` records Apply. Viewport picking was carried forward as dev.1 evidence. Desktop coverage for dev.2 focuses on settings. The ZA width recovery was exercised through the CLI and the Rust form hook. Windows and macOS were outside the test scope.
