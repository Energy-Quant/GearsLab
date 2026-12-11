# GearLab 1.2.0-dev.5 — hypoid wheel root

Local build, Linux, 2026-12-11. The upstream stable tag, installed SolidCraft
and CLI were all 0.60.2. The tested ZIP is
`artifacts/hypoid-root-dev5/final/gearlab-configurator-1.2.0-dev.5.zip`;
SHA-256 `f1f8be0e10245506deff9d277c8862f5b4fdb3832dee088154b3f2cbae251f0c`.
Its frozen-source rebuild compared byte-for-byte equal. Neither the user's
installed plugin nor the old model was upgraded in place. Rebuild the pair
to change its existing geometry.

## Reported case

24/96 teeth, shaft angle 90°, offset +22 mm, outer module 2 mm, face width
30 mm, trace angle +25°, trace radius 95 mm, pressure angle 20°, backlash
0.15 mm. The change replaces the constant-angle continuation under the hob
sweep with the resolved rounded-tool limit. It retains the top ten original
radial levels and adds six graded intervals from there to the floor. The
same levels are paired between loft sections. It does not modify pinion
geometry or apply a correction after trimming.

- End profiles: the old wheel returned 0.416523 mm at the toe and 0.821737 mm
  at the heel. On the new wheel neither side returns by 0.005 mm (the gate
  tolerance) in any of the 96 spaces on either trimmed end. The measurements
  are circumferential arc lengths, not radial cut depths. Assembly and Parts
  mode both passed on their reopened native solids.
- Interior check on independently reopened STEP: 192 normal rays over a pitch
  at each of 2%, 25%, 50%, 75% and 98% of the face width. In dev.4, 102 of
  960 rays found material above an enclosed root gap. In dev.5, none did.
  All rays returned usable intersections; the final run needed no seam retries.
- Unchanged samples: all 286 compared pinion sector vertices, all 357 compared
  wheel vertices above the changed band (17 stations), and both occurrence
  transforms matched dev.4. Preview and assembly Apply gave identical native
  B-rep fingerprints. Both gears are positive-volume, single-shell solids.
- Backing: in 19 stations the smallest sampled under-root ligament was 6.435 mm
  for the wheel and 25.427 mm for the pinion; the geometric stock requirement
  for this pair was 6.128 mm. The limiting rays were also checked using native
  point classification.

## Reopened motion

Every nominal pose listed here had a completed exact interference query,
zero intersections and a positive closest-surface distance. The pose count
includes both ends of a pinion tooth period.

| Pinion/wheel | Angle | Offset, mm | Poses | Closest-surface range, mm |
|---|---:|---:|---:|---:|
| 24/96 | 90° | +22 | 9 | 0.04573–0.04723 |
| 24/96 | 90° | +20 | 3 | 0.04556–0.04560 |
| 16/80 | 80° | +22 | 9 | 0.04899–0.05246 |
| 20/40 | 90° | +8 | 9 | 0.03643–0.04355 |
| 20/40 | 90° | −9 | 9 | 0.03223–0.04304 |

The independent free-play probes hold the pinion at half pitch, disconnect
the link on disposable copies and turn the wheel in each direction. A
positive overlap at the bounded biased pose demonstrates that contact can
be reached; it is not an overlap at the nominal assembly pose. These are
sampled no-load geometry checks, not continuous collision certification,
contact-pattern analysis, fatigue life, or manufacturing settings.

## Package Gates

The final ZIP passed the package check, 135 Rust tests, build modes, the
attached-family suite, both signed hypoid seat and manufacture cases, shaft
join checks, hidden construction-sketch persistence, and GUI seat preselection.
This iteration does not requalify every dev.4 GUI flow or other OS.

The earlier eight-interval candidate in the *parent* evidence directory is
not the deliverable. It removed the positive-offset hook but failed a native
wheel trim at −9 mm (`Bad CurveCusp`); rotating the blank seam did not cure it.
The final six-interval geometry passed the same trim, attached build and motion.
The earlier run also exhausted the normal 45 s interference budget on the large
wheel. The final large-wheel check allowed 240 s per pose, without relaxing
clearance, completeness or interference assertions.

## Reproduction

Use the final ZIP and the saved models in its directory. Write fresh reports
outside that directory; `check_bevel_backing.py` needs `cadquery-ocp`.

```sh
python3 configurator/check_hypoid_root.py "$D/user-24-96.sc" "$NEW/end-return.json"
python3 configurator/check_spatial_mesh.py "$D/user-24-96.sc" "$NEW/mesh.json" --intervals 8 --budget 240
python3 configurator/check_bevel_backing.py "$D/user-24-96.sc"
```

`root-before-after.png` shows the same native camera, crop and rendering on
dev.4 and dev.5. The lines on the curved flanks are native sectional face
boundaries; the visible change at the heel is the shape of the solid itself.
