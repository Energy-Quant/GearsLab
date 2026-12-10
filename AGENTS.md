# GearLab: SolidCraft compatibility rules

- At the start of an iteration, at least once per working day during extended development, and immediately before package acceptance, compare the [latest stable SolidCraft release](https://github.com/tangency-labs/solidcraft/releases/latest) with `solidcraft --version` and `solidcraft-cli --version`. Use `gh api repos/tangency-labs/solidcraft/releases/latest --jq .tag_name` for scripts. Do not treat `main`, a prerelease or an old acceptance report as current stable. If upstream is unavailable, record the date of the last check; do not call the installed version the latest.
- When a new tag appears, read the changes since the last verified version: plugin API/WIT, commands, forms, geometry kernel, joints, document format and player protocol. Test against **that tag**. Use a separate matching host and CLI instead of changing a user's working installation. Change `spike/wit/plugin.wit`, `vendor/solidcraft-control` or `min_host_version` only when justified.
- On the new stable version, check **the exact distributable ZIP** with an isolated HOME, XDG directories and plugins directory. From the repository root, with `ZIP` set to its absolute path:

  ```sh
  solidcraft-cli plugin check "$ZIP" --json
  python3 configurator/check_build_modes.py "$ZIP"
  python3 configurator/check_attached_families.py "$ZIP"
  ```

  Require `ok: true` with no problems and successful construction, save, reopen and motion for supported families. `plugin check` does not execute WASM. If the kernel changes, also compare preview and Apply with `check_layout.py`. If forms or the player change, verify the affected GUI flow before claiming compatibility.
- Record the date, upstream tag, actual host and CLI versions, plugin version, archive SHA-256, checks and limitations. State failures and skipped checks explicitly. Do not transfer a result between hosts or confuse verification with publication.
- Follow [CONTRIBUTING.md](CONTRIBUTING.md) for branch, pull-request, documentation and tagging rules.
