# GearLab player: Linux x86_64

The prebuilt binary requires Linux x86-64, glibc >= 2.39 and a working systemd user manager. For another glibc version, build from source with `cargo build --locked --release --manifest-path player/Cargo.toml`.

Verify the downloaded binary using the release's published verification instructions before executing it. Then run the downloaded binary explicitly:

```sh
./gearlab-player install
```

This copies that executable to `~/.local/bin/gearlab-player` and installs user units `gearlab-player.path` and `gearlab-player.service` under `${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user`. It creates the SolidCraft `plugin-user-data` directory if needed, reloads the user systemd manager, and enables and starts the path unit. A working systemd user manager is required. The watcher observes only `gearlab-configurator.json` in that directory. The SolidCraft base directory is `$SOLIDCRAFT_SETTINGS_DIR`, otherwise `${XDG_DATA_HOME:-$HOME/.local/share}/solidcraft`. Environment paths must be absolute. Resolved binary and watched paths must contain only ASCII letters, digits, `/`, `.`, `_`, and `-`; in particular spaces, `%`, `$`, and quotes are rejected.

If local control is disabled, enable the official SolidCraft local control yourself in **Настройки → ИИ (AI) → Agents through MCP → Let AI agents connect**. The installer does not change SolidCraft settings. Installation refuses symlinks or existing files whose contents differ; identical files are accepted. To replace a previous version, first inspect and remove the old files as described below, then install the verified new binary. If systemctl fails, files may remain; fix the issue and rerun the same installer.

The service records the resolved SolidCraft settings and control paths at installation, including explicit `SOLIDCRAFT_SETTINGS_DIR` and `SOLIDCRAFT_CONTROL_DIR`; reinstall if they change. It does not create or alter the control directory or its credentials. The final `ui.start` request has no atomic guarantee against a concurrent change in the SolidCraft UI. If the helper is unavailable, use **Сборка → Исследование движения → GearLab motion → ▶**.

## Uninstall

First inspect the following paths and confirm they belong to this installation. Do not remove differing or unrelated files. The unit directory below uses the same `XDG_CONFIG_HOME` value used at installation; if it changed, substitute the original path.

```sh
systemctl --user disable --now gearlab-player.path
cat "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/gearlab-player.path"
cat "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/gearlab-player.service"
ls -l "$HOME/.local/bin/gearlab-player"
# After verifying ownership and contents:
rm -- "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/gearlab-player.path" "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/gearlab-player.service" "$HOME/.local/bin/gearlab-player"
systemctl --user daemon-reload
```

The plugin data directory and its contents are left in place.
