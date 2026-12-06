"""Build and check an uninstalled ZIP: python3 configurator/package_local.py [OUTPUT_DIR]."""

import argparse
import filecmp
import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import zipfile


ROOT = Path(__file__).resolve().parent
PACKAGE = ROOT / "package"
TARGET = "wasm32-unknown-unknown"


def build(output):
    manifest = json.loads((PACKAGE / "plugin.json").read_bytes())
    crate = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]
    if (manifest["id"], manifest["version"]) != (crate["name"], crate["version"]):
        raise SystemExit("Cargo and plugin identity/version differ")
    target_dir = ROOT / "target"
    subprocess.run(["cargo", "build", "--locked", "--release", "--target", TARGET,
                    "--target-dir", target_dir, "--manifest-path", ROOT / "Cargo.toml"], check=True)
    wasm = target_dir / TARGET / "release" / (crate["name"].replace("-", "_") + ".wasm")
    output.mkdir(parents=True, exist_ok=True)
    final = output / f"{crate['name']}-{crate['version']}.zip"
    with tempfile.TemporaryDirectory(dir=output, prefix=".gearlab-") as tmp:
        stage = Path(tmp)
        component = stage / manifest["runtime"]["module"]
        subprocess.run(["wasm-tools", "component", "new", wasm, "-o", component], check=True)
        files = {"plugin.json": PACKAGE / "plugin.json", component.name: component}
        files.update((p.relative_to(PACKAGE).as_posix(), p) for p in (PACKAGE / "icons").glob("*.svg"))
        candidate = stage / final.name
        with zipfile.ZipFile(candidate, "w") as archive:
            for name, path in sorted(files.items()):
                info = zipfile.ZipInfo(name)  # Fixed date/mode: identical inputs give identical ZIPs.
                info.create_system = 3
                info.external_attr = 0o100644 << 16
                archive.writestr(info, path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
        env = {**os.environ, "HOME": str(stage), **{
            f"XDG_{key}_HOME": str(stage / key.lower()) for key in ("DATA", "CACHE", "CONFIG", "STATE")
        }, "XDG_RUNTIME_DIR": str(stage)}
        checked = subprocess.run(["solidcraft-cli", "--plugins-dir", stage / "plugins",
                                  "plugin", "check", candidate, "--json"], env=env,
                                 stdout=subprocess.PIPE)
        report = json.loads(checked.stdout)
        if checked.returncode or not report["ok"] or report["problems"]:
            raise SystemExit(f"SolidCraft package check failed: {report.get('problems', report)}")
        try:
            os.link(candidate, final)  # Atomic no-replace, even for competing builds.
        except FileExistsError:
            if not filecmp.cmp(candidate, final, shallow=False):
                raise SystemExit(f"Refusing to replace different ZIP: {final}; choose another OUTPUT_DIR")
    print(final)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output_dir", nargs="?", type=Path, default=ROOT.parent / "artifacts")
    build(parser.parse_args().output_dir.resolve())
