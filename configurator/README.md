# GearLab user guide

Install the plugin ZIP, not GitHub's automatically generated source archive. In **Settings → Plugins**, review the requested permissions and install it. The six gear families appear under **Model → GearLab**. **Model axes** is a measurement and placement tool, not a seventh family.

## Build or attach

- **Separate parts** (`Отдельные детали`, `parts`): start in an empty document. Set the parameters and enable **Preview** (`Предпросмотр`); **Apply** (`Применить`) creates editable components without shaft joints or a motion study.
- **Attach to model** (`Привязать к модели`, `attached`): activate the assembly root and ground the support first. Pick references in the order below. GearLab does not ground a floating support for you. Apply creates joints and motion links on supported configurations.
- Preview runs on a temporary design. Cancel leaves the original alone. If you edit the assembly between selection and application, choose the references again.

| Mechanism | References, in order |
| --- | --- |
| Cylindrical pair | Pinion axis, then wheel axis. Use parallel axes at the calculated centre distance. Pick coplanar circular end edges if the gears must share a face plane. |
| Bevel or hypoid | Pinion axis, then wheel axis. Bevel shafts intersect; hypoids use skew axes at the specified signed offset. |
| Worm pair | Worm axis, then wheel axis, at the designed spacing and shaft angle. A worm alone is not an attached drive. |
| Planetary or cycloidal | One central axis, not a planet pin or the eccentric axis. |
| Rack and pinion | Pinion axis, then rack guide. The guide follows local +X, one pitch radius from the pinion axis (local +Z). |

You can select construction axes before opening a family. If you select references in the second dialog instead, select the **whole** set; it replaces the preselection. Open **Assemble → Motion Study → GearLab motion** for a supported attached assembly.

## Example inputs

| Example | Inputs | What to inspect |
| --- | --- | --- |
| Spur | 24/49 teeth, module 2 mm, zero profile shift | Pitch diameters 48/98 mm; centre distance 73 mm. |
| Planetary | Sun 24, three 24-tooth planets, ring 72, fixed ring | One carrier revolution per four sun revolutions in the same direction. |
| Cycloidal | 12 stator lobes, 11-lobe disc, eccentric input | Output rotates in the opposite direction: −1/11 turn per input turn. |
| Hypoid | 20/40 teeth, outer module 3 mm; examples at +8 and −9 mm | Inspect the signed axis displacement as well as the ratio. |

For automation, call `spur`, `bevel-family`, `worm-family`, `rack-pinion`, `planetary-draft` or `cycloidal-draft`. The `new-*` commands open interactive forms. Pass `build_mode` explicitly: older calls without it can create legacy motion links rather than separate parts.

See the [illustrated walkthrough](../README.md#from-a-dialog-to-a-gear-pair), [geometry and validation](../docs/GEOMETRY.md), [manufactured references](REAL-GEAR-REFERENCES.md) and [detailed field notes in Russian](README.ru.md).
