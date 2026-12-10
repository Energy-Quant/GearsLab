# GearLab 1.1.0

This is a minor version of the configurator plugin, not a new version of the optional Linux player. The player remains at 0.16.0 and is not bundled.

## Changes since 1.0.0

- Cylindrical and rack forms now separate preferred and second-choice ISO, GOST and DIN module series. Existing `iso`, `gost`, `din` and `standard_module` inputs remain supported. The 25° full-depth and 20° stub rack profiles are project presets. UI and API handling reject values outside the selected series instead of silently substituting another size.
- Tangential bevel, circular bevel and hypoid teeth now use extended section lofts trimmed to the blank at the toe and heel. The tooth sector is repeated with a native circular pattern. Construction sketches are addressed by their numeric feature IDs, not by names shared with user sketches.
- Both English READMEs now show the parameter-to-model workflow and link to English [geometry notes](GEOMETRY.md), a [gallery](GALLERY.md) and [contribution rules](../CONTRIBUTING.md). Existing Russian technical material remains available.

## Tested archive

| Item | Result |
| --- | --- |
| Date / test platform | 2026-12-10, Linux x86-64 |
| Host and CLI | Both 0.60.0; matched the [upstream stable tag](https://github.com/tangency-labs/solidcraft/releases/tag/v0.60.0) on the test date |
| Artifact | `gearlab-configurator-1.1.0.zip` |
| SHA-256 | `8a845d4949f9b18b1ddc636dc4bcb4c806e038e91993a045dd7eb0a7bc0a1546` |
| Configurator unit tests | 99 passed; none failed or ignored |
| Host package check | `ok: true`, no reported problems; packaged manifest matches the source manifest |
| Catalog and build modes | Passed: module selections, project profiles, invalid values, separate parts, legacy motion links and missing attachment datums |
| Attached mechanisms | Built, saved, reopened and drove the test configurations, including both cycloidal stator designs |
| Preview vs Apply | Tangential, circular and +8 mm hypoid pairs: closed solids, matching preview/Apply geometry and poses. Their saved B-reps and occurrence poses also matched the previous 0.59.0 development models. |

The discrete interference/clearance sweep over a tooth step was **not repeated** for this archive. A matching B-rep is useful regression evidence, not a new contact analysis. Auto-hiding sectional sketches across reopen remains a known limitation. The spline-flank prototype is not included. The [hypoid render](images/gearlab-110-hypoid.png) is from this exact archive. A private desktop test did not obtain a usable GUI session, so the archived window captures are not evidence of a 1.1.0 GUI run. See [geometry and evidence](GEOMETRY.md).

## Reproduce

Use a matching host and CLI on `PATH`, plus Rust, the WASM target and `wasm-tools`. From the repository root, build the archive and use a disposable CAD profile. Keep the normal Cargo/rustup directories available when building.

```sh
cargo test --locked --manifest-path configurator/Cargo.toml
cargo run --locked --manifest-path xtask/Cargo.toml -- package "$PWD/artifacts/release-110"
ZIP="$PWD/artifacts/release-110/gearlab-configurator-1.1.0.zip"
QA="$(mktemp -d)"
(
  export HOME="$QA/home" XDG_RUNTIME_DIR="$QA/runtime"
  export XDG_CONFIG_HOME="$QA/config" XDG_DATA_HOME="$QA/data"
  export XDG_CACHE_HOME="$QA/cache" XDG_STATE_HOME="$QA/state"
  export SOLIDCRAFT_SETTINGS_DIR="$QA/settings"
  mkdir -p "$HOME" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" \
    "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$SOLIDCRAFT_SETTINGS_DIR" "$QA/plugins"
  chmod 700 "$XDG_RUNTIME_DIR"
  set -e
  solidcraft-cli --plugins-dir "$QA/plugins" plugin check "$ZIP" --json
  python3 configurator/check_tooth_catalog.py "$ZIP"
  python3 configurator/check_build_modes.py "$ZIP"
  python3 configurator/check_attached_families.py "$ZIP"
  python3 configurator/check_layout.py "$ZIP" --keep-models "$QA/models" \
    --case oblique --case circular --case hypoid-positive
  sha256sum "$ZIP"
)
```

The manifest's minimum host version is not a claim that every intermediate SolidCraft version was tested.
