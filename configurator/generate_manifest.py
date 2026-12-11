#!/usr/bin/env python3
"""Regenerate the compact package manifest from the bilingual schema catalog.

Edit schema/catalog.json for public commands and schema/settings.json for
settings. Localized annotations use [Russian, English]; literal strings are
shared. Only computed text placeholders may use a localized default.
"""

import argparse
import json
from pathlib import Path
import tomllib

ROOT = Path(__file__).resolve().parent
SCHEMA = ROOT / "schema"
MANIFEST = ROOT / "package" / "plugin.json"
HOST_VERSION = "0.60.1"
MAX_BYTES = 128 * 1024
MAX_ENTRIES = 32
REF_PREFIX = "#/$defs/"
HIDDEN = {"any": []}
VISIBILITY = "x-solidcraft-visible-when"

ALIASES = {
    "en-spur": "spur",
    "en-bevel": "bevel-family",
    "en-worm": "worm-family",
    "en-rack": "rack-pinion",
}
CENTRAL = ("planetary-draft", "cycloidal-draft")
FAMILY_FORMS = {*ALIASES.values(), *CENTRAL}
LOCALIZED_KEYS = {"title", "description", "name", "default", "x-solidcraft-section"}


def read_catalog(name):
    return json.loads((SCHEMA / f"{name}.json").read_bytes())


def localize(node, language):
    if isinstance(node, dict):
        return {
            key: translation(value, language)
            if key in LOCALIZED_KEYS and isinstance(value, list) and all(isinstance(s, str) for s in value)
            else localize(value, language)
            for key, value in node.items()
        }
    if isinstance(node, list):
        return [localize(item, language) for item in node]
    return node


def translation(pair, language):
    ru, en = pair
    if language == "both":
        return f"{ru} / {en}"
    return ru if language == "ru" else en


def command(source, language):
    entry = localize(source, language)
    if "slots" in source:
        entry["slots"] = localize(source["slots"], "both")
    return entry


def localized_refs(schema, prefix, definitions, shared):
    for prop in schema.get("properties", {}).values():
        if "$ref" in prop:
            name = prop["$ref"].removeprefix(REF_PREFIX)
            if shared[name] == definitions[name]:
                continue
            localized_name = prefix + name
            prop["$ref"] = REF_PREFIX + localized_name
            shared[localized_name] = definitions[name]


def alias(name, source):
    schema = localize(source["input_schema"], "en")
    schema["title"] = source["slots"][0]["name"][1]
    return {
        "name": name,
        "effect": source["effect"],
        "dialog_hook": source["dialog_hook"],
        "model_group": False,
        "input_schema": schema,
    }


def central_alias(entries):
    planetary, cycloidal = [
        localize(entries[name]["input_schema"], "en") for name in CENTRAL
    ]
    planetary_props, cycloidal_props = planetary["properties"], cycloidal["properties"]
    shared = {
        "build_mode", "attachment_binding", "attachment_revision",
        "attachment_picks", "seat_picks", "join_selected", "join_target", "reference_result",
    }
    props = {}
    for family, fields in zip(CENTRAL, (planetary_props, cycloidal_props), strict=True):
        for key, prop in fields.items():
            if key in shared:
                continue
            if family == "cycloidal-draft" and key == "face_width_mm":
                key = "disc_width_mm"
            in_family = {"field": "ui_family", "eq": family}
            props[key] = {
                **prop,
                VISIBILITY: {"all": [in_family, prop[VISIBILITY]]}
                if VISIBILITY in prop else in_family,
            }
    common = {key: prop for key, prop in planetary_props.items() if key in shared}
    common["attachment_picks"]["description"] = (
        "Pick the common sun and ring axis for a planetary drive, or the common "
        "input and output axis for a cycloidal drive."
    )
    entry = alias("en-central", entries["planetary-draft"])
    entry["input_schema"].update({
        "title": "Planetary and cycloidal",
        "description": "Set the drive geometry and check the ratio and clearances before building.",
        "properties": {
            # The dialog hook hides this controller. Host visibility rules also strip values
            # from command input, so it must stay declaratively visible.
            "ui_family": {
                "type": "string",
                "title": "Family",
                "enum": list(CENTRAL),
                "x-solidcraft-enabled-when": HIDDEN,
            },
            **common,
            **props,
        },
    })
    return entry


def compact_json(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode()


def compact_refs(entries, definitions):
    """Keep catalog definition names readable and use short IDs in the package."""
    ids = {name: f"f{index:x}" for index, name in enumerate(definitions)}
    for entry in entries:
        for prop in entry["input_schema"].get("properties", {}).values():
            if "$ref" in prop:
                prop["$ref"] = REF_PREFIX + ids[prop["$ref"].removeprefix(REF_PREFIX)]
    return {ids[name]: prop for name, prop in definitions.items()}


def generate():
    catalog = read_catalog("catalog")
    crate = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]
    manifest = localize(catalog, "ru")
    manifest["version"] = crate["version"]
    manifest["min_host_version"] = HOST_VERSION
    shared = manifest["$defs"]
    entries = {entry["name"]: entry for entry in catalog["runtime"]["entries"]}
    runtime = manifest["runtime"]
    runtime["entries"] = [
        command(source, "ru" if name in FAMILY_FORMS else "both")
        for name, source in entries.items()
    ]
    both_defs = localize(catalog["$defs"], "both")
    for entry in runtime["entries"]:
        if entry["name"] not in FAMILY_FORMS:
            localized_refs(entry["input_schema"], "shared_", both_defs, shared)
    aliases = [alias(name, entries[source]) for name, source in ALIASES.items()]
    aliases.append(central_alias(entries))
    runtime["entries"].extend(aliases)
    english_defs = localize(catalog["$defs"], "en")
    for entry in aliases:
        localized_refs(entry["input_schema"], "en_", english_defs, shared)
    referenced = {
        prop["$ref"].removeprefix(REF_PREFIX)
        for entry in runtime["entries"]
        for prop in entry["input_schema"].get("properties", {}).values()
        if "$ref" in prop
    }
    manifest["$defs"] = {name: prop for name, prop in shared.items() if name in referenced}

    settings = localize(read_catalog("settings"), "both")
    runtime["entries"].append(settings)
    runtime["ribbon_groups"][0]["entries"].append(settings["name"])
    manifest["$defs"] = compact_refs(runtime["entries"], manifest["$defs"])

    output = compact_json(manifest) + b"\n"
    if len(output) > MAX_BYTES or len(runtime["entries"]) > MAX_ENTRIES:
        raise SystemExit(f"SolidCraft limits exceeded: {len(output)} bytes and {len(runtime['entries'])} entries")
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Fail if the packaged manifest is stale.")
    args = parser.parse_args()
    output = generate()
    if args.check:
        if MANIFEST.read_bytes() != output:
            raise SystemExit("plugin.json is stale. Run python3 configurator/generate_manifest.py")
    else:
        MANIFEST.write_bytes(output)


if __name__ == "__main__":
    main()
