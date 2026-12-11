# GearLab 1.2.0-dev.4: shaft seats, integral blanks and bevel rim stock

Local Linux development package, not a published release. On 2026-12-11 the
upstream stable tag, installed SolidCraft desktop and CLI were all `0.60.2`.
The checks use disposable designs and profiles; they do not install into the
user's working CAD profile.

- Package and evidence directory: `artifacts/seated-dev4-integration/`
- ZIP: `gearlab-configurator-1.2.0-dev.4.zip`
- SHA-256: `8d2bc0285d0fd392f695965c9bdcfb842e1af80d1f3a4e74b78bca67fdc03dc2`
- Package check: `ok: true`, zero problems, 32 entries. The manifest contains
  388 documented fields and is 128,631 bytes. Both the v1.1.0 and dev.3 field
  contract comparisons passed.

## Reproduce in the desktop

1. Open a design with two parallel journals 50 mm apart. In the cylindrical
   **Attach to model** launcher, pick the pinion sidewall and then the wheel
   sidewall. For the reference example use automatic shaft sizing, ratio 1.94
   and 0.1% tolerance.
2. In **Axial seats (optional)** pick the wheel's end face or a shoulder
   adjoining a selected journal. Alternatively, preselect both shaft references
   and then the seat before opening the launcher. Clearing the seat should
   leave the axis picks and measured distance intact. The pair moves together;
   this control locates the gear face, it does not cut a bore.
3. For an assembly, leave **Join to selected body** off. For an integral part,
   enable it and pick a face of the original blank providing the intended
   shaft reference. Manufacturing Preview validates the input without building
   solids; Apply checks contact and joins material. The other member remains
   separate. Turning joining off again should require no new axis or seat picks.

See [the guide](INTERFACE.md#choose-axial-seats) for single-axis, nonparallel
and rack cases. For the hypoid reproduction use 20/40 teeth, 3 mm outer
module, 20 mm face width, 90-degree shafts, +8 mm offset, 20-degree pressure
angle, 30-degree trace angle, 80 mm trace radius and 0.15 mm backlash. Check
both members after saving and reopening, not only the viewport silhouette.
The negative-offset control uses -9 mm with the same other inputs.

## Verification scope

The [rim rule](BEVEL-RIM-BACKING.md) sizes material beneath the gap floor, not
the tooth itself. The plugin checks its stock envelopes, the native join and
the resulting shell. The separate reopened-solid check samples sections from
just inside the toe to just inside the heel on each member; it is **not** a
global minimum over every original spline surface. Discrete interference and
free-play checks are not load ratings, machine settings or a TCA.

[Recovery of an existing hypoid](HYPOID-ARTIFACTS.md) hides helper sketches
without altering history, placements or the original solid. It does **not**
retrofit the stock or the wheel's root relief. Rebuild for those changes.

## Results on the frozen ZIP

| Fixture | Required (mm) | Pinion, smallest sampled (mm) | Wheel, smallest sampled (mm) |
| --- | ---: | ---: | ---: |
| Octoid | 8.935 | 20.142 | 10.144 |
| Spherical involute | 8.935 | 20.140 | 10.144 |
| Oblique | 7.738 | 17.465 | 8.806 |
| Circular | 7.738 | 17.464 | 8.805 |
| Hypoid +8 mm | 9.005 | 20.319 | 10.215 |
| Hypoid -9 mm | 9.023 | 20.366 | 10.236 |
| Small spherical pair, absolute floor | 3.000 | 6.772 | 3.409 |

Each result uses 19 stations along the face, three circumferential sectors
and 18 ray angles per pitch per sector. The endmost cuts are 0.005 mm inboard.
The minimum is taken on rays passing through the bottom region of a tooth
space; a native point-classification check independently brackets material at
the limiting sampled ray. Results, exact poses and per-station lengths are in
`geometry/*-sections.json`; the displayed values come from
`geometry/rim-measurements.json`. The two hypoids also passed the end-trim
checks, and their sampled active surfaces matched the relieved reference
models without backing. The old +8 mm wheel had just 0.131 mm at the heel
witness. The same witness now remains inside the wheel to the design target.

At nine pinion positions from 0 to 18 degrees, neither reinforced hypoid pair
had a solid intersection. Sampled nearest clearance was 0.0350-0.0435 mm
at +8 mm and 0.0390-0.0437 mm at -9 mm. Independently biasing the wheel
after removing the gear link took up the play on both sides. See
`geometry/hypoid{,-positive}-mesh.json`. The deliberately undersized octoid
reported a 2.874 mm available **core radius** against 3.002 mm required with
allowance. In English and Russian both Preview and Apply rejected it without
changing the two shafts or document (`geometry/thin-{en,ru}.jsonl`).

| Check | Observed result |
| --- | --- |
| Preselection in the native desktop | Clearing the wheel end retained the 50 mm shaft measurement. Opening the launcher again with both sidewalls and the wheel end preselected placed both gear faces at Z = 22 mm; the wheel mount referenced `F2:side` and `F2:top`. |
| Shoulder on a tilted secondary shaft | One circular inner rim of a stepped blank located both members at local stations 4-11 mm. The named side/shoulder and placement survived reopen and motion (`tilted-shoulder.json`). |
| Join on/off in the native desktop | At a 16 mm seat the selected blank and pinion became one closed solid, with a separate wheel and no study. Preview/Cancel left the source design unchanged. Turning the checkbox off in the same form instead kept both shafts intact and produced the normal mounted gears, gear link and motion study. |
| Integral-shaft CLI | Flush and stepped blanks, including a rotated/translated occurrence, passed shape checks, save/reopen and Undo/Redo. Wrong, missing, duplicate, stale and joint-conflicted targets, an incompatible seat, a gap and containment did not alter the fixture. A valid Preview did not claim it had verified physical contact. |
| Other seated members | All 12 fixtures in `family-seats.jsonl` passed on this hash: octoid, spherical, oblique, circular, both hypoid offset signs, ZA, ZN, globoid, rack, planetary and cycloidal. Each exercised assembly seating and motion plus an explicit one-member manufacturing join. |
| No-seat compatibility | All 10 attached fixtures in `attached-families.jsonl` passed build, save, reopen and native motion, including both cycloidal stator forms. Parts mode, the legacy gear link and missing-datum refusal passed. The standalone rack, epicyclic, worm reference and ZA width regressions also passed. |
| Failed Apply and language | Native manual module 2 reported 17/33 undercut and kept both shaft picks. Switching the same form to shaft sizing produced 34/66 at module 1. The settings checks verified System/manual locale precedence, alias routing and native Cancel/Apply/reopen. |
| Hypoid construction sketches | At both offset signs, hidden helper groups survived Preview/Apply and reopen. A user sketch with the same name stayed visible, including after joining the +8 mm pinion to the stock. |
| Geometry parity | Preview and Apply produced matching B-rep and feature hashes, poses and volumes for all seven bevel/offset/floor fixtures and for spur, planetary, cycloidal, ZA, ZN and globoid examples. |
| Source and package | All 134 Rust tests passed. One stale unit test initially assumed `$defs` keys were field names; it now resolves the actual public references without changing the catalog assertions. The rebuilt archive matched the original byte-for-byte. Both Rust logs and `source-recheck/` are retained. |

The manual-recovery GUI probe initially read SolidCraft's transient error
status after moving focus. The preserved retry read it when displayed and
verified the same error, original selections and subsequent successful Apply.
See `gui-manual-recovery.log` and `gui-manual-recovery-ui.log`. Desktop PNGs
in `gui-preselection/` and `gui-seat/` are from the running application, not
standalone renders.

## Reproducing the gates

From the repository root set `D` to the absolute evidence directory and `Z`
to the ZIP in it. Set `NEW` to a new output directory outside `D`.
Run the CLI gates in a disposable HOME with separate XDG,
settings and plugins directories. The GUI scripts launch isolated compositors.

```sh
(cd "$D" && sha256sum -c SHA256SUMS)
solidcraft-cli plugin check "$Z" --json
cargo test --locked --manifest-path configurator/Cargo.toml
python3 configurator/check_build_modes.py "$Z"
python3 configurator/check_attached_families.py "$Z"
python3 configurator/check_family_seats.py "$Z"
python3 configurator/check_integral_shaft.py "$Z"
python3 configurator/check_shaft_fit.py "$Z"
python3 configurator/check_settings.py "$Z" --gui
python3 configurator/check_preselected_seats_gui.py "$Z" --evidence "$NEW/gui-preselection"
python3 configurator/check_seat_gui.py "$Z" --evidence "$NEW/gui-seat"
python3 configurator/check_hypoid_artifacts.py check "$Z"
```

Use a new, empty `$NEW` directory for fresh evidence. To generate the two
signed-offset models and repeat the independent geometry gates:

```sh
python3 configurator/check_layout.py "$Z" --case hypoid-positive --case hypoid --keep-models "$NEW"
python3 configurator/check_hypoid_heel_witness.py "$NEW/hypoid-positive.sc"
for k in hypoid-positive hypoid; do
    python3 configurator/check_sectional_ends.py "$NEW/$k.sc"
    python3 configurator/check_bevel_backing.py "$NEW/$k.sc"
    python3 configurator/check_spatial_mesh.py "$NEW/$k.sc" "$NEW/$k-mesh.json" --intervals 8
done
```

The STEP checker needs `cadquery-ocp`; its output is independent of the
generated report's claimed stock thickness. This record does not cover
Windows, macOS, a user's own assembly, continuous loaded contact, fatigue
life, machining simulation or a physical prototype.
