#!/usr/bin/env python3
"""Supply GearLab with this machine's locale through an approved SolidCraft plugin.run."""

import argparse
import ctypes
import json
import os
from pathlib import Path
import re
import subprocess
import sys


def platform_locale():
    if sys.platform == "win32":
        tag = ctypes.create_unicode_buffer(85)  # Windows LOCALE_NAME_MAX_LENGTH.
        if ctypes.windll.kernel32.GetUserDefaultLocaleName(tag, len(tag)):
            return tag.value
    elif sys.platform == "darwin":
        reply = subprocess.run(
            ["/usr/bin/defaults", "read", "-g", "AppleLanguages"],
            capture_output=True, text=True, timeout=5,
        )
        if reply.returncode == 0:
            first = re.match(r'\s*\(\s*"?([A-Za-z0-9_-]+)', reply.stdout)
            if first:
                return first.group(1)
    return ""


def system_locale():
    raw = next((os.environ[key] for key in ("LC_ALL", "LC_MESSAGES", "LANG")
                if os.environ.get(key, "").strip()), None)
    if raw is None:
        raw = platform_locale()
    tag = re.split(r"[.@]", raw.strip(), maxsplit=1)[0].replace("_", "-").lower()
    if len(tag) <= 63 and re.fullmatch(r"[a-z]+(?:-[a-z0-9]{1,8})*", tag, re.ASCII):
        return tag
    return "und"


def sync(plugin, approval, plugins_dir=None):
    command = ["solidcraft-cli", "--keep-plugin-approvals"]
    if plugins_dir is not None:
        command += ["--plugins-dir", str(plugins_dir)]
    payload = {
        "path": str(plugin.resolve(strict=True)),
        "approval": approval,
        "entry": "gearlab-settings",
        "params": {"system_locale": system_locale()},
    }
    reply = subprocess.run(command + ["exec", "plugin.run", json.dumps(payload)],
                           check=True, stdout=subprocess.PIPE, text=True, timeout=60)
    return json.loads(reply.stdout)["result"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("plugin", type=Path, help="already installed GearLab plugin directory")
    parser.add_argument("--approval", required=True, help="reviewed plugin approval hash")
    parser.add_argument("--plugins-dir", type=Path, help="SolidCraft CLI plugins directory override")
    parser.add_argument("--start", nargs=argparse.REMAINDER, metavar="SOLIDCRAFT_ARG",
                        help="sync, then start SolidCraft with these arguments")
    args = parser.parse_args()
    try:
        print(json.dumps(sync(args.plugin, args.approval, args.plugins_dir), ensure_ascii=True),
              flush=True)
        if args.start is not None:
            os.execvp("solidcraft", ["solidcraft", *args.start])
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"GearLab locale sync failed: {error}\n")


if __name__ == "__main__":
    main()
