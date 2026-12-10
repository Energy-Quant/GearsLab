# Geometry and evidence

**A module is not a tooth profile.** For cylindrical gears and racks, choose an ISO 54, GOST 9563 or DIN 780-1 module series independently of the basic rack proportions. The implemented series collectively cover 0.5–20 mm; each series offers only its listed values. ISO 54 starts at 1 mm. Select **Custom** for a module outside the chosen list. Sub-millimetre extrapolations of a nominal ISO 53 or GOST 13755 profile are not standards claims. The 25° full-depth and 20° stub profiles are GearLab presets. The DIN table was checked against a reproduced reference, not an independent audit of the complete standard.

**Three different tooth traces.** Tangential bevel flanks are generated from a rolling, flat-sided crown. For a circular bevel the tooth trace is an arc on the developed pitch cone. For circular and hypoid pairs, the wheel is generated from a discrete sweep of the pinion/tool about the actual shaft axes. The signed hypoid offset enters this sweep before the wheel azimuth is calculated. A tooth sector is lofted through corresponding sections extended beyond the face ends, trimmed against the blank and patterned. This is a CAD construction, not a set of machine settings.

| Check | Establishes | Does not establish |
| --- | --- | --- |
| Save/reopen; inspect solids and poses | Closed bodies at tested positions for particular inputs | Validity at every input or a manufacturing tolerance |
| Nine positions through one tooth pitch (spatial development models, SolidCraft 0.59.0) | No interference at those positions; a further trial turn in each direction reaches overlap after taking up clearance | Continuous clearance, measured operating backlash or loaded contact |
| Comparison with manufactured examples | Family-level tooth direction, curvature and axis layout | Interchangeability; the hypoid reference even has a different ratio |
| STEP face tangents at selected pinion seams | Local changes of slope: 1.58° (tangential), 2.57° (circular), 2.62° (hypoid +8 mm) and 2.53° (hypoid −9 mm) | Worst-case flank error or a contact pattern |

Long radial lines in the spatial models can be closing segments of construction sketches. Hiding sketches on a display copy removes those lines, **not** the real flank seams. On the 0.59.0 and 0.60.0 test hosts, hiding sketches from inside the plugin did not persist after reopening the tested tangential pair. A separate circular-pinion spline prototype is not shipped. Profile deviation, flank smoothness and engagement must be checked before replacing the current geometry.

The preliminary Lewis/Hertz estimate is limited to the supported external spur case and the specified material limits. It is not an ISO 6336 rating. No family is certified for load, wear, efficiency or service life. See [manufactured references](../configurator/REAL-GEAR-REFERENCES.md) and the [detailed standards ledger (Russian)](../configurator/STANDARDS.md).
