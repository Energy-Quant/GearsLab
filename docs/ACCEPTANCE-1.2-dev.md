# GearLab 1.2 development acceptance

Tested on 2026-12-10 in the `vivid-aspen` worktree. The accepted test artifact was built from the reviewed local sources for GearLab `1.2.0-dev.1`, based on `3539e7daa8a6e9b45de7525465bc1f9a5572946d` (published GearLab `v1.1.0`). SolidCraft desktop and CLI both reported `0.60.1`. The upstream latest stable tag at the time of the gate was `v0.60.1`.

- Local archive: `artifacts/bindings-guidance/gearlab-configurator-1.2.0-dev.1.zip`
- SHA-256 `3f47624af3d6e74889232a7ceced412f502540727f427ae7697b5d0f5b7beeb8`
- Build command `python3 configurator/package_local.py "$PWD/artifacts/bindings-guidance"`
- Local checksums and logs: `artifacts/bindings-guidance/` (not tracked in Git).

All host and CLI checks used disposable settings, HOME and XDG directories. GUI checks ran in a separate Linux Cage compositor. Earlier screenshots and checks for the archive beginning `e42382c2` belong to the previous development snapshot.

## Results

| Check | Result |
| --- | --- |
| `cargo test --locked --manifest-path configurator/Cargo.toml` | 113 passed, zero failures. Includes bilingual validation and preflight errors with the original field IDs and model names. |
| `python3 configurator/check_field_help.py --archive "$ZIP"` | Passed. 355 help fields, schema parity, 32 entries and a 130,172-byte manifest. |
| `solidcraft-cli plugin check "$ZIP" --json` | Passed with `ok: true` and an empty problems list. |
| `python3 configurator/check_build_modes.py "$ZIP"` | Passed. Parts, legacy gear link and missing attachment references. |
| `python3 configurator/check_attached_families.py "$ZIP"` | Passed. Six-family tilted fixture gate with ordered snapshots, native joint origins, saved and reopened designs, and measured motion. The `spur` fixture also checks the public empty-capture error, the empty launcher's form request, and the matching snapshot and revision tokens. Also passed for `oblique`, `hypoid`, `globoid`, and both cycloidal stator styles. |
| `python3 configurator/check_settings.py "$ZIP" --gui` | Passed with `SOLIDCRAFT_WINDOW_RUNNER=eframe` and `WLR_RENDERER=gles2`. Covers locale sync, precedence, restart, family alias routing, settings hooks, Apply, reopen and Cancel. The initial default-runner attempt timed out waiting for the settings file after Apply. Both logs are retained. |
| `python3 configurator/check_layout.py "$ZIP" --case spur --case planetary --case cycloidal` | Passed. Preview and Apply matched in features, B-rep, poses and volumes for all three cases. |

A separate check found a limit in the worm-family dialog: a ZA wheel with a
38 mm toothed rim, 40 mm worm length and 40 mm blank width exhausts the host's
WASM fuel instead of explaining the invalid width. This also reproduced on
the published 1.1.0 archive on the same host. In a disposable diagnostic copy
of dev.1 with only that dialog hook disabled, the unchanged builder reported
an approximate 25.3 mm rim limit for this fixture. No fuel limit was raised.

## Desktop picking on the final ZIP

Opened the cylindrical launcher on a disposable two-cylinder design and applied Attach to model. In the native English family form, opened the picker and clicked the curved pinion face followed by the curved wheel face in the 3D viewport. SolidCraft reported face index 0 from each of the two separate bodies in that order. The form showed the next role at 1/2 and the complete ordered selection at 2/2. Apply created an attached spur pair with a 72 mm center distance. The native mount references resolved to `F1:side` and `F2:side` in order.

Local evidence in `artifacts/bindings-guidance/`: `interface.png` (first
reference), `viewport-complete.png` (second reference), `viewport-settings.png`
(help), and `viewport-picking.log` (selection and Apply results).

These are unmodified SolidCraft control screenshots from private Linux Cage sessions using the SHA-256 above. The screenshots cover settings and inline reference guidance. Native hover behavior was not retested on this archive. Windows and macOS were outside the gate's scope.
