# GearLab 1.3.0: release acceptance

Tested on Linux x86-64 on 2026-12-11. [Upstream stable SolidCraft](https://github.com/tangency-labs/solidcraft/releases/tag/v0.60.2), the installed desktop and CLI were all **0.60.2**. Host checks used disposable HOME, XDG, settings and plugin directories; they did not install into the working CAD profile.

- Asset: `gearlab-configurator-1.3.0.zip`, 358,294 bytes.
- SHA-256: `5ea642e9faea44e7841957245771f1f877d0ba33a651ca2afacdb29249d49c69` (unchanged after the checks).
- Provenance: before promotion all 53 build inputs matched the frozen [dev.5 source](ACCEPTANCE-1.2-dev5.md). The release changes the version once in the crate manifest, lockfile and generated plugin manifest. The nine packaged icons match dev.5 byte-for-byte. The rebuilt WASM and the ZIP are not byte-identical to dev.5.

## Checks on the stable build

| Check | Result |
| --- | --- |
| Locked Rust tests; manifest generation | 135 passed, zero failed or ignored. Checked-in manifest matches its generator. |
| Host package and public field contracts | `ok: true`, no problems; 388 documented fields, 32 entries, 128,625 manifest bytes. Compared with the public 1.1.0 schema. |
| Build modes and ordinary attachments | Separate parts, legacy links and missing-reference rejection passed. Built, saved, reopened and drove the six mechanism families, including oblique, hypoid, globoid and both cycloidal stators. |
| Shaft fit, joining and settings | Bilingual shaft fit passed. Flat, stepped and placed blanks each produced one closed manufacturing solid; invalid targets, gaps and containment were rejected. Settings passed locale sync, precedence, restart, routing and alias previews. |
| High-offset wheel | Ran fresh Preview and Apply for 24/96, 90°, +22 mm, external module 2 mm, 30 mm face, +25° trace, 95 mm radius, 20° pressure angle and 0.15 mm backlash. Both positive-volume solids, feature and B-rep fingerprints, occurrence transforms and measured volumes matched the dev.5 fixture. On the reopened wheel, neither wall turned back by 0.005 mm in any of the 96 tooth spaces on either end. This threshold is circumferential distance, not radial depth. |

For that last fixture the native body-cache SHA-256 was `0e68f3f774c81e9d67c5c0e9bd1a88a135ebd8ccf40610caca1fc335348da35d`; the feature SHA-256 was `4a9510b6b72afecefc19d4b243f99fa336d5b8b7130a5d1d35b65dea2be2092b`. These fingerprints are not the ZIP checksum.

No release gate failed. GUI interaction, the full family-seat matrix, the internal STEP ray survey, rim thickness sampling and the five-fixture interference/free-play sweeps were **not repeated on the stable ZIP**. The [dev.4 seat and GUI evidence](ACCEPTANCE-1.2-dev4.md) and [dev.5 geometry and motion evidence](ACCEPTANCE-1.2-dev5.md) identify the exact archives on which they ran. Windows, macOS, loaded tooth contact, strength and machine settings were not qualified.

## Reproduce

Start at the tag's repository root. Build under the normal Rust toolchain profile; run the CAD checks under a disposable profile. The following uses a new output directory and leaves the installed plugin alone.

```sh
set -eu
gh api repos/tangency-labs/solidcraft/releases/latest --jq .tag_name
solidcraft --version; solidcraft-cli --version
D=$(mktemp -d)
python3 configurator/generate_manifest.py --check
cargo test --locked --manifest-path configurator/Cargo.toml
python3 configurator/package_local.py "$D"
ZIP="$D/gearlab-configurator-1.3.0.zip"
sha256sum "$ZIP"
git show v1.1.0:configurator/package/plugin.json > "$D/baseline-110.json"
python3 configurator/check_field_help.py --archive "$ZIP" --baseline "$D/baseline-110.json"
(
  export HOME="$D/home" XDG_RUNTIME_DIR="$D/runtime" XDG_CONFIG_HOME="$D/config"
  export XDG_DATA_HOME="$D/data" XDG_CACHE_HOME="$D/cache" XDG_STATE_HOME="$D/state"
  export SOLIDCRAFT_SETTINGS_DIR="$D/settings"
  mkdir -p "$HOME" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" \
    "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$SOLIDCRAFT_SETTINGS_DIR" "$D/plugins"
  chmod 700 "$XDG_RUNTIME_DIR"
  solidcraft-cli --plugins-dir "$D/plugins" plugin check "$ZIP" --json
  python3 configurator/check_build_modes.py "$ZIP"
  python3 configurator/check_attached_families.py "$ZIP"
  python3 configurator/check_shaft_fit.py "$ZIP"
  python3 configurator/check_integral_shaft.py "$ZIP"
  python3 configurator/check_settings.py "$ZIP"
)
```

To reproduce the high-offset check using the same `D` and `ZIP`:

```sh
PYTHONPATH=configurator python3 - "$ZIP" "$D" <<'PY'
import os, sys, tempfile
from pathlib import Path
from check_host import isolated_env
from check_layout import CASES, PAIR, check_case

case = 'hypoid-24-96-offset22'
params = dict(bevel_style='hypoid', pinion_teeth=24, wheel_teeth=96,
              shaft_angle_deg=90, axis_offset_mm=22, outer_module_mm=2,
              face_width_mm=30, trace_angle_deg=25, trace_radius_mm=95,
              pressure_angle_deg=20, backlash_mm=0.15)
CASES[case] = ('bevel-family', params, PAIR, True)
with tempfile.TemporaryDirectory() as home:
    os.environ.update(isolated_env(Path(home)))
    result = check_case(Path(sys.argv[1]), case, Path(sys.argv[2]))
    print(result['brep_sha256'], result['features_sha256'])
PY
python3 configurator/check_hypoid_root.py "$D/hypoid-24-96-offset22.sc" "$D/root.json"
```
