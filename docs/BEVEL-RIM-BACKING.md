# Material under the bevel tooth root

The controlled dimension is the continuous thickness of the *blank* under a
tooth space, measured into the material towards the free back of the rim. It is
not tooth thickness at the pitch diameter, chordal root thickness, face width,
or the thickness of the centre web. Check pinion and wheel separately; the
thinner heel or toe must not disappear in an average across the face.

## Design basis

- [ISO 10300-3:2023, scope](https://www.iso.org/standard/79403.html)
  assumes a rim thickness under the root of at least `3.5 * m_mn`, including
  hypoid designs. This is an applicability limit for the tooth-root stress
  calculation; it does not prove resistance to rim fracture, web or hub
  failure. GearLab adopts it as a geometrical floor, not as a strength rating.
- [ISO/TR 10300-30:2024](https://www.iso.org/standard/84146.html) gives worked
  rating examples (A: spiral without offset; B-D: hypoid). Its geometry inputs
  are based on ISO 23509. Do not substitute a cylindrical thin-rim factor.
- The GearLab minimum is `max(3 mm, 3.5 * m_mn)`. Use the mean *normal* module,
  `m_mn = (d_m / z) * cos(beta_m)`, not the outer transverse module of the form.
  For a zero-offset straight gear `beta_m = 0`. For the hypoid draft, where a
  single trace setting is not a pair of true member-specific spiral angles,
  use the larger of the actual two model mean transverse modules as an upper
  bound, explicitly identified as such. This gives a conservative blank size
  within this model; it is not an ISO hypoid macrogeometry calculation.
- Worked cross-check: [ISO/TR 23509-2:2026](https://www.iso.org/standard/90149.html),
  Annex A, Table A.1, has a zero-offset 14/39 pair at 90 degrees,
  wheel outer pitch diameter 176.893 mm, face width 25.4 mm, and mean spiral
  angle 35 degrees. From these inputs, `d_m2 = 176.893 - 25.4 * sin(atan(39/14))
  = 152.9867 mm`, `m_mn = 3.2133 mm`, and the GearLab minimum is **11.2466 mm**.
  The last number is our derived design threshold, not a measured example rim.

## Reproduced fault

On the reopened `1.2.0-dev.3` +8 mm hypoid fixture (20/40, outer module 3 mm,
face width 20 mm, SolidCraft 0.60.2), a native wheel tooth-space edge at the
heel has local axial coordinate 33.367229 mm; the planar back is at 33.484304 mm.
Along the inward normal of the mean-of-revolution reference at the heel
(`dr,dz = -0.449240,+0.893411` per mm), the remaining span is only **0.13104 mm**.
To disambiguate the end surface, a second ray 0.005 mm inboard was classified
by the native solid kernel: inside at 0.13104 mm, outside at 0.13604 mm. This
is a local witness of failure, not a claimed minimum over all teeth. Hiding
section sketches does not change it. For this fixture the conservative module
bound is 2.572765 mm and the corresponding target is 9.004677 mm.

Thickening must add material below the working roots, not modify tooth
profiles, backlash, signed offset or the generating sweep. Inability to satisfy
the minimum without interference is a build failure, not a reason to weaken
the rule. A correct result needs an independent check on the reopened solid;
input parameters, volume growth and display shading alone are not sufficient.

## What dev.4 builds and checks

For both members, GearLab joins a revolved piece of stock to the back of the
patterned blank. It matches the original planar interface, checks that the
result is one closed shell with the expected added volume, and uses the new
external plane as the rear seat. A conservative comparison of the stock and
trim envelopes checks that the added material clears the other member as it
turns. If the construction cannot provide the minimum, it rejects the build
instead of narrowing the tooth or trimming the working flank. Any core radius
reported in that error is an available blank dimension, not a measured root
thickness.

For an independent check, `configurator/check_bevel_backing.py MODEL.sc`
reopens a saved pair, exports its B-rep to STEP, intersects root-normal rays
with each solid and checks material at the limiting sampled ray with the
native SolidCraft kernel. It needs the `OCP` module from `cadquery-ocp`.
The fixed +8 mm regression is `configurator/check_hypoid_heel_witness.py`.
See the [dev.4 acceptance record](ACCEPTANCE-1.2-dev4.md) for the exact
archive and the limits of those measurements.
