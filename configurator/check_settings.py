#!/usr/bin/env python3
"""Exercise the language setting and alias routing on an actual GearLab ZIP."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile

from check_epicyclic import install
from check_host import cli


HELPER = Path(__file__).with_name("sync_locale.py")
FAMILIES = (
    ("new-cylindrical", "spur", "en-spur"),
    ("new-bevel", "bevel-family", "en-bevel"),
    ("new-worm", "worm-family", "en-worm"),
    ("new-rack", "rack-pinion", "en-rack"),
    ("new-planetary", "planetary-draft", "en-central"),
    ("new-cycloidal", "cycloidal-draft", "en-central"),
)


def check(zip_path, scratch):
    plugins = scratch / "plugins"
    plugin, approval = install(zip_path, plugins)
    prefix = ("--plugins-dir", plugins, "--keep-plugin-approvals")
    base = {"path": str(plugin), "approval": approval}
    settings_file = Path(os.environ["SOLIDCRAFT_SETTINGS_DIR"]) / "plugin-user-data" / f"{plugin.name}.json"

    def run(entry, params=None, *, preview=False, design=None, reject=None):
        source = ("--in", design) if design else ()
        reply = cli(*prefix, "exec", *source, "plugin.run",
                    json.dumps({**base, "entry": entry, "params": params or {}, "preview": preview}),
                    reject=reject)
        return reply if reject else reply["result"]

    def settings(params=None, **options):
        return run("gearlab-settings", params, **options)

    def sync(expected, **locales):
        env = os.environ.copy()
        for key in ("LC_ALL", "LC_MESSAGES", "LANG"):
            env.pop(key, None)
        env.update(locales)
        output = subprocess.check_output(
            [sys.executable, HELPER, plugin, "--approval", approval, "--plugins-dir", plugins],
            env=env, text=True, timeout=60,
        )
        result = json.loads(output)
        assert result["system_locale"] == expected, result
        return result

    first = settings()
    assert first["language"] == "system" and first["effective_language"] == "en", first
    assert first["fallback"] == "no_system_locale" and not settings_file.exists(), first
    run("spur", {"pinion_teeth": 24, "wheel_teeth": 18}, reject="not less than the pinion")
    assert not settings_file.exists()

    for launcher, _, alias in FAMILIES:
        run(launcher, reject=f"{plugin.name}.{alias}")
    run("configure", reject=f"{plugin.name}.en-spur")
    assert not settings_file.exists()

    russian = sync("ru-ru", LC_ALL="ru_RU.UTF-8", LC_MESSAGES="en_US", LANG="de_DE")
    assert russian["language"] == "system" and russian["effective_language"] == "ru", russian
    assert russian["fallback"] is None
    raw = settings_file.read_bytes()
    assert json.loads(raw) == {"system_locale": "ru-ru"}
    for launcher, canonical, _ in FAMILIES:
        run(launcher, reject=f"{plugin.name}.{canonical}")
    run("spur", {"pinion_teeth": 24, "wheel_teeth": 18}, reject="не меньше числа зубьев шестерни")
    settings({"language": "en", "system_locale": "de-DE"}, preview=True)
    assert settings_file.read_bytes() == raw

    manual = settings({"language": "en"})
    assert manual["language"] == manual["effective_language"] == "en", manual
    manual = sync("ru-md", LC_MESSAGES="ru_MD.UTF-8", LANG="de_DE")
    assert manual["language"] == manual["effective_language"] == "en", manual
    manual = settings({"language": "ru", "system_locale": "ru_RU@legacy"})
    assert manual["language"] == manual["effective_language"] == "en", manual
    assert json.loads(settings_file.read_bytes()) == {"language": "en", "system_locale": "ru-ru"}

    # Every exec starts another CLI process. A saved design also gets its own fresh session.
    design = scratch / "settings-reopen.sc"
    cli(*prefix, "exec", "--save", design, "solid.cylinder", '{"radius":2,"height":3}')
    original = hashlib.sha256(design.read_bytes()).digest()
    raw = settings_file.read_bytes()
    reopened = settings({"help_topic": "overview"}, design=design)
    assert reopened["language"] == reopened["effective_language"] == "en", reopened
    assert settings_file.read_bytes() == raw
    assert hashlib.sha256(design.read_bytes()).digest() == original

    # Alias previews use the canonical geometry path and canonical result keys.
    cases = (
        ("spur", "en-spur", {"pinion_teeth": 18, "wheel_teeth": 19}, {}),
        ("planetary-draft", "en-central", {"face_width_mm": 7},
         {"ui_family": "planetary-draft", "disc_width_mm": 11}),
        ("cycloidal-draft", "en-central", {"face_width_mm": 11},
         {"ui_family": "cycloidal-draft", "disc_width_mm": 11}),
    )
    for canonical, alias, params, extra in cases:
        canonical_report = run(canonical, params, preview=True)
        alias_report = run(alias, {**params, **extra}, preview=True)
        assert alias_report == canonical_report, (canonical, alias_report, canonical_report)
    run("en-spur", {"pinion_teeth": 24, "wheel_teeth": 18}, reject="not less than the pinion")
    assert settings_file.read_bytes() == raw

    restored = settings({"language": "system"}, design=design)
    assert restored["language"] == "system" and restored["effective_language"] == "ru", restored
    fallback = sync("de-de", LANG="de_DE.UTF-8")
    assert fallback["language"] == "system" and fallback["effective_language"] == "en", fallback
    assert fallback["fallback"] == "unsupported_system_locale", fallback
    assert "de-de" in fallback["status"], fallback


def check_gui(archive, scratch):
    """Use a private headless Wayland display and SolidCraft control socket."""
    from check_motion_companion import manual_click, until
    from gearlab_motion import connect

    plugin, _ = install(archive, Path(os.environ["XDG_DATA_HOME"]) / "solidcraft" / "plugins")
    settings_file = Path(os.environ["SOLIDCRAFT_SETTINGS_DIR"]) / "plugin-user-data" / f"{plugin.name}.json"
    design = scratch / "gui.sc"
    cli("exec", "--save", design, "document.inspect")
    control = scratch / "control"
    control.mkdir(mode=0o700)
    env = {**os.environ, "SOLIDCRAFT_CONTROL_DIR": str(control), "WLR_BACKENDS": "headless",
           "WLR_LIBINPUT_NO_DEVICES": "1", "WLR_HEADLESS_OUTPUTS": "1"}
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "SOLIDCRAFT_CONTROL_TOKEN"):
        env.pop(key, None)
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    with (scratch / "gui.log").open("w") as log:
        process = subprocess.Popen(
            ["cage", "--", "solidcraft", "--new-instance", "--control", str(port), str(design)],
            env=env, stdout=log, stderr=subprocess.STDOUT,
        )
        try:
            api = connect(port, control, process)
            until(lambda: api.engine("document.list")["documents"],
                  lambda documents: any(d["path"] == str(design) for d in documents))

            def handles(key):
                name = f"plugin_dialog:{key}"
                return [h for h in api.call("ui.handles", {"prefix": name}) if h["name"] == name]

            def click(key):
                # Wrapped help can move the footer after the button first appears.
                last = None
                matches = 0

                def stable_position():
                    nonlocal last, matches
                    found = handles(key)
                    point = (found[0]["x"], found[0]["y"]) if len(found) == 1 else None
                    matches = matches + 1 if point == last else 1
                    last = point
                    return point if matches >= 4 else None

                manual_click(env, scratch, *until(stable_position))

            def open_form(entry, values=None):
                return api.call("ui.start", {"command": "plugin.edit", "params": {
                    "plugin": plugin.name, "entry": entry, "params": values or {},
                }})

            def cancel():
                click("cancel")
                until(lambda: handles("cancel"), lambda found: not found)

            revision = api.call("document.revision")
            open_form("gearlab-settings", {"language": "ru", "help_topic": "cylindrical"})
            # The pinned 0.60.1 host exposes handles for the read-only line until the
            # hook replaces its presentation with wrapped help under the topic.
            until(lambda: handles("field:help_topic"))
            until(lambda: handles("field:help_text"), lambda found: not found)
            assert not handles("field:system_locale")
            cancel()
            assert not settings_file.exists()

            open_form("gearlab-settings", {"language": "ru", "help_topic": "worm"})
            until(lambda: handles("field:help_topic"))
            until(lambda: handles("field:help_text"), lambda found: not found)
            click("run")
            until(settings_file.is_file)
            assert json.loads(settings_file.read_bytes()) == {"language": "ru"}
            until(lambda: handles("run"), lambda found: not found)

            open_form("gearlab-settings")
            until(lambda: handles("field:help_topic"))
            until(lambda: handles("field:help_text"), lambda found: not found)
            click("run")
            until(lambda: handles("run"), lambda found: not found)
            assert json.loads(settings_file.read_bytes()) == {"language": "ru"}
            assert api.call("document.revision") == revision
            api.lines.close()
            api.sock.close()
        finally:
            process.terminate()
            process.wait(timeout=10)


def isolate(scratch):
    scratch.mkdir(mode=0o700, exist_ok=True)
    os.environ.update(HOME=str(scratch), SOLIDCRAFT_SETTINGS_DIR=str(scratch / "settings"),
                      XDG_RUNTIME_DIR=str(scratch))
    for key in ("DATA", "CACHE", "CONFIG", "STATE"):
        os.environ[f"XDG_{key}_HOME"] = str(scratch / key.lower())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--gui", action="store_true",
                        help="also test desktop settings using Linux Cage and wayvnc")
    args = parser.parse_args()
    archive = args.archive.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="gearlab-settings-") as directory:
        scratch = Path(directory)
        isolate(scratch)
        check(archive, scratch)
        if args.gui:
            gui = scratch / "desktop"
            isolate(gui)
            check_gui(archive, gui)
    print("OK: isolated settings, locale sync, precedence, restart, routing and alias previews")
    if args.gui:
        print("OK: desktop settings hooks, Apply, reopen and Cancel")
