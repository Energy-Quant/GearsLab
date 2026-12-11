# Hypoid sketch overlays and tooth profiles

## Long triangular lines

The long lines in the +8 mm assembly come from the radial edges that close the
sector sketches used by the loft. On the released dev.3 design, hiding the 28
sector sketches with SolidCraft's Browser removed the lines at the same camera.
The saved feature history and serialized B-rep had identical SHA-256 hashes
before and after the visibility change.

In SolidCraft 0.60.2, the guest transaction adopts Browser group visibility via
`hidden_folders`. It drops changes to `hidden_sketches` and `shown_sketches` at
the same boundary. The viewport also omits loft sections from its list of
automatically consumed sketches. The earlier individual-sketch command could
succeed in the guest and leave the sketches visible after Apply. See the tagged
[transaction adoption](https://github.com/tangency-labs/solidcraft/blob/v0.60.2/crates/engine/src/lib.rs#L6745)
and [sketch consumption](https://github.com/tangency-labs/solidcraft/blob/v0.60.2/crates/engine/src/view.rs#L1946).

GearLab now groups its tooth sections, blank meridian and root backing meridian
under **Tooth sections and blank** for each member. It hides the eye on each exact
occurrence's group. To inspect the sections, expand the member's Sketches folder
and show the group. The sketches remain editable feature inputs. The package's
`runtime.commands` must include `browser.group` and `browser.visibility`. These
operate on the open design and require no additional command group grants.
For joined stock, GearLab hides both groups in the same transaction as the
join, including the group of the member consumed by the Boolean.

## Recover a previously saved hypoid

In SolidCraft's Browser, expand the Pinion and Wheel Sketches folders and hide
the sketches named **Pinion tooth sector section NN** and **Wheel tooth sector
section NN** under their respective members. Save the design. You can also use
the CLI to create a recovered copy.

```sh
python3 configurator/check_hypoid_artifacts.py recover original.sc recovered.sc
```

The command follows the stored loft, trim and (where present) backing references.
It validates the sketches against their components, hides the matching IDs with the native Browser
command and saves a new file. It checks visibility after reopen and verifies
that history, B-rep and placements match the source. It refuses to overwrite an
existing destination. Recovery only changes visibility: it does not remove the
root ledge or add material to an older wheel. Rebuild the pair for those changes.

## Tooth close-up

The long parallel lines across the flank are B-rep edges between strips of a
loft built through indexed polygon profiles. Turning off edges for inspection
removes the line overlay. STEP export and reimport retain the strip boundaries.

For the dev.3 reference pair at +8 mm and −9 mm (20/40 teeth, 3 mm outer module,
20 mm face width, 90° shaft angle), the sampled regions around one tooth contained
25–31 exact trim edges at the toe and heel. The maximum difference between the
matched native and STEP edge vertices was below 0.000001 mm. Independently
slicing an exported mesh at a 0.02 mm tessellation tolerance, 4 mm inside each
end, reproduced the wheel's short root transition. The radial edges of the
source sketches had already been excluded from both measurements.

The dev.4 implementation continued the wheel's root radially below the cutter
sweep and, where the second-deepest flank sample left a sharp corner, trimmed
only that single point toward the groove. That localized patch is historical;
current hypoid wheels do not move a flank sample after sectorization.

For a nonzero hypoid offset, GearLab now resolves the lowest radius at which
the rounded hob actually sweeps each transverse station. It samples additional
radii through that nose band down to the resolved bottom and uses the sampled
bottom as the gap floor. The upper root band keeps the original radial levels.
Circular traces and the zero-offset limit keep the original evenly spaced root
continuation. This is separate from backing thickness below the root; the
sampled flank strips remain part of the design.

## Verification

The focused visibility check installs the ZIP in an isolated profile, tests
Preview and Apply at both signed offsets, reopens the native files, and checks
the persisted Browser groups and closure geometry. It also checks a
same-named user sketch in an existing design during Preview and in an attached
Apply, plus a seated +8 mm join into an existing shaft after save and reopen.

```sh
python3 configurator/check_hypoid_artifacts.py check /path/to/gearlab-configurator.zip
```

The sectional end and phase probes are separate from visibility. They check
the trimmed tooth bounds, the signed wheel transform, actual B-rep interference
and clearance through one tooth pitch. The resulting models are sectional
drafts. These checks cover geometric consistency and sampled motion only.

On December 11, 2026, the latest stable SolidCraft tag and the installed
desktop and CLI were all `0.60.2`. The isolated dev.4 ZIP with the visibility
and root relief changes had SHA-256
`9f98005c557be466fdc4acb166968e06181a7a5db46eee449bd0a29798936827`.
Desktop +8 mm Preview, Apply and fresh-process reopen passed under Cage
GLES2 with SolidCraft's eframe runner. At both signs, the CLI Preview and
Apply models matched in history, B-rep and placements. The relieved pairs
passed both end-trim checks and had zero exact intersections at nine
positions from 0° through 18° of pinion rotation. Sampled minimum clearance
ranged from 0.0350 to 0.0435 mm at +8 mm and 0.0390 to 0.0437 mm at −9 mm.
Taking up the play on either flank reached solid contact at both offsets.
This run used the reference stock web to isolate the overlay and root-relief
changes from rim backing work.

The seated +8 mm join used an isolated dev.4 ZIP with SHA-256
`ff99ab542ee9b24e7b3d653e00ce8a8f51c049542d38a0ad67613fe99f6ebca4`.
The pinion was consumed into the selected shaft stock. A fresh CLI process
reopened the closed joined body, both hidden groups and the visible user
sketch with the same name as a generated section.
