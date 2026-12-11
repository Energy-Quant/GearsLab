#!/usr/bin/env python3
"""Check help, native form parity and the generated manifest's package budget."""

import argparse
import json
from pathlib import Path
import re
import tomllib
import zipfile

from generate_manifest import (
    ALIASES, CENTRAL, HIDDEN, HOST_VERSION, MANIFEST, MAX_BYTES, MAX_ENTRIES,
    REF_PREFIX, VISIBILITY, generate,
)

PUBLIC = (
    "spur", "configure", "measure-axes", "configure-from-axes", "bind-axes", "bevel-family",
    "worm-family", "bevel-reference", "spatial-layout", "worm-reference", "bevel-draft",
    "worm-za-draft", "worm-za-pair", "bevel-octoid", "planetary-draft", "cycloidal-draft",
    "axis-tools", "rack-pinion", "new-cylindrical", "new-bevel", "new-worm", "new-planetary",
    "new-cycloidal", "new-rack", "capture-datums", "open-player",
)
TOPICS = (
    "overview", "cylindrical", "bevel", "worm", "planetary", "cycloidal", "rack", "axes",
    "playback", "bindings",
)
TRANSPORT = {
    "attachment_binding", "attachment_revision", "axis_binding",
    "capture_only", "system_locale", "ui_family",
}
ATTACHMENT_ADDITIONS = ("seat_picks", "join_selected", "join_target")
LABELS = {"title", "description", "x-solidcraft-section"}
ENABLED = "x-solidcraft-enabled-when"
CYRILLIC = re.compile(r"[А-Яа-яЁё]")


def check_equal(label, actual, expected):
    if actual != expected:
        raise AssertionError(f"{label}: expected {expected!r}, found {actual!r}")


def expand(schema, defs):
    """Match the host's schema refs: siblings override the shared definition."""
    if isinstance(schema, list):
        return [expand(item, defs) for item in schema]
    if not isinstance(schema, dict):
        return schema
    if "$ref" in schema:
        shared = expand(defs[schema["$ref"].removeprefix(REF_PREFIX)], defs)
        schema = {**shared, **{key: value for key, value in schema.items() if key != "$ref"}}
    return {key: expand(value, defs) for key, value in schema.items()}


def contract(node, *, localized_output=False):
    if isinstance(node, dict):
        result = {key: contract(value, localized_output=localized_output)
                  for key, value in node.items() if key not in LABELS}
        # Only computed placeholders translate. Editable input defaults are part of the API.
        if localized_output and node.get(ENABLED) == HIDDEN:
            result.pop("default", None)
        return result
    if isinstance(node, list):
        return [contract(value, localized_output=localized_output) for value in node]
    return node


def schemas(manifest):
    defs = manifest.get("$defs", {})
    return {entry["name"]: expand(entry["input_schema"], defs)
            for entry in manifest["runtime"]["entries"]}


def check_baseline(current, baseline):
    snapshot = json.loads(baseline.read_bytes())
    old = schemas(snapshot)
    if snapshot["version"] == "1.1.0":
        check_equal("baseline entry IDs", tuple(old), PUBLIC)
        # Account for the shaft-first inputs added in dev.3. All other v1.1.0
        # contracts still compare exactly, including their declared order.
        spur = old["spur"]["properties"]
        check_equal("v1.1.0 spur layouts", contract(spur["layout"])["oneOf"],
                    [{"const": "teeth"}, {"const": "center"}])
        spur["layout"]["oneOf"].append({
            "const": "shafts", "x-solidcraft-when": {"field": "build_mode", "eq": "attached"},
        })
        for key in ("target_ratio", "ratio_tolerance_pct"):
            check_equal(f"v1.1.0 spur.{key} visibility", spur[key][VISIBILITY],
                        {"field": "layout", "eq": "center"})
            spur[key][VISIBILITY] = {"field": "layout", "in": ["center", "shafts"]}
    else:
        check_equal("baseline version", snapshot["version"], "1.2.0-dev.3")
        check_equal("baseline entry IDs", tuple(old), (*PUBLIC, *ALIASES, "en-central", "gearlab-settings"))
    for name, previous in old.items():
        actual = contract(current[name])
        previous = contract(previous)
        props = actual.get("properties", {})
        if name in (*ALIASES, *ALIASES.values(), *CENTRAL, "en-central"):
            for key in ATTACHMENT_ADDITIONS:
                del props[key]
        check_equal(f"{name} public input contract", actual, previous)
        check_equal(f"{name} declared order", list(props), list(previous.get("properties", {})))


def check_aliases(entries, expanded, ribbon):
    for alias in (*ALIASES, "en-central"):
        entry = entries[alias]
        assert entry["effect"] == "edit" and entry["dialog_hook"] is True, alias
        assert entry["model_group"] is False and not entry.get("slots") and alias not in ribbon, alias
    for alias, canonical in ALIASES.items():
        english, russian = expanded[alias], expanded[canonical]
        check_equal(f"{alias} contract", contract(english, localized_output=True),
                    contract(russian, localized_output=True))
        check_equal(f"{alias} field order", list(english["properties"]), list(russian["properties"]))
    central = expanded["en-central"]
    assert central["additionalProperties"] is False
    check_equal("en-central field order mode", central["x-solidcraft-field-order"], "declared")
    fields = central["properties"]
    controller = fields["ui_family"]
    assert controller["type"] == "string" and controller.get(ENABLED) == HIDDEN
    check_equal("en-central family option values", controller["enum"], list(CENTRAL))
    assert VISIBILITY not in controller, "host strips a declaratively hidden controller"

    common = set.intersection(*(set(expanded[name]["properties"]) for name in CENTRAL))
    common.remove("face_width_mm")
    expected = {"ui_family"}
    for family in CENTRAL:
        family_fields = expanded[family]["properties"]
        in_family = {"field": "ui_family", "eq": family}
        order = []
        for key, prop in family_fields.items():
            dest = "disc_width_mm" if family == "cycloidal-draft" and key == "face_width_mm" else key
            order.append(dest)
            expected.add(dest)
            comparable = dict(fields[dest])
            if key not in common:
                if VISIBILITY in prop:
                    check_equal(f"{dest} family and field visibility", comparable.pop(VISIBILITY),
                                {"all": [in_family, prop[VISIBILITY]]})
                    comparable[VISIBILITY] = prop[VISIBILITY]
                else:
                    check_equal(f"{dest} family visibility", comparable.pop(VISIBILITY), in_family)
            check_equal(f"en-central.{dest} contract", contract(comparable, localized_output=True),
                        contract(prop, localized_output=True))
        check_equal(f"en-central {family} field order", [key for key in fields if key in order], order)
    check_equal("en-central complete property set", set(fields), expected)
    for name, maximum in (("face_width_mm", 160), ("disc_width_mm", 25)):
        check_equal(f"en-central.{name} width bounds",
                    (fields[name]["minimum"], fields[name]["maximum"]), (2, maximum))


def check_settings(entries, ribbon):
    entry = entries["gearlab-settings"]
    assert entry["effect"] == "edit" and entry["dialog_hook"] is True
    assert ribbon[-1] == "gearlab-settings"
    schema = entry["input_schema"]
    assert schema["x-solidcraft-preview"] is False and schema["additionalProperties"] is False
    assert not schema.get("required"), "the locale helper uses a locale-only call"
    props = schema["properties"]
    check_equal("settings fields", tuple(props), ("language", "help_topic", "help_text", "system_locale"))
    check_equal("language values", [option["const"] for option in props["language"]["oneOf"]],
                ["system", "ru", "en"])
    check_equal("language autonyms", [option["title"] for option in props["language"]["oneOf"]][1:],
                ["Русский", "English"])
    assert "default" not in props["language"], "initial preference default comes from the hook"
    check_equal("help topics", tuple(option["const"] for option in props["help_topic"]["oneOf"]), TOPICS)
    check_equal("initial help topic", props["help_topic"]["default"], "overview")
    assert props["help_text"][ENABLED] == HIDDEN
    locale = props["system_locale"]
    assert locale["type"] == "string" and locale["maxLength"] <= 64
    assert locale[ENABLED] == HIDDEN and VISIBILITY not in locale, "locale must survive CLI input validation"


def check_help(expanded):
    failures = []
    checked = 0
    for name, schema in expanded.items():
        if len(schema.get("description", "").strip()) < 24:
            failures.append(f"{name}: command hover is missing or too short")
        english = name.startswith("en-")
        for key, field in schema.get("properties", {}).items():
            if key in TRANSPORT or field.get(VISIBILITY) == HIDDEN:
                continue
            checked += 1
            caption = field.get("title", "").strip()
            tip = field.get("description", "").strip()
            if not caption or len(tip) < 24 or tip == caption:
                failures.append(f"{name}.{key}: missing caption or actionable hover")
            option_titles = [item.get("title", "") for item in field.get("oneOf", [])]
            if any(not text.strip() for text in option_titles):
                failures.append(f"{name}.{key}: untitled choice")
            if english and any(CYRILLIC.search(s) for s in (
                caption, tip, field.get("x-solidcraft-section", ""), *option_titles,
            )):
                failures.append(f"{name}.{key}: untranslated English label or help")
            if key == "attachment_picks" and field[VISIBILITY] != {"field": "build_mode", "eq": "attached"}:
                failures.append(f"{name}.{key}: picker shown outside attached mode")
    if failures:
        raise AssertionError("Field-help coverage failed:\n" + "\n".join(failures))
    return checked


def check_attachment_controls(expanded):
    pair = {"spur", "bevel-family", "worm-family", "en-spur", "en-bevel", "en-worm"}
    single = {"rack-pinion", "en-rack", *CENTRAL, "en-central"}
    for name, schema in expanded.items():
        props = schema.get("properties", {})
        keys = set(ATTACHMENT_ADDITIONS)
        if name not in pair | single:
            check_equal(f"{name} attachment controls", set(props) & keys, set())
            continue
        order = list(props)
        # Keep the shaft-fit ratio visible at the same scroll position in spur.
        anchor = "ratio_tolerance_pct" if name in {"spur", "en-spur"} else "attachment_picks"
        index = order.index(anchor)
        check_equal(f"{name} attachment field order", tuple(order[index + 1:index + 4]),
                    ATTACHMENT_ADDITIONS)
        assert not keys.intersection(schema.get("required", [])), name
        for key in keys:
            assert VISIBILITY not in props[key], (name, key, "explicit inputs must reach validation")
        for key, accepted, count in (
            ("seat_picks", ["face", "edge"], 2 if name in pair else 1),
            ("join_target", ["face"], 1),
        ):
            picker = props[key]
            check_equal(f"{name}.{key} type", picker["type"], "array")
            check_equal(f"{name}.{key} selection annotation", picker["x-solidcraft-selection"],
                        {"version": 1, "accept": accepted})
            check_equal(f"{name}.{key} counts", (picker.get("minItems", 0), picker["maxItems"]),
                        (0, count))
        switch = props["join_selected"]
        check_equal(f"{name} join control", switch["type"], "boolean")
        # Native checkboxes start unchecked. A schema default would erase the API
        # distinction between explicit false and an omitted flag with a target.
        assert "default" not in switch, (name, "host must preserve an omitted join flag")
        if not name.startswith("en-"):
            check_equal(f"{name} join title", switch["title"], "Объединить с выбранным телом")


def check(archive=None, baseline=None):
    raw = MANIFEST.read_bytes()
    check_equal("deterministic generation", raw, generate())
    if archive:
        with zipfile.ZipFile(archive) as package:
            check_equal("packaged manifest", package.read("plugin.json"), raw)
    manifest = json.loads(raw)
    assert len(raw) <= MAX_BYTES, f"SolidCraft manifest exceeds 128 KiB: {len(raw)} bytes"
    check_equal("minimum host version", manifest["min_host_version"], HOST_VERSION)
    crate = tomllib.loads(MANIFEST.parents[1].joinpath("Cargo.toml").read_text())["package"]
    check_equal("version", manifest["version"], crate["version"])
    runtime = manifest["runtime"]
    entries = {entry["name"]: entry for entry in runtime["entries"]}
    check_equal("host entry budget", len(runtime["entries"]), MAX_ENTRIES)
    check_equal("entry IDs", tuple(entries), (*PUBLIC, *ALIASES, "en-central", "gearlab-settings"))
    ribbon = [name for group in runtime["ribbon_groups"] for name in group["entries"]]
    for name in PUBLIC:
        if name.startswith("new-"):
            assert entries[name]["dialog_hook"] is True
    for name, entry in entries.items():
        for slot in entry.get("slots", []):
            assert CYRILLIC.search(slot["name"]) and " / " in slot["name"], (name, slot)
            assert 0 < len(slot["name"]) <= 80 and slot["name"].isprintable(), (name, slot)
    expanded = schemas(manifest)
    if baseline:
        check_baseline(expanded, baseline)
    check_aliases(entries, expanded, ribbon)
    check_settings(entries, ribbon)
    check_attachment_controls(expanded)
    checked = check_help(expanded)
    print(f"Field help: {checked} fields; schema parity and {len(entries)} entries, {len(raw)} bytes OK")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", type=Path, help="Also compare the manifest in this plugin ZIP.")
    parser.add_argument("--baseline", type=Path, help="Also compare the input contracts with a v1.1.0 or dev.3 manifest.")
    args = parser.parse_args()
    check(args.archive, args.baseline)
