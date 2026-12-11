# GearLab: model references, guidance and language

Implementation plan, not a release or an acceptance report. Baseline: published
GearLab `v1.1.0` (`3539e7d`). Target for this iteration: SolidCraft desktop and
CLI `0.60.1`, checked against upstream stable on 2026-12-10.

## 1. Make the attachment sequence observable

Keep one definition of the effective selection for the dialog and the builder.
Preselection supplies a snapshot. A nonempty selection in the family form
replaces the **whole** snapshot; it never appends to it. Preserve order and
distinguish a shaft line from a reference that also fixes an axial station.

| Family | First reference | Second reference |
| --- | --- | --- |
| Cylindrical | Pinion shaft | Parallel wheel shaft |
| Bevel / hypoid | Pinion shaft | Wheel shaft at the designed angle and offset |
| Worm pair | Worm shaft | Wheel shaft |
| Rack and pinion | Pinion shaft | Rack travel guide |
| Planetary | Common sun/ring axis | None |
| Cycloidal | Common input/output axis | None |

While picking, show the source, the count, the role of the next pick, and how
to replace a mistake. A full count is **not** proof that the mechanism fits.
Before creating components, validate the opaque document token, reference
identity, active root, support ownership/grounding, and geometric registration.
Never ground or reposition the user's supports to make a selection fit.

## 2. Put help where the decision happens

Use a short hover explanation for a field's effect and units. Use an inline
hint for the next action or the reason a particular input fails. Reserve the
longer, explicitly opened help form for sequences, worked examples and
recovery. Cover the six families, build modes, axes tool and motion playback.
Help, preview and cancellation must not create parts or save a preference.

## 3. Separate interface language from model data

Offer System (default), Russian and English in GearLab settings. Save the
choice per user, never in a design. In System mode use a locale supplied on the
end user's machine; an explicit language must always win. Stock 0.60.1 does
not expose the OS locale to a command guest. Provide an optional startup helper
using the normal plugin API, and identify the English fallback when the helper
has not supplied a locale. Do not infer language from a drawing or bake the
build machine's language into the ZIP.

SolidCraft's command dialog hook cannot replace native field titles or hover
descriptions. Generate native localized family schemas from maintained sources.
Keep public command IDs, option values, units, CAD object names, and saved
reports stable. The 0.60.1 host limit is 128 KiB and 32 entries; test the
expanded schemas as well as the packaged manifest. Keep shared menu labels
understandable in either language where the host does not switch them.

## 4. Acceptance gates

| Gate | Evidence required before calling it done |
| --- | --- |
| References | Empty, partial, duplicate, ambiguous, wrong-order/geometry, and stale input are recoverable. Negative cases leave the design unchanged. A valid manual replacement works. |
| Placement | All six supported families attach on a nontrivial fixture. Save, reopen, and drive the native mechanism; inspect geometry/poses, not just a successful API return. |
| Language | In isolated profiles, start without a stored preference, supply a Russian OS locale, override with English, reopen another document, then return to System. Test an unsupported locale and the no-helper fallback. |
| Forms and help | Compare input constraints, choices and selection annotations between native language forms. Exercise settings, representative hovers and picking in a real desktop window; distinguish GUI evidence from schema tests. |
| Distribution | Recheck stable host/CLI, build one candidate ZIP, record its SHA-256, run package validation, build-mode, family attachment and preview/apply checks on that same file. Report failures and skipped checks explicitly. |

This iteration does not include installing into the user's profile, changing
the SolidCraft installation, moving a tag, or publishing a release.
