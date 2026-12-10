# Real manufactured references for sectional bevel families

This file intentionally contains links and provenance notes only. Do not vendor third-party images into the public repository documentation. Local audit copies and the visual report are in `artifacts/real-gear-audit/`.

## Tangential / skew bevel

- I. Tsuji, K. Kawasaki, H. Gunbara, “Producing Large-Sized, Skew Bevel Gear Pinion Using Multi-Axis Control and Multi-Tasking Machine Tool”: <https://ik.imagekit.io/agmamedia/gt/issues/0313x/skew_bevel_gear_pinion.pdf>
  - Fig. 2: schematic of the skew tooth line (illustration).
  - Fig. 8: photograph of swarf cutting of the pinion member.
  - Fig. 10: experimental tooth-contact-pattern photographs.
  - Table 1: 18/116, normal module 10.6764 mm, β=15°, face width 203.2 mm, shaft angle 90°.
  - Boundary: not a GearLab 20/40 m_e=3 instance; no comparable physical wheel photo; not evidence of GearLab TCA.

## Circular spiral bevel

- KHK SBS catalog PDF: <https://khkgears.net/pdf/sbs.pdf>
- KHK bevel gear series page: <https://khkgears.net/new/bevel_gears.html>
  - Catalog specification: Gleason teeth, pressure angle 20°, helix angle 35°.
  - Relevant rows only: SBS3-4020R — 40T R, pitch D 120 mm, outside D 121.48 mm; SBS3-2040L — 20T L, pitch D 60 mm, outside D 66.07 mm.
  - Boundary: series image is not proven to be the exact SKUs; do not generalize any generic “spiral bevel” advertising image to the circular-arc method.

## Hypoid bevel

- Graessner Hypoid Bevel Gear page: <https://www.graessnerusa.com/products/bevelgear/hypoid-bevel-gear.html>
  - `/images/bevelgear/hypoid-hrh.png`: catalog image, caption “High-transmission hypoid gear set with typical shaft offset.”
  - `/images/bevelgear/hypoid-1cent.png`: miniature gearset image.
  - `/images/bevelgear/dynagear-hypoid-set.png`: DynaGear cutaway/series image.
  - Table entry 22055H10701: 3:1, 35 N·m nominal, 53 N·m max, 6000 rpm, axial offset 9 mm.
- Datasheet linked from that page: <http://dl4.tracepartsonline.net/documents/M22055H10701.PDF>
  - Exact drawing `M22055H10701`, `Radpaar D55 i=3,00`, `x=9`.
  - Boundary: series images are not promised to depict this exact SKU; ratio 3:1 differs from the GearLab 20/40 audit model.

Audit notes and local visual evidence: `artifacts/real-gear-audit/REPORT.md`.
