# GearLab user guide

Install the [GearLab 1.3.0 plugin ZIP](https://github.com/Energy-Quant/GearsLab/releases/download/v1.3.0/gearlab-configurator-1.3.0.zip), not GitHub's automatically generated source archive. In **Settings → Plugins**, review the requested permissions and install it. The six gear families appear under **Model → GearLab**. **Model axes** is a measurement and placement tool, not a seventh family. Upgrading does not rewrite saved solids; rebuild an older bevel or hypoid pair for the new rim stock and wheel root.

Open **Model → GearLab → Settings and help** to choose the interface language or browse help topics with examples and remedies. See [GearLab language and help](../docs/INTERFACE.md) for the System language and the optional locale helper.

## Build or attach

- **Separate parts** (`Отдельные детали`, `parts`): start in an empty document. Set the parameters and enable **Preview** (`Предпросмотр`); **Apply** (`Применить`) creates editable components without shaft joints or a motion study.
- **Attach to model** (`Привязать к модели`, `attached`): activate the assembly root and ground the support first. Pick references in the order below. GearLab does not ground a floating support for you. Apply creates joints and motion links on supported configurations.
- **Join to selected body** is optional in **Attach to model**. Pick one face on the intended shaft blank. Manufacturing **Preview** checks the inputs without creating or displaying a merged solid. **Apply** checks contact and creates one verified manufacturing solid, with the other gear members separate and no motion study. Switch joining off to apply the ordinary mounted assembly using the same references.
- In the ordinary build modes, **Preview** shows the geometry in a temporary design. Cancel leaves the original alone. If you edit the assembly between selection and application, choose the references again.

| Mechanism | Axis references, in order | Separate axial seats |
| --- | --- | --- |
| Cylindrical pair | Pinion axis, then wheel axis. Use parallel axes at the calculated centre distance. | Up to one per shaft. |
| Bevel or hypoid | Pinion axis, then wheel axis. Bevel shafts intersect. Hypoids use skew axes at the specified signed offset. | Up to one per shaft on a supported member. |
| Worm pair | Worm axis, then wheel axis, at the designed spacing and shaft angle. A worm alone is not an attached drive. | Up to one per shaft on a supported member. |
| Planetary or cycloidal | One central axis. | One optional seat on the central shaft. |
| Rack and pinion | Pinion axis, then rack guide. The guide follows local +X, one pitch radius from the pinion axis (local +Z). | One optional pinion seat. |

Before opening a family, you can preselect origin or construction axes, cylindrical faces, circular cylinder end edges, or sketch points. An axis or cylindrical face sets a shaft line. A circular end edge or sketch point also fixes the position along the line. A sketch point uses the normal to its sketch plane as the axis direction.

For a journal, pick the cylindrical sidewall in **Attachment references**. Use **Axial seats (optional)** for the shaft's separate planar shoulder, end face, or round rim. Keep both axis references for a pair even if you seat just one shaft. An axial seat locates the member along the shaft. Bore settings are separate.

To pick in the family dialog, select the **whole** set in order. Any nonempty selection there replaces the preselection. The hint under the picker shows the source, count and next reference. Open **Assemble → Motion Study → GearLab motion** for a supported attached assembly.

## Example inputs

| Example | Inputs | What to inspect |
| --- | --- | --- |
| Spur | 24/49 teeth, module 2 mm, zero profile shift | Pitch diameters 48/98 mm; centre distance 73 mm. |
| Planetary | Sun 24, three 24-tooth planets, ring 72, fixed ring | One carrier revolution per four sun revolutions in the same direction. |
| Cycloidal | 12 stator lobes, 11-lobe disc, eccentric input | Output rotates in the opposite direction: −1/11 turn per input turn. |
| Hypoid | 20/40 teeth, outer module 3 mm; examples at +8 and −9 mm | Inspect the signed axis displacement as well as the ratio. |
| High-offset hypoid | 24/96 teeth, 90° shafts, +22 mm offset, outer module 2 mm, 30 mm face, +25° trace, 95 mm trace radius, 20° pressure angle and 0.15 mm backlash | Gives a 4:1 pair. The offset is measured between the axes, not along either shaft. See the [wheel-root measurements](../docs/ACCEPTANCE-1.2-dev5.md). |

For automation, call `spur`, `bevel-family`, `worm-family`, `rack-pinion`, `planetary-draft` or `cycloidal-draft`. The `new-*` commands open interactive forms. Pass `build_mode` explicitly: older calls without it can create legacy motion links rather than separate parts.

See the [illustrated walkthrough](../README.md#from-a-dialog-to-a-gear-pair), [geometry and validation](../docs/GEOMETRY.md), [manufactured references](REAL-GEAR-REFERENCES.md) and [detailed field notes in Russian](README.ru.md).
