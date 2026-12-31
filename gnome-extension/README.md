# Cutie GNOME Shell Extension

Dynamic Island for GNOME Shell 50+

## Installation

### Development Installation

1. Build and start the Cutie backend:
```bash
cd Island
cargo build --release
target/release/poni &
```

2. Install the extension:
```bash
# Copy to extensions directory
mkdir -p ~/.local/share/gnome-shell/extensions/cutie@oyenza.com
cp -r gnome-extension/* ~/.local/share/gnome-shell/extensions/cutie@oyenza.com/

# Restart GNOME Shell (X11: Alt+F2, type 'r', Enter)
# Wayland: Log out and log back in

# Or use nested session for testing:
dbus-run-session -- gnome-shell --nested --wayland
```

3. Enable the extension:
```bash
gnome-extensions enable cutie@oyenza.com
```

## Features

- **Phase 3**: Basic collapsed/expanded island
- Hover to expand (500ms delay)
- Auto-collapse on mouse leave (300ms delay)
- D-Bus communication with backend
- Real-time state updates

## Development

### Testing

```bash
# Check extension logs
journalctl -f -o cat /usr/bin/gnome-shell

# Or in nested session
# Logs appear in the terminal

# Test D-Bus connection
busctl --user call com.oyenza.Cutie /com/oyenza/Cutie com.oyenza.Cutie1 GetState
```

### Debugging

```bash
# Check extension status
gnome-extensions info cutie@oyenza.com

# View errors
gnome-extensions show cutie@oyenza.com
```

## Requirements

- GNOME Shell 50+
- Cutie backend running (target/release/poni)
- Wayland session (recommended)

## Architecture

```
GNOME Extension (GJS/St)
         ↓
    D-Bus Session Bus
         ↓
Cutie Backend (Rust)
```

The extension is a thin UI layer. All feature logic lives in the Rust backend.

## Next Phases

- Phase 4: Real content (clock, media, focus, tasks)
- Phase 5: Platform services (MPRIS, audio, power)
- Phase 6: Polish (themes, animations, preferences)
- Phase 7: Packaging

## License

MIT (matches main repository)
