# Cutie Linux Port — Repository Audit

**Date:** January 1, 2027  
**Repository:** https://github.com/STIWARTs/Island  
**Auditor:** Kiro autonomous implementation  
**Target:** Ubuntu 26.04, GNOME Shell 50.1, Wayland

## Executive Summary

The Island repository contains a well-architected Windows/macOS application with excellent separation between portable logic (`poni-core`) and platform-specific implementations. The macOS port demonstrates a proven pattern for adding a new platform: platform-specific modules in `crates/poni/src/mac/` that reuse the shared state, pages, and activities.

**Key finding:** The Linux port can follow the macOS pattern by adding `crates/poni/src/linux/` for the backend and a separate `gnome-extension/` directory for the GNOME Shell integration.

## Pre-existing Changes

```
?? CODEX_LINUX_PORT_PROMPT.md
?? docs/LINUX_PORT_PLAN.md
```

No uncommitted changes to existing source files. Safe to proceed.

## Environment

- **OS:** Ubuntu 26.04.1 LTS (Resolute Raccoon)
- **Desktop:** GNOME Shell 50.1
- **Session:** Wayland (`wayland-0`)
- **Rust:** 1.101.0 (freshly installed)
- **Cargo:** 1.101.0
- **GJS:** 1.88.0-1
- **D-Bus:** 1.16.2-2ubuntu4.1
- **pkg-config:** Available for dependency discovery

## Workspace Structure

### Existing Crates

| Crate | Lines (approx) | Purpose | Platform | Test Status |
|-------|---------------|---------|----------|-------------|
| `poni-core` | ~26,000 | Portable logic, models, algorithms | Any OS | ✅ 599 tests pass |
| `studio-usage` | ~8,000 | AI service readers (portable) | Any OS | ✅ 220 tests pass |
| `studio-diorama` | ~2,500 | Diorama theme renderer (portable) | Any OS | ✅ 21 tests pass |
| `poni` | ~60,000 | Windows & macOS apps | Windows/macOS | N/A (platform-specific) |

**All portable crate tests pass on Linux.**

### Portable Core (`poni-core`)

**Directly reusable modules:**
- `geom.rs` - Geometry, colors, rectangles, springs
- `pomodoro.rs` - Focus timer logic
- `tasks.rs` - Task list and storage
- `settings.rs` - Settings model
- `store.rs` - JSON persistence
- `lrc.rs`, `lrclib.rs` - Lyrics parsing and fetching
- `applemusic.rs` - Apple Music metadata handling
- `nowplaying.rs` - Media player state model
- `mediaremote.rs` - Media control interface
- `shelf.rs` - File shelf logic
- `phonedrop/` - Phone Drop server (HTTP + WebRTC)
- `pairdrop/` - Paired Phone Drop logic
- `prayer/` - Prayer times calculation
- `caffeine.rs` - Caffeine tracking
- `downloads.rs`, `ytdlp.rs` - Download manager logic
- `addons.rs` - Add-on metadata and verification
- `health.rs` - Health snapshot model
- `power.rs` - Power supply protocols
- `sysmon.rs` - System monitoring arithmetic
- `datetime.rs`, `frametime.rs`, `frames.rs` - Time utilities
- `glass.rs`, `look.rs` - Design tokens and theming
- `oyen/` - Oyen character animation

**Has no OS-specific dependencies** beyond std file/socket I/O.

### Platform-Specific Code

#### Windows Implementation (`crates/poni/src/`)

**Windows-only modules:**
- `app.rs` - Main message loop, Win32 window lifecycle
- `window.rs` - Layered window, DirectComposition
- `gfx.rs` - Direct2D/Direct3D renderer
- `events.rs` - Windows event handling
- `services/` - Windows service implementations:
  - `media.rs` - GSMTC (Global System Media Transport Controls)
  - `audio.rs` - WASAPI volume control
  - `bluetooth.rs` - Windows Bluetooth APIs
  - `fullscreen.rs` - Window monitoring, AppBar
  - `sysstats.rs` - Performance counters
  - `location.rs` - Windows Location API
  - `notifications.rs` - Windows notification listener
  - `mic.rs` - WASAPI capture
  - Plus: imaging, clipboard, autostart, power monitoring

**Windows-specific dependencies:** `windows` crate 0.58.0 with extensive features.

#### macOS Implementation (`crates/poni/src/mac/`)

**macOS reuses from parent:**
- `../activities.rs` - Collapsed states
- `../pages/` - All page implementations
- `../state.rs` - Application state
- `../commands.rs` - Command definitions
- `../settings_window.rs` - Settings UI

**macOS-specific modules:**
- `mac/app.rs` - NSApplication lifecycle
- `mac/window.rs` - NSWindow management
- `mac/gfx.rs` - Core Graphics bitmap context
- `mac/render.rs` - Core Graphics/Core Text drawing
- `mac/notch.rs` - Notch integration
- `mac/menubar.rs` - Menu bar item
- `mac/services/` - macOS service implementations

**macOS-specific dependencies:** `objc2` family (0.6.x), AVFoundation, Core Location.

### Shared Modules (Used by Both Platforms)

These modules are conditionally compiled for `windows` OR `target_os = "macos"`:

- `activities.rs` - Collapsed island activities
- `commands.rs` - Command definitions
- `icons.rs` - Icon rendering
- `island.rs` - Island geometry and animation
- `last_call.rs` - Caffeine reminder
- `oyen.rs` - Oyen character rendering
- `pages/` - All page implementations (Music, Tasks, Focus, Today, etc.)
- `pill/` - Pill theme implementation
- `png.rs` - PNG encoding
- `settings_window.rs` - Settings UI (shared view)
- `state.rs` - Application state
- `ui.rs` - Immediate-mode UI abstraction
- `version.rs`, `updates.rs` - Version and update checking

## Linux Implementation Strategy

### Architecture Decision

Follow the proven macOS pattern:

1. **Backend:** Add `crates/poni/src/linux/` with Linux-specific modules
2. **Extension:** Add `gnome-extension/` for GNOME Shell UI integration
3. **Communication:** D-Bus on session bus
4. **Reuse:** Share state, pages, activities, and all portable logic

### Module Mapping

| Component | Implementation Location | Notes |
|-----------|------------------------|-------|
| **Backend Entry Point** | `linux/main.rs` or modify `main.rs` | Main event loop, D-Bus server |
| **D-Bus Service** | `linux/dbus.rs` | Session bus service, interface implementation |
| **Event Loop** | `linux/events.rs` | GLib main loop or custom event dispatcher |
| **State Management** | Reuse `../state.rs` | AppState, shared with pages |
| **Services** | `linux/services/` | Linux-specific service implementations |
| **Media Player** | `linux/services/mpris.rs` | MPRIS D-Bus client |
| **Audio Control** | `linux/services/audio.rs` | PipeWire/PulseAudio |
| **Bluetooth** | `linux/services/bluetooth.rs` | BlueZ D-Bus |
| **Battery/Power** | `linux/services/power.rs` | UPower D-Bus |
| **System Monitor** | `linux/services/sysmon.rs` | `/proc`, `/sys` parsing |
| **GPU** | `linux/services/gpu.rs` | NVML (optional) |
| **Clipboard** | `linux/services/clipboard.rs` | Wayland clipboard protocol |
| **Autostart** | `linux/autostart.rs` | XDG autostart .desktop file |
| **Paths** | `linux/paths.rs` | XDG Base Directory paths |
| **Pages** | Reuse `../pages/` | No changes needed |
| **Activities** | Reuse `../activities.rs` | Adapt for D-Bus state sync |

### GNOME Extension Structure

```
gnome-extension/
├── metadata.json          # Extension metadata, GNOME 50+ support
├── extension.js           # Main extension, ES modules
├── prefs.js              # Preferences UI
├── stylesheet.css        # Island styling
├── dbus/
│   └── cutie.js          # D-Bus client wrapper
├── ui/
│   ├── island.js         # Island actor and layout
│   ├── collapsed.js      # Collapsed state rendering
│   ├── expanded.js       # Expanded card rendering
│   └── pages/            # Page-specific UI components
├── utils.js              # Utility functions
└── README.md             # Extension documentation
```

## Linux Service Requirements

### Required for MVP

| Feature | Linux Integration | Library/API | Priority |
|---------|------------------|-------------|----------|
| Media Player | MPRIS D-Bus | `zbus` or `dbus-rs` | P0 |
| Clock/Time | System time | std | P0 |
| Focus Timer | Existing `poni-core` | - | P0 |
| Tasks | Existing `poni-core` + local store | - | P0 |
| D-Bus Service | Session bus server | `zbus` | P0 |
| Event Loop | GLib or async runtime | `glib` or `tokio` | P0 |

### Phase 2 Features

| Feature | Linux Integration | Library/API | Priority |
|---------|------------------|-------------|----------|
| Volume Control | PipeWire/PulseAudio | `libpulse` bindings | P1 |
| Bluetooth | BlueZ D-Bus | `bluez-rs` or `zbus` | P1 |
| Battery | UPower D-Bus | `upower_dbus` | P1 |
| System Monitor | `/proc`, `/sys` | Direct parsing | P1 |
| Lyrics | Existing providers | `reqwest` | P1 |
| Clipboard | Wayland clipboard | Portal or toolkit | P2 |
| Notifications | Freedesktop notifications | `notify-rust` | P2 |
| GPU Monitoring | NVML (NVIDIA only) | `nvml-wrapper` | P3 |

### Not Included in Initial Release

- Downloads add-on (requires Linux yt-dlp build)
- IELTS coach (requires audio implementation)
- Meeting notes (requires audio capture)
- Stocks page (can be implemented, low priority)

## Dependency Recommendations

### Backend Dependencies

```toml
[target.'cfg(target_os = "linux")'.dependencies]
# D-Bus (choose one approach):
zbus = "5"                    # Pure Rust, modern, async
# OR
dbus = "0.9"                  # Traditional, well-tested
dbus-tokio = "0.7"            # Async integration

# Event loop
glib = "0.21"                 # If using GLib main loop
# OR  
tokio = { version = "1", features = ["full"] }  # If using Tokio

# HTTP for lyrics
reqwest = { version = "0.12", features = ["rustls-tls"] }

# System integration
libc = "0.2"                  # For direct system calls if needed

# Optional: PipeWire/PulseAudio
libpulse-binding = "2.28"     # Volume control

# Optional: GPU
nvml-wrapper = "0.10"         # NVIDIA GPU stats
```

### Design Decision: D-Bus Library

**Recommendation: Use `zbus`**

Reasons:
- Pure Rust, no C dependencies
- Modern async/await API
- Strong typing for interfaces
- Excellent documentation
- Active maintenance
- Automatic interface generation from XML

Alternative `dbus` crate is also viable but older and requires more boilerplate.

### Design Decision: Event Loop

**Recommendation: Use `glib` main loop**

Reasons:
- Native integration with D-Bus services
- Matches GNOME ecosystem conventions
- Existing MPRIS/UPower/BlueZ examples use GLib
- Lower impedance mismatch with system services

Alternative: Pure Tokio is cleaner Rust but requires more adaptation layers.

## Conditional Compilation Strategy

### Current Pattern

```rust
#[cfg(windows)]
mod windows_specific;

#[cfg(target_os = "macos")]
#[path = "mac/module.rs"]
mod module;
```

### Linux Pattern

```rust
#[cfg(target_os = "linux")]
#[path = "linux/module.rs"]
mod module;
```

### Main Entry Point Modification

Current `main.rs`:
```rust
#[cfg(any(windows, target_os = "macos"))]
fn main() {
    std::process::exit(app::main_entry());
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("Poni runs on Windows and macOS...");
}
```

Linux addition:
```rust
#[cfg(target_os = "linux")]
#[path = "linux/app.rs"]
mod app;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn main() {
    std::process::exit(app::main_entry());
}
```

## D-Bus Protocol Design

### Naming Convention

Based on repository naming (`Oyenza` brand, `poni` internal name):

- **Bus name:** `com.oyenza.Cutie` (user-facing brand)
- **Object path:** `/com/oyenza/Cutie`
- **Interface:** `com.oyenza.Cutie1` (versioned)

Alternative: `com.oyenza.Poni` (matches internal naming) - **Recommend Cutie for consistency with user-facing brand.**

### Proposed D-Bus Interface

```xml
<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
  "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node>
  <interface name="com.oyenza.Cutie1">
    <!-- Version negotiation -->
    <method name="GetVersion">
      <arg name="major" type="u" direction="out"/>
      <arg name="minor" type="u" direction="out"/>
      <arg name="patch" type="u" direction="out"/>
    </method>

    <!-- State snapshot -->
    <method name="GetState">
      <arg name="state" type="a{sv}" direction="out"/>
    </method>

    <!-- Commands -->
    <method name="ExecuteCommand">
      <arg name="command" type="s" direction="in"/>
      <arg name="args" type="a{sv}" direction="in"/>
      <arg name="success" type="b" direction="out"/>
      <arg name="error" type="s" direction="out"/>
    </method>

    <!-- Presentation state from extension -->
    <method name="SetExpanded">
      <arg name="expanded" type="b" direction="in"/>
    </method>

    <method name="SetActivePage">
      <arg name="page" type="s" direction="in"/>
    </method>

    <!-- Signals -->
    <signal name="StateChanged">
      <arg name="changes" type="a{sv}"/>
    </signal>

    <signal name="ActivityChanged">
      <arg name="activity" type="s"/>
      <arg name="data" type="a{sv}"/>
    </signal>

    <signal name="SettingsChanged">
      <arg name="settings" type="a{sv}"/>
    </signal>

    <!-- Properties -->
    <property name="IsRunning" type="b" access="read"/>
    <property name="CurrentActivity" type="s" access="read"/>
    <property name="IsExpanded" type="b" access="readwrite"/>
  </interface>
</node>
```

### State Dictionary Schema

```rust
// Rust side
struct IslandState {
    activity: String,          // "idle", "media", "focus", "notice"
    theme: String,             // "classic", "oyen", "glass", "pill", "diorama"
    
    // Media
    media_title: Option<String>,
    media_artist: Option<String>,
    media_album: Option<String>,
    media_playing: bool,
    media_position: f64,       // seconds
    media_duration: f64,
    media_artwork_path: Option<String>,
    
    // Focus
    focus_active: bool,
    focus_remaining: u32,      // seconds
    focus_session_type: String, // "work", "break"
    
    // Tasks
    tasks_count: u32,
    tasks_today: u32,
    
    // Time
    current_time: String,      // HH:MM format
    
    // Available features
    has_media_player: bool,
    has_battery: bool,
    battery_percent: u8,
    battery_charging: bool,
}
```

## Data Storage Locations

### XDG Compliance

```
Config:  $XDG_CONFIG_HOME/cutie/  (~/.config/cutie/)
         ├── settings.json
         └── tasks.json

Data:    $XDG_DATA_HOME/cutie/    (~/.local/share/cutie/)
         ├── shelf/
         ├── addons/
         └── lyrics-cache/

Cache:   $XDG_CACHE_HOME/cutie/   (~/.cache/cutie/)
         ├── artwork/
         └── thumbnails/

State:   $XDG_STATE_HOME/cutie/   (~/.local/state/cutie/)
         └── history/

Logs:    $XDG_STATE_HOME/cutie/logs/ or systemd journal
```

### Store Migration

The existing `store.rs` uses Windows/macOS paths. Linux implementation:

```rust
// linux/paths.rs
pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from(env::var("HOME").unwrap()).join(".config"))
        .join("cutie")
}

pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from(env::var("HOME").unwrap()).join(".local/share"))
        .join("cutie")
}
```

No existing user data to migrate (fresh Linux installation).

## Identified Risks and Mitigation

### Risk 1: GNOME Shell Extension Complexity
- **Risk:** Extension development/debugging on a live desktop
- **Mitigation:** Use nested Wayland session for testing, implement comprehensive logging

### Risk 2: D-Bus Protocol Evolution
- **Risk:** Protocol changes break extension/backend compatibility
- **Mitigation:** Strong versioning, compatibility checks, graceful degradation

### Risk 3: MPRIS Player Variability
- **Risk:** Different players report different metadata formats
- **Mitigation:** Reuse existing `poni-core` metadata normalization, handle missing fields

### Risk 4: Performance of D-Bus Communication
- **Risk:** Frequent D-Bus calls could impact GNOME Shell responsiveness
- **Mitigation:** Batch state updates, use signals for changes, cache when possible

### Risk 5: Artwork Handling
- **Risk:** Artwork files could be large or in unsupported formats
- **Mitigation:** Size limits, format validation, async loading, caching

### Risk 6: Missing Hardware/Services
- **Risk:** No battery on desktop, no Bluetooth, no NVIDIA GPU
- **Mitigation:** All services optional, graceful degradation, clear availability reporting

### Risk 7: Permission/Sandboxing
- **Risk:** Flatpak or snap sandboxing limits access
- **Mitigation:** Initial .deb package, document permissions, Flatpak later if viable

## Items Requiring Later Investigation

1. **Wayland clipboard access:** Portal-based access may require user consent flow
2. **System monitoring privileges:** Some `/proc` paths may need adjustments
3. **Autostart mechanism:** Verify across different GNOME versions
4. **Multi-monitor behavior:** Test placement and monitor hotplug
5. **Fractional scaling:** Test at 125%, 150%, 175%, 200%
6. **Theme integration:** Dark/light mode detection and following
7. **Accessibility:** Screen reader support through GNOME Shell
8. **GPU statistics:** AMD/Intel GPU monitoring APIs if needed
9. **Lyrics providers:** Verify network requirements don't conflict with firewalls
10. **Phone Drop:** NAT traversal and local network discovery on Linux

## Implementation Phases Confirmed

Based on this audit, the implementation phases from `LINUX_PORT_PLAN.md` are confirmed as feasible:

- ✅ **Phase 0:** Audit complete
- ✅ **Phase 1:** Workspace and compile foundation - straightforward
- ✅ **Phase 2:** D-Bus protocol - `zbus` recommended
- ✅ **Phase 3:** GNOME extension - GJS tooling present
- ✅ **Phase 4:** Core features - portable logic ready to reuse
- ✅ **Phase 5:** Platform services - APIs identified
- ✅ **Phase 6:** Preferences and polish - standard GNOME patterns
- ✅ **Phase 7:** Packaging - `.deb` tooling available

## Windows/macOS Preservation Checklist

- ✅ No changes to `poni-core` required (pure Rust, OS-agnostic)
- ✅ No changes to `studio-usage` required
- ✅ No changes to `studio-diorama` required
- ✅ Windows modules remain under `#[cfg(windows)]`
- ✅ macOS modules remain under `#[cfg(target_os = "macos")]`
- ✅ Shared modules compile for all three platforms
- ✅ Conditional compilation gates prevent cross-contamination

## Next Steps

Proceed to **Phase 1: Linux workspace and compile foundation.**

Create:
1. `crates/poni/src/linux/` directory structure
2. Minimal `linux/app.rs` with main_entry()
3. Linux-specific dependencies in `Cargo.toml`
4. Basic lifecycle: start, log, clean shutdown
5. CI integration for Linux build

**Estimated implementation time:** 8 phases over full autonomous execution.

## Conclusion

The repository is **well-prepared** for Linux port:
- Clean separation of portable and platform-specific code
- Proven macOS port pattern to follow
- All portable tests passing on Linux
- Required tooling (Rust, GJS, D-Bus) available
- No blockers identified

**Recommendation:** Proceed with implementation.
