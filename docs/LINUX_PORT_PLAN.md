# Cutie on Linux — Architecture, Porting & Release Plan

> **Status:** Engineering implementation specification  
> **Project:** Cutie (formerly Oyenza Studio / Oyen Poni)  
> **Repository:** https://github.com/STIWARTs/Island  
> **Initial target:** Ubuntu 26.04-era GNOME Shell 50.x on Wayland (the maintainer's current environment is GNOME 50.1)  
> **Distribution goal:** Cutie Linux backend/application through GitHub Releases; Cutie GNOME Shell integration through extensions.gnome.org after review  
> **Primary architectural decision:** Keep Cutie's existing Rust core and native application architecture. Add a Linux Rust backend and a separate, lightweight GNOME Shell extension. Communicate over the user's session D-Bus.

---

## 1. Executive decision

Cutie should gain Linux support without becoming a GNOME-only rewrite.

The Linux implementation will have two independently packaged components:

1. **Cutie Linux backend/application (Rust):** owns reusable Cutie state, feature logic, OS services, persistence, and the versioned D-Bus API.
2. **Cutie GNOME Shell extension (GJS):** owns the GNOME-specific island surface: placement in GNOME Shell, visibility, hover/input handling, shell integration, and presentation using GNOME Shell's supported UI toolkit.

The extension must not contain or bundle the Rust executable. The backend is installed separately through a Linux package (initially a `.deb`, with Flatpak/AppImage considered only after the first reliable release). The extension connects to the backend through the user's session D-Bus. Prefer D-Bus activation or a user service over spawning shell commands from the extension.

This is a **hybrid architecture**: a real Linux Rust implementation, plus a thin GNOME-specific integration layer. It is not a GNOME-only application and it is not a direct port of the Windows layered-window implementation.

### Why this is the selected design

- GNOME Shell owns its panel and shell chrome. An extension can place an actor in GNOME Shell's own UI hierarchy instead of trying to force an ordinary Wayland window into a privileged top-centre position.
- GNOME Shell extensions are written in GJS and use Shell's St/Clutter UI. The extension therefore needs a GNOME-native presentation layer; it cannot directly host Cutie's existing Rust `Canvas` renderer inside the Shell process.
- Rust remains the source of truth for Cutie's feature logic and data. It should not be duplicated in JavaScript.
- The backend can later be reused by another Linux frontend (for example KDE) without making the Rust core depend on GNOME.
- The extension remains small, reviewable, and suitable for GNOME Extensions distribution. The backend is delivered separately.

### Important platform reality

Wayland does not provide a portable application API for arbitrary global window positioning, stacking, click-through overlays, or privileged desktop chrome. GNOME Shell integration is the appropriate GNOME-specific solution for the island surface. Do not assume that a normal Rust window can always behave like a Windows topmost layered window.

---

## 2. Repository facts and compatibility constraints

Codex must verify the current checkout before editing. The public repository currently documents these important facts:

- The Cargo workspace contains `crates/poni-core`, `crates/studio-usage`, `crates/studio-diorama`, and `crates/poni`.
- `poni-core` contains portable models and logic, including geometry/colour, springs, lyrics parsing, Pomodoro, tasks, shelf, settings/store, phone-drop logic, add-ons, system arithmetic, and other feature logic.
- `crates/poni` is currently the Windows application and also contains the macOS implementation under `crates/poni/src/mac/`.
- The page/UI contract is immediate-mode: pages expose height/draw functions and draw through the project's `Ui`/`Canvas` abstractions.
- The Windows renderer/window host uses Win32, Direct2D/Direct3D and layered-window behaviour. The macOS host uses AppKit/Core Graphics/Core Text.
- The repository intentionally retains historical internal names such as `poni`, `poni-core`, `PONI_*`, existing app identifiers, data directories and upgrade identifiers for compatibility.

These are starting facts, not permission to assume the source has not changed. Re-read `ARCHITECTURE.md`, `AGENTS.md`, root `Cargo.toml`, crate manifests, `crates/poni/src/`, CI workflows, installer code, privacy documentation and existing platform abstractions in the actual working tree.

### Naming and migration rules

- The user-facing product remains **Cutie**.
- Do not rename `poni-core`, `poni`, existing Windows/macOS identifiers, settings keys, data formats, app IDs, environment variables, or legacy paths merely to make Linux naming look cleaner.
- Do not create a duplicate `cutie-core` crate if `poni-core` already fulfils that role.
- New Linux-specific code may use descriptive Linux names, but preserve existing cross-platform compatibility.
- Do not create a second GitHub repository as part of this task. Implement Linux support in the existing `STIWARTs/Island` repository unless the maintainer explicitly chooses a split later.
- A sensible initial layout might be `crates/poni/src/linux/` for Linux host/services and `gnome-extension/` for the extension, but Codex must inspect the existing module layout and choose the least disruptive structure. If a separate Rust binary crate is genuinely required, explain why before adding it.

---

## 3. Target platforms and explicit support boundaries

### Initial supported target

- Ubuntu with GNOME Shell 50.x.
- Wayland session is the primary target.
- x86_64 is the first release architecture unless the current build system makes another architecture straightforward.
- Use the GNOME Shell version actually reported by the target machine; GNOME 50.1 is a Shell 50 release, not a separate extension API version.

### Later targets

- Other GNOME distributions, after testing their GNOME Shell versions and dependencies.
- GNOME on X11 only if the implementation works correctly there; do not claim support without testing.
- KDE Plasma or other desktops only through a separate frontend/window-host implementation. The GNOME extension is not portable to KDE.
- Do not claim generic Wayland support for a GNOME Shell extension.

### Must not promise

- Universal Wayland overlay privileges.
- Arbitrary topmost placement from a normal application window.
- Layer-shell support on GNOME Wayland. The commonly used `wlr-layer-shell` protocol/library is not supported by GNOME on Wayland.
- Exact parity with Windows/macOS in the first Linux release.
- GPU effects, click-through behaviour, screen capture, notch integration, or fullscreen behaviour unless implemented and verified on the target GNOME version.

---

## 4. High-level architecture

```text
Existing Cutie repository
│
├── crates/
│   ├── poni-core/                 # Existing portable logic; preserve
│   ├── studio-usage/              # Existing portable AI-usage logic; preserve
│   ├── studio-diorama/            # Existing portable Diorama renderer; preserve
│   └── poni/
│       └── src/
│           ├── ...                # Existing Windows/native code; preserve
│           └── linux/             # New Linux host and platform services
│
├── gnome-extension/               # New, separately packaged GJS extension
│   ├── extension.js
│   ├── metadata.json
│   ├── prefs.js                   # Only if preferences are needed
│   ├── stylesheet.css
│   ├── dbus/                      # Introspection XML or generated interface
│   ├── README.md
│   └── tests/
│
├── packaging/
│   └── linux/                     # .deb, D-Bus activation, systemd user files
│
├── docs/
│   ├── LINUX_PORT_PLAN.md
│   └── ...
│
└── existing files and workflows
```

The tree above is illustrative. Adapt it to the real workspace and avoid moving existing files unless required.

### Component responsibilities

#### A. Existing portable Rust crates

Keep feature rules, state machines, parsers, models, persistence models, calculations and platform-neutral algorithms in the existing portable crates wherever possible.

Do not add GNOME/GObject/GTK dependencies to `poni-core`.

Do not move OS-specific code into `poni-core`.

#### B. Linux Rust backend/application

Responsible for:

- Constructing and owning the Linux-side Cutie application state.
- Translating Linux service events into existing `AppEvent`/state transitions where those contracts fit.
- Executing existing `Command`/feature operations through Linux implementations.
- Providing a stable, versioned D-Bus API to the extension.
- Reading/writing Cutie's Linux user data in XDG-compliant locations.
- Starting/stopping optional services only when their feature is enabled or in use.
- Logging errors usefully without leaking private content.
- Handling backend shutdown, reconnect, session lock and service restarts.

It must not require GNOME Shell libraries merely to run its portable feature logic. GNOME-specific integration belongs in the extension.

#### C. GNOME Shell extension

Responsible for:

- Creating and removing the island actor in GNOME Shell.
- Positioning the island relative to the top panel and monitor geometry.
- Rendering the island and expanded pages using supported GNOME Shell UI primitives (`St`, Clutter and supported Shell APIs).
- Pointer hover, click, scroll, drag and keyboard/accessibility interactions.
- Animations and transitions, with reduced-motion/low-resource behaviour where possible.
- Displaying a clear unavailable/disconnected state if the backend is not installed or not running.
- Sending user actions to the Rust backend through D-Bus.
- Receiving backend state changes and updating the view.
- Providing preferences using the supported extension preferences process/toolkit.
- Fully cleaning up actors, signals, D-Bus proxies, sources, timeouts and event handlers in `disable()`.

The extension must not become a second implementation of business logic. It may own presentation state (expanded/collapsed, hover, selected visual page, animation progress), but the backend remains authoritative for feature data and commands.

#### D. D-Bus contract

Use the user's **session bus**, not a TCP localhost server, for extension/backend communication.

Proposed well-known name and object path (confirm naming against the repository's existing IDs before finalising):

- Bus name: `com.oyenza.Cutie`
- Object path: `/com/oyenza/Cutie`
- Interface: `com.oyenza.Cutie1`

If repository naming conventions or trademark/application IDs suggest a different reverse-DNS namespace, document the decision and use one consistent namespace. Do not reuse a conflicting existing service name.

Proposed API shape:

- `GetProtocolVersion() -> (u major, u minor)`
- `GetSnapshot() -> (a{sv} snapshot)` or a typed equivalent
- `ExecuteCommand(s command, a{sv} arguments) -> (b accepted, s error_code, s message)`
- `SetUiState(s key, v value)` only for narrowly scoped presentation preferences if needed; do not let the extension overwrite authoritative feature state.
- Signals:
  - `StateChanged(a{sv} patch)` or typed state signal.
  - `BackendStatus(s status, s message)`.
  - `FeatureAvailabilityChanged(a{sv} features)`.

This is a proposed contract, not a mandate to use an untyped dictionary for everything. Prefer typed D-Bus structures or well-defined variants. Document every field, type, nullability rule, maximum size and versioning rule. Avoid arbitrary JSON blobs unless there is a strong, documented reason.

Requirements:

- Add a checked-in D-Bus introspection XML file or a generated interface source, plus tests that verify implementation and XML stay in sync.
- Version the interface. The extension must reject unsupported major versions and tolerate additive minor-version fields.
- Calls must be asynchronous from GJS. Never block the GNOME Shell main loop waiting for the Rust backend.
- Set sensible timeouts and handle cancellation.
- Handle backend absent, startup delay, crash, restart and reconnection.
- Do not expose arbitrary shell execution, arbitrary file paths, or unrestricted process control through D-Bus.
- Validate command names, types, string lengths, array sizes and file operations on the Rust side.
- Keep the service session-scoped and user-owned. Do not require root privileges.
- Avoid a network listener for local extension IPC. Cutie's existing Phone Drop network feature is separate and must retain its own explicit security model and user consent.

#### E. Backend activation

Prefer D-Bus service activation or a user-level systemd service installed by the Linux package.

The extension should not repeatedly spawn `cutie`, `bash`, `sh`, `systemctl`, `gdbus` or other external commands. Use GIO/D-Bus APIs directly.

If D-Bus activation is selected:

- Install a session service descriptor under the correct D-Bus services directory.
- Ensure `Exec` points to a stable, package-managed executable path.
- Handle upgrades and uninstalls safely.
- Ensure one backend instance per user session.
- Do not use `sudo` or privileged services.

If systemd user activation is selected:

- Provide a user unit with appropriate restart and lifecycle policy.
- Do not assume systemd user services exist on every desktop; document the initial Ubuntu/GNOME support boundary.
- The extension still communicates over D-Bus, not by parsing command output.

Codex must compare these options against the actual packaging and choose one, documenting the reason.

---

## 5. UI and rendering strategy

### Do not try to embed the Rust renderer inside GNOME Shell

The current Cutie page contract draws through the Rust `Ui`/`Canvas` abstraction. GNOME Shell extensions draw with GJS and Shell UI actors. They are different runtimes and rendering systems.

For the GNOME extension frontend:

- Recreate the visual components in GJS/St/Clutter.
- Reuse the same design tokens, dimensions, colours, typography choices, spacing, page order, icon assets and animation intent where licensing permits.
- Keep feature calculations, media metadata normalisation, lyrics parsing, timers, tasks and persistent state in Rust.
- Use a documented presentation model returned by D-Bus.
- Do not port every feature page before the first working island exists.

### Design parity

The Linux version should look recognisably like Cutie, not like a generic GNOME panel menu.

Preserve, where feasible:

- Collapsed black island/pill.
- Expanded card and page navigation.
- Rounded geometry and restrained shadows.
- Existing themes: Classic/Black, Oyen, Glass, Pill and Diorama, but only claim themes that have been implemented and tested.
- Album art, title/artist, playback state and lyrics line.
- Focus timer and important live activities.
- Page transitions and interaction rhythm.

The first implementation should prioritise a stable Classic/Black theme. Add other themes after the base renderer and layout are reliable.

### Interaction model

Implement and test:

- Hover to expand (with a configurable delay and a reliable close delay).
- Pointer leaving the island and expanded surface without accidental collapse.
- Click/tap to pin or toggle, if this matches the existing product behaviour.
- Scroll to switch pages only if it is discoverable and does not conflict with normal desktop scrolling.
- Keyboard navigation and accessible labels.
- Dragging/repositioning only if GNOME Shell APIs support it reliably.
- Multi-monitor behaviour with the primary monitor as the initial default.
- Panel height/work-area changes and monitor hotplug.
- Fullscreen/maximised-window behaviour only through supported Shell APIs and with explicit tests.

Do not use undocumented Shell internals when a supported public API can accomplish the same result. When a private API is unavoidable, isolate it in one adapter, document the GNOME version tested, and add compatibility guards.

---

## 6. Linux service implementation plan

Codex must audit existing service modules before creating replacements. Reuse platform-neutral logic and write Linux-specific adapters behind narrow interfaces.

| Cutie capability | Linux integration candidate | Notes |
|---|---|---|
| Media player discovery/control | MPRIS over session D-Bus | Support multiple players and active-player selection; handle player disappearance |
| Media metadata/artwork | MPRIS metadata | Handle file/URL artwork safely; do not fetch arbitrary remote artwork without policy |
| Lyrics | Existing `poni-core` lyrics logic and current providers | Preserve existing cache, parsing and privacy behaviour |
| Volume | PipeWire/WirePlumber APIs or a well-maintained Rust client | Do not shell out to `pactl` in a polling loop |
| Bluetooth/headphones | BlueZ D-Bus | Treat device properties as optional and handle disconnects |
| Battery/power | UPower D-Bus or sysfs fallback | No battery is a normal desktop case |
| CPU/memory/processes | `/proc` and `/sys` | Parse defensively; handle process exit and PID reuse |
| NVIDIA GPU | NVML where available | Optional runtime capability; do not make NVIDIA mandatory |
| Other GPU vendors | Documented Linux interfaces where available | Report unavailable rather than fabricate values |
| Clipboard | Wayland clipboard APIs/portal or supported GNOME integration | Respect user consent; no background clipboard harvesting |
| Notifications | Freedesktop notification D-Bus APIs where appropriate | Do not assume arbitrary notification-history access |
| Autostart | XDG Autostart or user systemd integration | User-controllable and removable |
| File storage | XDG Base Directory Specification | Migrate only when safe; preserve existing data |
| Phone Drop | Existing Rust server and protocol where portable | Preserve pairing, encryption, consent, safe filenames and network boundaries |
| Calendar | Existing provider/API if present; otherwise defer | Do not add account/cloud requirements to the basic Linux build |
| Tasks/Focus | Existing core and local store | These should be among the earliest reusable features |

### Service design requirements

- Prefer event-driven D-Bus subscriptions over frequent polling.
- If polling is unavoidable, document why, set the slowest acceptable interval and stop it when the relevant page/feature is inactive.
- Do not start every service at application startup.
- Avoid persistent work when the island is idle, the user session is locked, the display is off, or battery saver is active where the platform exposes those states.
- Handle service absence gracefully.
- Do not require a specific audio server, Bluetooth adapter, GPU vendor, or laptop battery.
- Avoid command-line subprocesses for routine system integration.
- Do not log song titles, lyrics, clipboard contents, filenames, paired-device identifiers or other personal data unless strictly necessary; redact by default.

---

## 7. Data, settings, privacy and security

### Linux data locations

Use XDG paths:

- Configuration: `$XDG_CONFIG_HOME/cutie/` or `~/.config/cutie/`
- Data: `$XDG_DATA_HOME/cutie/` or `~/.local/share/cutie/`
- Cache: `$XDG_CACHE_HOME/cutie/` or `~/.cache/cutie/`
- State/logs: `$XDG_STATE_HOME/cutie/` or `~/.local/state/cutie/`

Confirm existing `poni-core` store assumptions before changing them. Do not break Windows/macOS storage formats. Prefer a Linux-specific path resolver and preserve portable serialization.

### Privacy requirements

- No analytics, telemetry, ads or account requirement introduced by the Linux port.
- Do not transmit local state to a server unless an existing explicitly enabled Cutie feature already requires it.
- Clipboard access must be opt-in, clearly explained and controllable.
- Phone Drop must preserve its existing explicit acceptance/pairing/encryption model.
- D-Bus must not become a generic command execution bridge.
- Do not run as root.
- Do not request broad permissions when a narrower integration is available.
- Do not silently enable optional features during upgrade.
- Add Linux-specific privacy documentation for each service and its data flow.

### Extension review implications

The GNOME extension should be small and reviewable:

- No Rust executable or shared library bundled inside the extension ZIP.
- No bundled third-party application.
- Prefer D-Bus communication to external process spawning.
- Use readable, non-minified GJS.
- `enable()` creates/connects resources; `disable()` removes/disconnects every resource.
- Do not import Shell-only libraries in the preferences process.
- Declare clipboard use in the extension description if the extension itself accesses the clipboard.
- Avoid unnecessary files in the extension ZIP.
- Use a license compatible with GNOME Shell extension distribution requirements. Keep the backend's existing MIT licensing intact; document the licensing boundary and get maintainer/legal review if code is copied between components.
- Do not include copyrighted/trademarked artwork without permission.
- Do not claim GNOME Foundation endorsement. It is a third-party extension distributed through GNOME Extensions.

Official review rules: https://gjs.guide/extensions/review-guidelines/review-guidelines.html

---

## 8. Packaging and installation

### Initial Linux distribution

Deliver two separate artifacts:

#### Artifact A — Cutie Linux backend

Initial target: `.deb` for Ubuntu.

Include:

- Rust backend executable.
- D-Bus service activation descriptor or user service unit.
- Desktop entry only if a visible standalone/settings launcher is needed.
- Icons and required assets.
- Uninstall-safe packaging scripts.
- Versioned configuration/data paths.
- A clear package description and dependency declarations.

Do not include the GNOME extension ZIP inside the backend package if that would create two competing installation/update paths.

#### Artifact B — Cutie GNOME Shell extension

A separate extension ZIP suitable for upload to GNOME Extensions.

Include only:

- `metadata.json`
- GJS source modules
- Stylesheet/assets actually used by the extension
- D-Bus interface XML if needed at runtime or for documentation
- Required license and attribution files
- Preferences UI files, if implemented

Do not include:

- Rust binaries
- `.deb` files
- Build output
- Tests not needed at runtime
- Development scripts
- Unused assets

### Installation experience

The documented order should be:

1. Install the Cutie Linux backend package.
2. Install/enable the Cutie GNOME Shell extension from GNOME Extensions (or a local ZIP during development).
3. The extension detects the backend over D-Bus.
4. If the backend is missing, show a non-blocking, actionable setup message.
5. If the backend is installed but stopped, request D-Bus activation or show a recoverable status.
6. Uninstalling either component must not delete the user's Cutie data unless the user explicitly chooses to remove it.

Do not claim that the extension is officially approved/listed until it has passed GNOME Extensions review.

---

## 9. Implementation phases and acceptance criteria

Codex should work in phases. Do not attempt a giant rewrite in one pass. Each phase must leave the repository buildable and must include a concise report of files changed, tests run, results and remaining issues.

### Phase 0 — Repository audit and implementation map

Tasks:

- Read `AGENTS.md`, `ARCHITECTURE.md`, `Cargo.toml`, all relevant crate manifests, platform modules, service abstractions, state/event/command definitions, UI contracts, data stores, installers, CI and privacy docs.
- Run `git status --short` and do not overwrite or discard user changes.
- Identify the current OS-specific compile gates and how the macOS app is wired.
- Identify which `poni-core` models can be used directly and which current UI/service code is tied to Win32.
- Produce `docs/LINUX_AUDIT.md` with a file-by-file reuse/port/defer matrix.
- Do not modify existing platform behaviour during the audit.

Acceptance:

- Audit is based on actual source files, not assumptions from this plan.
- No existing work is overwritten.
- A Linux crate/module placement decision is documented.

### Phase 1 — Linux workspace and compile foundation

Tasks:

- Add the smallest viable Linux build target using the existing workspace conventions.
- Keep Windows and macOS conditional compilation correct.
- Add Linux-specific dependencies only where needed.
- Add a minimal Linux executable/backend that starts, logs, handles SIGTERM cleanly and exits.
- Add Linux CI compile/test coverage if practical without breaking existing CI.
- Ensure portable crates continue to build and test on Linux.

Acceptance:

- `cargo fmt --check` passes.
- `cargo test -p poni-core` passes.
- `cargo test -p studio-usage` passes.
- `cargo test -p studio-diorama` passes.
- Linux target builds with documented system dependencies.
- Existing Windows/macOS code paths are not regressed.

### Phase 2 — D-Bus protocol and backend lifecycle

Tasks:

- Define a versioned D-Bus interface and introspection XML.
- Implement backend service registration/activation.
- Implement protocol-version negotiation and a minimal snapshot/status method.
- Implement async client reconnection logic in a small GJS prototype.
- Add tests for serialization, malformed arguments, unsupported versions and backend restart.
- Add a developer command to run the backend in foreground with useful logs.

Acceptance:

- GJS can connect to the backend without spawning a subprocess.
- Backend absence/restart is handled without crashing GNOME Shell.
- D-Bus methods are documented and input-validated.
- No generic shell execution method exists.

### Phase 3 — GNOME extension vertical slice

Tasks:

- Create a valid GNOME Shell extension skeleton for GNOME 50.
- Add a top-centre island actor using supported GNOME Shell UI APIs.
- Implement collapsed state, hover expansion, close delay and a minimal expanded card.
- Connect to D-Bus asynchronously.
- Show backend status clearly.
- Implement complete `enable()`/`disable()` lifecycle cleanup.
- Add extension preferences only when there are real user-facing settings.

Acceptance:

- Extension enables/disables cleanly.
- It does not leave actors, signals, timers or D-Bus subscriptions behind.
- It works in a nested GNOME Wayland test session where supported, and on the maintainer's actual GNOME 50.1 Wayland session.
- Shell remains responsive if the backend is stopped or crashes.
- Island placement responds to monitor/panel geometry changes.

### Phase 4 — First useful Cutie experience

Prioritise features that reuse existing portable logic and have straightforward Linux integration:

1. Clock/time and idle collapsed state.
2. Focus/Pomodoro.
3. Tasks.
4. Music player discovery and controls through MPRIS.
5. Media metadata and artwork.
6. Existing lyrics parsing/providers where compatible.
7. Today/calendar only if the existing provider and authentication model can be ported without introducing an unwanted new dependency.

Acceptance:

- Feature state is owned by Rust.
- The extension is a presentation/controller layer.
- Media player start/stop/switch events are handled.
- No tight polling loop is introduced.
- Feature pages behave consistently with existing Cutie product design.

### Phase 5 — Linux platform services and remaining features

Implement in separate, testable increments:

- Audio/volume.
- Bluetooth/headphones.
- Battery/power.
- CPU/RAM/system page.
- GPU statistics as optional capabilities.
- Clipboard with explicit opt-in.
- File shelf.
- Phone Drop after network/security audit.
- Add-ons only where dependencies and licensing allow.

Acceptance:

- Every feature has an availability state and a graceful unsupported state.
- Optional services do not start unless needed.
- Privacy documentation matches actual behaviour.
- No feature claims unsupported hardware or unavailable metrics.

### Phase 6 — Preferences, accessibility and polish

Tasks:

- Implement theme and idle-state preferences.
- Add accessible labels and keyboard navigation.
- Test fractional scaling and multi-monitor geometry.
- Test lock/unlock, suspend/resume, monitor hotplug and Shell restart.
- Test fullscreen/maximised windows and document limitations.
- Ensure animations stop when idle and respect reduced-motion where possible.
- Keep the extension's GJS readable and linted.

Acceptance:

- No obvious visual clipping at common display scales.
- No stuck open island after pointer leaves.
- No stale backend data presented as live.
- No unbounded timers, polling or signal accumulation.

### Phase 7 — Release engineering

Tasks:

- Build `.deb` package.
- Build extension ZIP using GNOME's tooling.
- Add installation/uninstallation instructions.
- Add CI checks for Rust, GJS linting, metadata and extension packaging.
- Add Linux screenshots and a Linux section to README/site only after functionality is verified.
- Prepare GNOME Extensions submission.
- Submit the extension for review only after local tests and review-guideline checks pass.

Acceptance:

- Fresh Ubuntu GNOME installation succeeds using documented steps.
- Backend and extension can be upgraded independently.
- Uninstall preserves user data.
- No binary is bundled in the extension ZIP.
- Release notes clearly state supported GNOME versions and known limitations.

---

## 10. Testing strategy

### Rust

- Unit tests for portable logic remain green.
- Unit tests for Linux parsers and service adapters.
- D-Bus protocol tests for valid, invalid, missing and future fields.
- Lifecycle tests for backend startup, shutdown, reconnect and duplicate activation.
- Tests must not require a real media player or Bluetooth device; use mocks/fakes where appropriate.

### GNOME extension

- GJS syntax/lint checks.
- Metadata validation.
- Extension pack/validation.
- Test enable/disable repeatedly.
- Test backend unavailable and backend restart.
- Test pointer transitions, monitor changes and Shell lifecycle.
- Test on GNOME Shell 50.x Wayland.
- Use a nested GNOME Shell development session where supported; do not rely exclusively on nested testing for final validation.

### Manual desktop test matrix

| Scenario | Expected result |
|---|---|
| Fresh login | Extension and backend start according to user settings |
| Backend absent | Extension remains safe and displays setup guidance |
| Backend crashes | Island reports unavailable and reconnects without shell freeze |
| Media player starts/stops | Metadata and controls update |
| No media player | Neutral idle state |
| Bluetooth absent | Feature reports unavailable |
| Desktop without battery | No error; battery UI omitted |
| Clipboard disabled | No clipboard history is read |
| Session locks | Background work pauses where applicable |
| Display sleeps/wakes | UI recovers without stale state |
| Monitor added/removed | Island remains on a valid monitor |
| Fractional scaling | Layout remains crisp and correctly positioned |
| Extension disabled | All Shell actors, signals and sources are removed |
| Backend uninstalled | Extension fails gracefully |
| Extension uninstalled | Backend does not crash; user data remains |

---

## 11. Performance budget and engineering rules

Cutie is an always-available desktop component. Idle cost is part of product quality.

- No busy loops.
- No high-frequency polling when event-driven APIs are available.
- No continuous redraw when the island is static.
- No unnecessary GPU context/device creation.
- No media/artwork downloads when no relevant feature needs them.
- Stop optional services when their feature is disabled or no longer needed.
- Avoid heavy work in GNOME Shell's main thread.
- All D-Bus calls from the extension must be asynchronous.
- Decode/resize artwork off the Shell UI thread where feasible.
- Cache only what is useful and bound cache sizes.
- Avoid large dependencies for trivial functionality.
- Measure startup time, idle CPU/RAM, active animation cost and package sizes.
- Every new repeating task must document why it exists, its interval/event source and its stop condition.

Do not sacrifice responsiveness to make an animation more elaborate.

---

## 12. GNOME Extensions publication checklist

Before submitting:

- [ ] Extension has a unique UUID and accurate metadata.
- [ ] `shell-version` lists only GNOME versions actually tested and supported.
- [ ] GJS is readable, linted and not minified/obfuscated.
- [ ] No executable or shared library is bundled.
- [ ] No unnecessary files are in the ZIP.
- [ ] All actors, signals, timers, sources and D-Bus proxies are cleaned up in `disable()`.
- [ ] No blocking D-Bus call or heavy operation runs on the Shell main thread.
- [ ] Backend communication uses D-Bus and handles a missing backend.
- [ ] Clipboard access is disclosed if the extension itself accesses it.
- [ ] Extension license is compatible with GNOME Shell extension distribution.
- [ ] Third-party assets and copied code have correct licenses/attribution.
- [ ] Extension description clearly states that the Rust backend is installed separately.
- [ ] Screenshots and support URL are ready.
- [ ] Review guidelines have been read again immediately before submission.
- [ ] Approval is not claimed until the extension is actually approved.

Useful official resources:

- GNOME extension development: https://gjs.guide/extensions/
- Creating an extension: https://gjs.guide/extensions/development/creating.html
- Review guidelines: https://gjs.guide/extensions/review-guidelines/review-guidelines.html
- Best practices: https://gjs.guide/extensions/review-guidelines/best-practices.html
- GJS D-Bus guide: https://gjs.guide/guides/gio/dbus.html
- GNOME Extensions: https://extensions.gnome.org/
- Extension upload: https://extensions.gnome.org/upload/
- GTK/GIO D-Bus proxy: https://gnome.pages.gitlab.gnome.org/gtk/gio/class.DBusProxy.html

---

## 13. Definition of done for the first public Linux preview

The first public preview is complete only when:

1. The Linux Rust backend builds and starts on the declared Ubuntu/GNOME target.
2. The GNOME extension installs and enables on GNOME Shell 50.x.
3. A collapsed island appears in the intended top-centre position.
4. Hovering opens a useful expanded surface.
5. Extension/backend communication works over session D-Bus.
6. The extension stays responsive when the backend is missing or restarted.
7. At least clock, Focus/Tasks and MPRIS music controls work end-to-end.
8. The extension cleans up correctly when disabled.
9. The `.deb` and extension ZIP are independently installable/updatable.
10. Documentation states actual support and limitations honestly.
11. Existing Windows/macOS builds and portable Rust tests remain green.

Do not hold the first preview hostage to every advanced feature. Ship a reliable vertical slice, then add features without compromising the shared architecture.

---

## 14. Non-negotiable instructions for coding agents

- Read `AGENTS.md` first and obey it.
- Inspect the real source before designing or editing.
- Do not assume this plan perfectly matches the current branch; reconcile it with the actual code.
- Do not rewrite the application or replace the current renderer without a demonstrated technical reason.
- Do not rename legacy crates, identifiers, settings, storage paths or app IDs.
- Do not add GNOME dependencies to portable core crates.
- Do not bundle the Rust backend in the GNOME extension.
- Do not use `wlr-layer-shell` as the GNOME Wayland solution; GNOME Wayland does not support it.
- Do not block the GNOME Shell main loop.
- Do not run arbitrary commands through D-Bus.
- Do not add telemetry, ads, account requirements or silent data collection.
- Do not fabricate test results, successful builds, compatibility or feature support.
- Do not delete, overwrite or reset user changes.
- Keep changes small, incremental, tested and reviewable.
- If an architectural decision is uncertain, investigate and document the trade-off; do not silently guess.
- If a dependency/API is version-sensitive, verify its current documentation and actual availability in the target Ubuntu/GNOME environment before adopting it.

**The end state is one Cutie product with shared Rust logic, native platform implementations, and a small GNOME-specific extension—not a second Cutie codebase and not a GNOME-only fork.**
