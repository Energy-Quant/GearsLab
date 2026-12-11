# GearLab 1.2.0-dev.3: fit a pair on two existing cylinders

Local development package, not a published release. Tested on Linux on
2026-12-11. The upstream stable tag was `v0.60.2`; both the installed
SolidCraft desktop and CLI reported `0.60.2`. Tests used disposable designs,
profiles, plugin directories and (for the desktop) a private Cage compositor.

- ZIP: `artifacts/shafts-first-dev3/final/gearlab-configurator-1.2.0-dev.3.zip`
- SHA-256: `3252ba33269992e14eb4e895b36d61ee586f0324919e9ed62e69f1ab8e4f4826`

The ZIP one directory above `final/` is an **earlier candidate**, despite its
identical filename. Its checks are not counted here. The final change shows
the entire fit summary in the native dialog hint even when the text box clips.

## User scenario

1. Open the cylindrical family, choose **Attach to model**, then pick the
   pinion cylinder sidewall followed by the wheel cylinder sidewall. Leave
   **By selected shafts (auto module)** selected.
2. Set target ratio to **1.94**, leaving the ISO first series, ISO 53 profile
   and **0.1%** tolerance. There is no centre distance to type. For axes 50 mm
   apart the displayed fit is **50.000 mm | m=1 mm | 34/66 | i=1.94118**.
3. Preview, then Apply. At a manually fixed 2 mm module, the form instead
   explains why the **17/33** pair would undercut the pinion. GearLab does
   not move the shafts, change the selected manual module or widen the
   tolerance to force a solution.

## Evidence on the final ZIP

| Check | Observed result |
| --- | --- |
| `check_shaft_fit_gui.py` (English desktop, eframe/GLES2) | Real pointer clicks picked two different curved faces. The 1280 x 720 window displayed the measured distance, module, tooth counts and ratio. Native Preview showed both gears without changing revision, bodies, joints or stored data. Apply produced two closed positive-volume gears with separate native mounts. |
| `check_shaft_fit.py` (English and Russian) | Root cylinder radii 5 and 8 mm, base elevations 0 and 4 mm. CLI Preview and Apply agreed on 50 mm, normal module 1 and 34/66 teeth. The original cylinders retained their geometry and positions. |
| Save, reopen and drive | Mounts resolved against `F1:side`, then `F2:side`. Driving the pinion 90 degrees moved the wheel -46.3636363636 degrees, as required by the -34/66 motion ratio. |
| Invalid inputs, English and Russian | A plane, duplicate, stale revision, zero tolerance for this example, incorrect manual centre of 51 mm and the undercut at module 2 were rejected without a document change. The same references worked with manual module 1 or automatic sizing. |
| Recovery after a failed Apply (English desktop) | Clicking Apply at manual module 2 reported the 17/33 undercut. The form stayed open with both viewport picks in order; revision, bodies, joints and plugin storage were unchanged. Switching the same dropdown to automatic sizing without re-picking, then pressing Apply, built 34/66 at module 1 on the original faces. See `manual-recovery-acceptance.log` beside the ZIP. |
| Placed component check | A second cylinder authored at its component origin was rotated 90 degrees about Z, translated to (50, 0, 4) mm and grounded in the disposable fixture. Its world geometry yielded 50 mm, 34/66; mount 1 resolved against the root and mount 2 against the placed occurrence. |
| Standard package and build modes | `solidcraft-cli plugin check` returned `ok: true`, no problems. Parts-only builds, legacy motion linking and missing-reference rejection passed. |
| Existing attached assemblies | All six families passed build, save, reopen and native motion on tilted fixtures, including oblique, hypoid, globoid and both cycloidal stator variants. Every record names the final archive digest. |
| Layout parity | For spur, planetary and cycloidal examples, Preview and Apply had matching feature and B-rep digests, occurrence poses and measured volumes. |

Focused logs: `shaft-fit-headless.log`, `shaft-fit-gui.log` and
`placed-faces.log` beside the final ZIP. The GUI log names the screenshot
directory; `04-ephemeral-preview.png` shows the fit **before** Apply.
The headless CLI preview can retain draft bodies in its disposable session;
that is not the desktop's document behaviour.

Package and regression logs alongside the ZIP: `plugin-check.json`,
`build-modes.log`, `attached-families.log` and `layout-parity.log`.

The source test run passed 124 Rust tests. Schema/help validation checked
355 fields and 32 entries; the generated manifest is 130,396 bytes.
Windows, macOS and the user's own document were not tested. This is a
geometric and kinematic check, not a load rating for the pair.

For the original reproduction and the two reference repositories, see
[the design plan](PLAN-SHAFT-FIT.md). The [user guide](INTERFACE.md#fit-a-cylindrical-pair-to-selected-shafts)
describes automatic versus fixed module selection.
