#!/usr/bin/env python3
"""Coverage of user-visible field help in the packaged dialog manifest."""
import json
from pathlib import Path

MANIFEST = Path(__file__).parent / "package" / "plugin.json"
HIDDEN_TRANSPORT = {
    "attachment_binding",
    "attachment_revision",
    "axis_binding",
    "capture_only",
    "show_3d_preview",
}
RESULT_KEYS = {
    "geometry_result",
    "reference_result",
    "rack_result",
    "stroke_result",
    "axis_result",
    "strength_status",
}


def output_or_internal(key, prop):
    if key in HIDDEN_TRANSPORT or key in RESULT_KEYS or key.endswith("_result"):
        return True
    if prop.get("x-solidcraft-visible-when") == {"any": []}:
        return True
    return False


def resolve(prop, defs):
    if "$ref" not in prop:
        return prop
    key = prop["$ref"].removeprefix("#/$defs/")
    return {**defs[key], **{k: v for k, v in prop.items() if k != "$ref"}}


def editable_inputs(entry, defs):
    props = entry.get("input_schema", {}).get("properties", {})
    launcher = entry["name"].startswith("new-")
    for key, prop in props.items():
        if key == "build_mode" and not launcher:
            continue
        if not output_or_internal(key, prop):
            yield key, prop


def check():
    manifest = json.loads(MANIFEST.read_text())
    size = len(MANIFEST.read_bytes())
    if size > 65536:
        raise SystemExit(f"plugin.json exceeds 64 KiB: {size} bytes")
    defs = manifest.get("$defs", {})
    failures = []
    checked = 0
    for entry in manifest["runtime"]["entries"]:
        name = entry["name"]
        for key, unresolved in editable_inputs(entry, defs):
            prop = resolve(unresolved, defs)
            checked += 1
            text = prop.get("description", "")
            if not isinstance(text, str) or len(text.strip()) < 24:
                failures.append(f"{name}.{key}: missing or too short")
            elif text.strip() == str(prop.get("title", "")).strip():
                failures.append(f"{name}.{key}: description repeats only the title")
        picks = entry.get("input_schema", {}).get("properties", {}).get("attachment_picks")
        if picks is not None:
            picks = resolve(picks, defs)
            when = picks.get("x-solidcraft-visible-when")
            if when != {"field": "build_mode", "eq": "attached"}:
                failures.append(f"{name}.attachment_picks: guide is available outside attached mode")
            elif len(picks.get("description", "")) < 24:
                failures.append(f"{name}.attachment_picks: missing attached-mode guide")
    launchers = {"new-cylindrical", "new-bevel", "new-worm", "new-planetary", "new-cycloidal", "new-rack"}
    for entry in manifest["runtime"]["entries"]:
        if entry["name"] in launchers and entry.get("dialog_hook") is not True:
            failures.append(f"{entry['name']}: launcher does not enable dialog hook")
    if failures:
        raise SystemExit("Field-help coverage failed:\n" + "\n".join(failures))
    print(f"field help coverage: {checked} editable inputs across {len(manifest['runtime']['entries'])} entries")


if __name__ == "__main__":
    check()
