# Cutie GNOME Shell Extension

Dynamic Island extension for GNOME Shell 50 (Wayland).

This extension owns only the GNOME Shell presentation surface. All Cutie state,
settings, persistence, timers, and system integrations run in the separate Cutie
Linux backend (`poni`) over the user session D-Bus (`com.oyenza.Cutie`).

## Install for development

```bash
cp -r gnome-extension/* ~/.local/share/gnome-shell/extensions/cutie@cutie.local/
gnome-extensions enable cutie@cutie.local
```

Note: on Wayland, GNOME Shell loads newly installed extensions after logging out
and back in, or inside a nested GNOME Shell development session.

## Packaging

Build a standalone extension ZIP (containing no Rust binaries):

```bash
gnome-extensions pack --force --out-dir=dist \
    --extra-source=dbusClient.js \
    --extra-source=islandActor.js \
    --extra-source=dbus \
    gnome-extension
```
