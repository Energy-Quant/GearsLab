# GearLab for SolidCraft

Build a gear pair to fit two shaft centres, or generate a whole planetary, cycloidal or worm drive. GearLab creates editable SolidCraft components and features, not imported meshes. It can leave them as separate parts or attach a supported mechanism to existing geometry in an assembly.

**[Download GearLab 1.3.0 for SolidCraft](https://github.com/Energy-Quant/GearsLab/releases/download/v1.3.0/gearlab-configurator-1.3.0.zip)** · [Release notes and checksum](https://github.com/Energy-Quant/GearsLab/releases/tag/v1.3.0) · [User guide](configurator/README.md) · [Русский](README.ru.md)

![Hypoid pair built from the 1.1.0 ZIP on SolidCraft 0.60.0: copper pinion and blue wheel](docs/images/gearlab-110-hypoid.png)

*Built with GearLab 1.1.0: a 20/40 hypoid pair at +8 mm shaft offset. This is a view of the saved solids; the colours and hidden construction sketches are display settings.*

## Fit gears to shafts you already have

1. Install the **plugin ZIP**, not the source archive, in **Settings → Plugins**. Open your assembly at its root with the supports grounded. Choose **Model → GearLab → Cylindrical → Attach to model**.
2. Pick the pinion journal first and the wheel journal second. **By selected shafts (auto module)** uses the measured spacing. For parallel axes 50 mm apart, a target ratio of 1.94 with 0.1% tolerance and the first ISO series gives **34/66 teeth, module 1 mm**. In manual mode, an impossible combination explains why it fails; correct it without picking the shafts again.
3. To locate a gear along its shaft, pick a **shoulder, end face or circular rim** as an optional axial seat. You can also preselect both journals and then the seat before opening GearLab. Clearing the seat does not clear the shafts.
4. Leave **Join to selected body** off for a moving assembly. Turn it on and pick a face on a shaft blank to make an integral shaft gear instead. In that mode Preview checks the inputs; Apply checks actual contact and creates one closed solid. It does not create a motion study.

**Also in 1.3.0:** English/Russian forms, field help and recovery messages; material behind the roots of both bevel members; and a corrected root transition on high-offset hypoid wheels. **Rebuild old pairs** to get the new geometry. Choose the language in **GearLab → Settings and help**: System uses a supplied locale, or English if it is unavailable. See [all changes since 1.1.0](docs/RELEASE-1.3.md) and the [selection and language guide](docs/INTERFACE.md).

## From a dialog to a gear pair

1. Install the plugin ZIP under **Settings → Plugins**. In a new, empty design, choose **Model → GearLab → Cylindrical**.
2. Select **Separate parts** and run the first dialog. For a spur pair, try **24 and 49 teeth, module 2 mm**, with zero profile shift. The pitch diameters are 48 and 98 mm, and the shaft centres are **73 mm** apart.
3. Preview the result, then choose **Apply**. You get two components, `Pinion` and `Wheel`. To drive a pair from existing shafts, choose **Attach to model** instead; separate parts have no shaft joints.

Here is the workflow on a different example: a **24/48 herringbone pair** with a 20° helix and a 10 mm face width. These are actual SolidCraft window captures from GearLab 0.15.0 on SolidCraft 0.53.0 (Russian UI), not screenshots of 1.1.0.

![The parameter form and highlighted herringbone preview](docs/images/gearlab-window-preview.png)
![The same pair after Apply, save and reopen; Pinion and Wheel are visible in the browser](docs/images/gearlab-window-built.png)

## What you can build

![Four native assemblies: spur gears, planetary drive, cycloidal drive and globoid worm pair](docs/images/gearlab-drive-families.png)

| Family | Geometry and motion |
| --- | --- |
| Cylindrical | External involute spur, helical and herringbone pairs, with an option for a central relief groove. Start with tooth counts or a target ratio and centre distance. |
| Rack and pinion | A finite straight rack with rotary-to-linear motion and a calculated usable stroke. |
| Bevel and hypoid | Straight octoid or spherical-involute bevels, tangential and circular-arc bevels, and hypoids with signed shaft offset. |
| Worm | Cylindrical ZA, ZN, ZI, ZK and ZC forms, or a Hindley-type globoid worm. Generate a worm alone or a worm and its mating wheel. |
| Planetary | A fixed internal ring, sun input, planets and carrier output. Spur, helical and herringbone variants. |
| Cycloidal | An eccentric, single disc and output, with individual stator pins or a one-piece stator. |

![Tangential bevel, circular-arc bevel and positive-offset hypoid: complete pairs above and pinion tooth details below](docs/images/gearlab-spatial-pairs.png)

The tangential pair has a straight but inclined tooth trace. The circular bevel has curved teeth and intersecting axes. The hypoid teeth are also curved, but the axes **do not intersect**: the wheel is generated on the offset axes, not translated after construction. See the [gallery notes](docs/GALLERY.md) for image provenance and display settings.

## Engineering limits

Module series and basic rack profiles are separate choices. The 25° full-depth and 20° stub options are project profiles, not standards. A closed solid and a correct motion ratio are not proof of continuous contact, load capacity or manufacturability. The [engineering notes](docs/GEOMETRY.md) distinguish measured results from visual comparisons and unverified behaviour.

For a supported attached assembly, open **Assemble → Motion Study → GearLab motion** in SolidCraft. The optional Linux motion-study helper is packaged and versioned separately.

## Build from source

With Rust (including the `wasm32-unknown-unknown` target), Python 3.11+, `wasm-tools` and `solidcraft-cli` on `PATH`, run from the repository root:

```sh
python3 configurator/package_local.py "$PWD/artifacts/local"
```

At tag `v1.3.0` this builds `artifacts/local/gearlab-configurator-1.3.0.zip` without installing it. See the [compatibility rules](AGENTS.md), [contribution guide](CONTRIBUTING.md) and [Apache 2.0 license](LICENSE).
