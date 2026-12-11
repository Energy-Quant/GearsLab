# GearLab language and help

Open **GearLab → Settings and help** to choose **System**, **Русский**, or
**English**. Select **Apply** to save the preference for your SolidCraft user
profile. The hint under Language reports the effective language and the reason
for an English fallback. The choice applies when GearLab opens a family form
and when it computes results and validation messages. Reopen an existing
family form to refresh its field labels after changing the language.

Choose a help topic in the same form to see steps, examples, and ways to
recover from invalid input. The first topic covers the two build modes.
Choosing topics and cancelling the dialog leave the saved preference and
the design untouched. In a family form, hover a field for its meaning and
units. When attaching, read the hint under the reference picker for the
selection source, progress, and next reference.

## Fit a cylindrical pair to selected shafts

Open **Cylindrical → Attach to model** and pick the pinion shaft followed by
the wheel shaft. The form starts in **By selected shafts (auto module)**.
It shows the perpendicular distance between the two shaft axes and uses that
distance to fit the target ratio within the specified tolerance. Choose a
module series to limit the search to that row. **Custom** uses the normal
module you enter. The result shows centre distance, normal module, tooth
counts, and actual ratio. Preview and Apply both recheck the selected
references and solve the same layout.

For example, with parallel shafts 50 mm apart, ISO first series, the ISO 53
profile, spur teeth, a target ratio of 1.94 and a tolerance of 0.1%, the fit
uses module 1 mm and 34/66 teeth for a ratio of 1.94118. At module 2 mm the
17/33 pair has pinion undercut with this unshifted profile. Choose **Centre
distance and ratio** or **Tooth counts** to keep a specific module. When
attaching in either manual layout, the picker shows the measured shaft
distance so you can compare it with the requested or calculated distance.

Use two distinct parallel references. If both references are round end
edges or sketch points, use the same axial station for both, or replace one
reference with a construction axis or cylindrical face. Use references in the
root or a uniquely placed first-level component connected to a fixed support.
GearLab leaves the selected parts in their existing positions.

Programmatic callers can pass `layout: "shafts"` to `spur` with
`build_mode: "attached"` and the snapshot from `capture-datums` (or
ordered form picks with the current document token). Pass `target_ratio`,
`ratio_tolerance_pct`, and `series` to control the fit. Use
`custom_module_mm` to pin a custom normal module. The measured axes provide
the centre distance. Calls that omit `layout` retain the tooth-count default.

## Choose axial seats

In **Attach to model**, pick the references in the order shown under
**Attachment references**. Pick two axes for a pair, or the common axis for
a central drive. For a rack, pick the pinion
shaft and then the travel guide. To seat a gear on a journal, pick the
cylindrical side in **Attachment references**, then pick a separate planar
shoulder, end face, or round rim from the same shaft in **Axial seats
(optional)**.

You can preselect seats before opening the GearLab family in **Attach to
model**. Select all shaft or guide references first, in the same order as
the form, then select the optional end faces, shoulders, or rims. Seats for
two shafts can follow in either order. The form keeps the reference snapshot
when you clear **Axial seats (optional)**. Preselection leaves joining off.
For programmatic use, capture the shaft references with `capture-datums`
and pass the seats separately in `seat_picks`.

A cylindrical, bevel or worm pair can take one seat per shaft. You can seat
either shaft by itself. A rack takes one pinion seat, and planetary and
cycloidal drives each take one seat on their common axis. GearLab uses the
shoulder or end to locate a supported contact face along the axis. The axes
still determine the mesh. If the seats disagree with the designed mesh, or
if a seat cannot be matched to one shaft and one contact face, the build
reports the problem. Clear the seat selection and pick the correct shoulder
or rim, or leave the seat empty. Axial seating by itself adds no bore or
machining fit. Specify any required bore using the family's existing controls
where offered.

## Join one member to a shaft blank

In the attached form, turn on **Join to selected body** and pick one face
in **Face of body to join**. Pick a face on the existing shaft blank that
also provides the relevant axis reference. The picker names the target and
shows its shaft role when it can identify one. Leave the other shaft in the
axis picker so GearLab has both alignment references.

- A cylindrical or bevel pair can join the pinion or the wheel.
- A complete worm pair can join the worm or the wheel.
- A rack drive can join the pinion. The rack remains separate.
- A planetary drive can join the sun. A cycloidal drive can join the input
  eccentric to the blank.

The blank must be one closed solid in the root or a unique editable
first-level occurrence. Choose an unambiguous shaft reference on that blank.
Existing joints or joint origins on its owner can prevent the join. The
generated member and the blank must share face area or overlap by volume,
and both must contribute material to one connected solid. A gap, contact at
an edge or point, or complete containment fails the build.

Manufacturing **Preview** checks inputs without changing the model or
displaying merged geometry. **Apply** checks actual contact and creates
the verified single solid, with other gear members left separate. The
manufacturing workflow creates no motion study. Switch joining off to
build the ordinary mounted assembly without re-picking the references.
The previously selected target remains inert while joining is off.

Programmatic callers use optional `seat_picks` and `join_target` arrays of
native selection references and the `join_selected` boolean, which defaults
to false. Pass the current `attachment_revision` with form picks. A join
requires exactly one face in `join_target` and an explicit true value for
`join_selected`. With explicit false in attached mode, you can omit the
target or leave the previous face selected. Omit the target when omitting
the flag.

## System language on SolidCraft 0.60.1

GearLab starts in System mode. This SolidCraft version has no OS locale API
for command plugins. System uses Russian for a supplied Russian locale and
English for a supplied English locale. It falls back to English when the locale
is unavailable or unsupported. A manual language choice takes precedence
over subsequent system locale updates.

The optional [locale helper](../configurator/sync_locale.py) requires Python 3
and `solidcraft-cli` on PATH. It calls `plugin.run` on your already installed
GearLab package with its reviewed approval hash. The helper uses the first
nonempty value of `LC_ALL`, `LC_MESSAGES`, and `LANG`. With those unset it uses
the preferred language on macOS and the user locale on Windows. The helper
refreshes only the locale in SolidCraft's per-user plugin storage.

```sh
python3 configurator/sync_locale.py /path/to/installed/gearlab-configurator \
  --approval APPROVAL_HASH
```

Append `--start` and any desktop arguments to use the helper as a SolidCraft
launcher. It syncs the locale before each launch.

```sh
python3 configurator/sync_locale.py /path/to/installed/gearlab-configurator \
  --approval APPROVAL_HASH --start /path/to/design.sc
```

For programmatic geometry work, use the canonical GearLab entry IDs and field
keys documented with each family. In particular, both central drive commands
take `face_width_mm`. The English desktop uses internal form entries to show
localized native field titles and routes Apply to the same builders.

## Isolated verification

`python3 configurator/check_settings.py /absolute/path/to/gearlab-configurator.zip`
runs the settings and form-routing checks with disposable SolidCraft settings,
plugin and XDG directories. It exercises the helper, starts fresh CLI sessions
with a saved design, checks locale precedence, and compares alias previews with
their canonical reports.

Add `--gui` on Linux with Cage and wayvnc to exercise settings Apply and
Cancel in a separate desktop process and check that the design revision
stays unchanged.

On Linux with Cage, wayvnc and Tesseract, run
`python3 configurator/check_seat_gui.py /absolute/path/to/gearlab-configurator.zip`
to check the two shaft picks, separate axial seat and explicit merge target
in a private desktop. The check previews at 50 mm and a target ratio of 1.94,
cancels, then verifies Apply with joining enabled and with joining switched
off in the same form after picking a target. Use `--evidence` to choose where
to write screenshots and host output.
