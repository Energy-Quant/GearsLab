# Shaft-first fit for attached cylindrical gears

## Frozen reproduction

The accepted GearLab `1.2.0-dev.2` ZIP has SHA-256
`3a468b0e9f960cb057b11d416e9b636562578a4cfc26d0fad541468cbf8de973`.
The reproduction used isolated SolidCraft and CLI 0.60.2. It picked the root
cylinder side faces at shaft X coordinates 0 and 50 mm with base Z coordinates
0 and 4 mm. The attached cylindrical pair used a specified center of 50 mm,
target ratio 1.94, ISO module 2, ISO 53 rack profile and 0.1% ratio tolerance.
Preview and Apply both gave a generic ratio/center rejection. Explicit teeth
17/33 isolated the unshifted pinion undercut. Changing only the fixed module to
1 in the same attachment snapshot gave 34/66, ratio 1.9411764705882353, center
50 mm and native mounts on `F1:side` and `F2:side`. The two tooth pairs have the
same relative ratio error of about 0.06064%.

The implementation takes the ordering principle from DevinJM3's axis-first
sizing and the distinction between fixed and derived inputs from ariankhatb's
sizing and persistence tests. GearLab uses its own plugin APIs, geometry
validation and existing host limits. [DevinJM3, axes.rs at e17cc1c](https://github.com/DevinJM3/solidcraft-Gear_Generator_Module/blob/e17cc1cbc521ecec127dc47b1ef0f953603bb4a4/crates/gear/src/axes.rs)
· [ariankhatb, select.rs at c5a6318](https://github.com/ariankhatb/solidcraft-Gear_Generator_Module/blob/c5a6318f775bb1101f128a05840213c4957701df/crates/gear/src/select.rs)
· [ariankhatb, gear_refs_tests.rs at c5a6318](https://github.com/ariankhatb/solidcraft-Gear_Generator_Module/blob/c5a6318f775bb1101f128a05840213c4957701df/crates/engine/src/cmd/gear_refs_tests.rs)

## Contract

1. The attached cylindrical launcher defaults to `layout="shafts"`. Resolve
   ordered, current native picks to their shaft geometry and measure the
   perpendicular separation of the lines. A picked surface position and the
   axial station of a cylinder origin have no effect on that separation.
2. With `series="iso"`, `target_ratio=1.94`, default tolerance 0.1%, and no
   `center_mm` or supplied module, size the 50 mm pair using validated integer
   counts and a valid series module. The expected result is module 1 with 34
   and 66 teeth. Both Preview and Apply use this design.
3. Explicit center, module, tooth counts, and tolerance remain constraints.
   For legacy `layout="center"` at 50 mm with explicit ISO module 2, explain
   the 17/33 undercut and suggest an actionable correction. Switching back to
   the shaft layout or explicitly selecting module 1 must work with the same
   picks. Invalid, stale or duplicate references and a zero tolerance on this
   ISO example fail before writing geometry. Existing `layout="teeth"`
   separate parts continue to accept explicit counts.
4. Apply builds two new closed bodies and keeps the selected order in the
   native attachment mounts. Saving and reopening resolves the mounts against
   the original fixture faces. Driving the pinion makes the wheel turn by
   `-34/66` times the driver angle.

## Immutable ZIP acceptance on Linux

On the day of acceptance compare the [latest stable SolidCraft release](https://github.com/tangency-labs/solidcraft/releases/latest)
against both local binaries. The initial check on 2026-12-11 found upstream
`v0.60.2`, desktop `0.60.2` and CLI `0.60.2`. This release changes
surface/kernel behavior, transformed assembly joints, plugin test behavior,
and the saved design format. Inspect the matching release before transferring
results between hosts. [SolidCraft v0.60.2 release](https://github.com/tangency-labs/solidcraft/releases/tag/v0.60.2)

Use the integration ZIP by absolute path in both commands.

```sh
python3 configurator/check_shaft_fit.py "$ZIP"
SOLIDCRAFT_WINDOW_RUNNER=eframe WLR_RENDERER=gles2 python3 configurator/check_shaft_fit_gui.py "$ZIP"
```

The headless check uses a persistent isolated CLI session for native selection,
revision, measurements, save/reopen and motion, in English and Russian. A CLI
dry run can leave exact preview solids in that session. It runs in a disposable
document and is followed by reopening the unchanged fixture and recapturing.
In the GUI check, a private Cage window uses real pointer clicks on the two
sidewalls and verifies the default attached flow, the ephemeral preview and
Apply. Record any manual recovery path exercised only through the CLI as such.

Keep evidence under `artifacts/shafts-first-dev3` or temporary storage. Record
the date, upstream tag, desktop and CLI versions, plugin version, archive SHA-256,
and the checks that ran, failed, or were skipped. The focused checks supplement
the package acceptance required by [AGENTS.md](../AGENTS.md).

## Earlier candidate: focused acceptance on 2026-12-11

This section is historical. Use the [final ZIP and its separate acceptance
record](ACCEPTANCE-1.2-dev3.md) for installation.

The archived plug-in `1.2.0-dev.3` passed both checks on Linux. Upstream was
`v0.60.2`, desktop and CLI were `0.60.2`, and the tested ZIP SHA-256 was
`fd3402890c12d2232d0c83f776d8c1088cf8042c6ef8a6c193fed043427f5921`.

- The headless run passed in English and Russian. The 5 and 8 mm radius
  cylinders had base Z coordinates 0 and 4 mm. The exact fit yielded 50 mm,
  ISO module 1, 34/66 teeth and ratio 1.9411764705882353. Two new closed solids
  had positive volume. The fixture measurements and face geometry survived
  Apply, reopen and motion. The re-resolved mounts were `F1:side` then
  `F2:side`. The 90° driver turn moved the wheel to −46.3636363636°.
- Both headless locales rejected a planar pick, a duplicate, a stale snapshot,
  zero ratio tolerance and a specified 51 mm center. Explicit module 2 gave
  the 17/33 undercut and advised shaft mode. The same picks recovered by
  specifying module 1 for the dry run and by choosing shaft mode for Apply.
  Explicit 24/48 separate parts built at 72 mm with module 2.
- A private English desktop used Cage, eframe and GLES2. The real pointer
  picked the two ordered sidewalls. The attached launcher's default form
  accepted ratio 1.94. Its Preview showed the measured 50.000 mm and both
  gears while revision, document bodies, joints and storage stayed unchanged.
  Apply recorded the exact automatic fit and the two native mounts. The
  1280×720 form clipped the combined result field, so the exact numeric
  checks use the headless Preview report and the GUI Apply record. The
  erroneous manual entry and same-pick recovery ran through the CLI only.

Evidence is under `artifacts/shafts-first-dev3` in
`shaft-fit-headless-acceptance.log`, `shaft-fit-gui-acceptance.log`, and the
GUI log's named screenshot directory. The frozen dev.2 package passed fixture
capture and rejected the new `shafts` input as expected. The broader
build-mode, attached-family and layout suites are outside this focused run.
