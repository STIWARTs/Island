# Task — Implement Cutie Linux Support (GNOME Shell 50 / Wayland)

You are working inside the existing repository:

https://github.com/STIWARTs/Island

The maintainer has added `docs/LINUX_PORT_PLAN.md`. **Read that document completely before changing any code.** Also read `AGENTS.md` and `ARCHITECTURE.md` completely. These repository documents and the actual checked-out source are authoritative; the plan is an implementation direction that you must reconcile with the code, not an excuse to guess.

## Mission

Implement Linux support for Cutie using the architecture in `docs/LINUX_PORT_PLAN.md`:

- Preserve the existing shared Rust crates and Windows/macOS implementations.
- Add a Linux Rust backend/application.
- Add a separate GNOME Shell extension written in readable GJS.
- Connect the extension and Rust backend through the user's session D-Bus.
- Keep the backend and GNOME extension independently packaged.
- Target Ubuntu GNOME Shell 50.x on Wayland first.
- Build a reliable, useful vertical slice before porting every advanced feature.

This is an implementation task, not merely a request for another proposal. Inspect, plan, code, test, and document. Work autonomously where the repository and environment provide enough information. Ask only if a genuinely blocking product decision cannot be resolved safely from the code or plan.

## Critical constraints

1. **Do not damage existing platforms.** Windows and macOS must continue to compile/build through their existing paths. Do not change their behaviour unless a shared bug fix is necessary and tested.
2. **Preserve compatibility names.** Do not rename `poni`, `poni-core`, existing app IDs, bundle IDs, settings keys, `PONI_*` variables, legacy storage locations, update identifiers or serialized formats.
3. **Do not duplicate the core.** Reuse `poni-core`, `studio-usage`, `studio-diorama` and existing state/models wherever appropriate. Do not create a redundant `cutie-core`.
4. **Keep platform code out of portable core.** No GNOME, GObject, GTK, Wayland or Linux OS dependencies in `poni-core`.
5. **Separate the extension and backend.** Never bundle the Rust executable or shared libraries inside the GNOME Extensions ZIP.
6. **Use D-Bus, not subprocess polling.** The GJS extension must communicate asynchronously over the user's session bus. Do not repeatedly spawn shell commands or parse command output.
7. **GNOME Shell must never freeze because of Cutie.** No blocking calls, synchronous backend waits, expensive parsing, file I/O or artwork decoding on the Shell main thread.
8. **Respect Wayland.** Do not assume arbitrary global positioning or topmost-window privileges. The GNOME extension owns the GNOME island surface. Do not use `wlr-layer-shell` as a GNOME Wayland solution.
9. **Privacy and security.** No telemetry, ads, hidden network listeners, generic shell execution over D-Bus, silent clipboard collection, root service or broad permissions.
10. **No fabricated success.** Only report commands actually run and results actually observed. If the environment cannot test GNOME Shell 50, state that clearly and provide reproducible manual steps.
11. **Do not discard work.** Start with `git status --short`; preserve all pre-existing user changes. Never run destructive reset/clean commands.
12. **Follow `AGENTS.md` performance rules.** No busy loops, unnecessary polling, permanent background work for disabled features or continuous redraw at rest.

## Step 0 — Audit the real repository

Before coding:

1. Run `git status --short` and record pre-existing changes.
2. Read:
   - `AGENTS.md`
   - `ARCHITECTURE.md`
   - root `Cargo.toml` and `Cargo.lock`
   - all relevant crate manifests
   - `crates/poni-core`
   - `crates/poni/src` including Windows and macOS host/service code
   - state, events, commands, `Ui`/`Canvas`, pages, settings and store abstractions
   - existing CI workflows, packaging/installers, privacy docs and README
3. Identify actual `cfg` gates, current main entry points and how the Mac host reuses the application state and pages.
4. Determine which existing code is portable and which is tied to Win32/AppKit/Direct2D/Core Graphics.
5. Inspect installed toolchain and target environment without modifying the machine unnecessarily:
   - Rust version and installed targets
   - Ubuntu release
   - `gnome-shell --version`
   - Wayland/X11 session type
   - availability of GJS, GNOME extension tools, D-Bus development packages and relevant libraries
6. Create `docs/LINUX_AUDIT.md` with:
   - actual workspace/crate structure
   - exact reusable modules
   - exact Windows/macOS-only modules
   - Linux implementation placement decision
   - dependency and packaging requirements
   - risks and items that need later investigation

Do not make architectural changes until this audit is complete. If the actual source contradicts the plan, update the plan or audit with evidence and choose the least disruptive solution.

## Step 1 — Build a small, valid Linux foundation

Implement the smallest maintainable Linux backend structure consistent with the real repository.

Requirements:

- Reuse existing workspace conventions.
- Add only necessary dependencies.
- Keep OS-specific modules behind narrow interfaces and appropriate conditional compilation.
- Provide a Linux executable/backend entry point.
- Ensure it starts, logs useful errors, handles termination cleanly and exits without leaking threads/resources.
- Do not yet port all features.
- Keep existing Windows/macOS entry points and build scripts intact.
- Add Linux CI checks if they can be introduced without destabilising current workflows.

Run and report relevant checks, including:

```bash
cargo fmt --check
cargo test -p poni-core
cargo test -p studio-usage
cargo test -p studio-diorama
```

Also run the actual Linux build command selected by the implementation. Do not claim a test passed if it was not run.

## Step 2 — Define and implement the D-Bus boundary

Create a small, documented, versioned D-Bus API between the extension and backend.

Use a consistent reverse-DNS name after checking existing repository identifiers. The plan's suggested names are provisional:

- Bus name: `com.oyenza.Cutie`
- Object path: `/com/oyenza/Cutie`
- Interface: `com.oyenza.Cutie1`

The API must include:

- Protocol version negotiation.
- Backend health/status.
- A snapshot of the minimum island presentation state.
- A narrowly defined command method or explicit command methods.
- State-change signals.
- Feature availability reporting.

Use typed D-Bus values and/or a carefully documented `a{sv}` schema. Do not create an untyped, undocumented JSON tunnel just to make the first prototype easy.

Requirements:

- Check in introspection XML or a generated interface definition.
- Add tests for schema/implementation consistency.
- Validate all incoming values, lengths, command names and collection sizes in Rust.
- Do not expose arbitrary shell commands, arbitrary filesystem access or unrestricted process control.
- Keep D-Bus session-scoped and user-owned; no root privileges.
- GJS calls must be asynchronous, cancellable where practical and bounded by timeouts.
- Handle backend missing, delayed activation, disconnect, restart and incompatible major protocol version.
- Use D-Bus activation or a user service where appropriate. The extension should not use `Gio.Subprocess` for routine startup or polling.
- Document how developers run the backend manually and inspect its logs.

Add a small D-Bus integration test or a reproducible test harness. If the current environment lacks a session bus, make the test runnable under `dbus-run-session`.

## Step 3 — Implement the GNOME Shell extension vertical slice

Create a standalone extension directory (the plan suggests `gnome-extension/`; adjust only if repository conventions require another name).

The extension should target GNOME Shell 50 initially.

Implement:

- Correct `metadata.json` and unique UUID.
- ES-module GJS source.
- A small top-centre island actor using GNOME Shell's supported `St`/Clutter APIs.
- Collapsed and expanded states.
- Hover expansion with sensible open/close delays.
- Minimal attractive Cutie styling based on existing design tokens.
- Async D-Bus client and backend status.
- A visible but unobtrusive missing-backend state.
- Complete cleanup in `disable()`:
  - remove actors
  - disconnect signals
  - cancel D-Bus calls/proxies
  - remove GLib sources/timeouts
  - release references
- Preferences only for real settings that are implemented.
- Readable GJS; no minification or obfuscation.

Important:
- Do not attempt to execute Rust drawing code inside GNOME Shell. The GNOME UI must be implemented using GJS/St presentation components.
- Do not port all pages before the first working island.
- Avoid undocumented/private GNOME APIs where possible. If unavoidable, isolate them and document the tested Shell versions.
- Do not import `St`, `Clutter`, `Meta` or `Shell` into the preferences process.
- Do not access clipboard data in the extension unless it is necessary, opt-in and properly disclosed.

Test with GNOME's extension tooling. Use a nested GNOME Wayland development session if supported by the installed Mutter/GNOME version. Do not restart or destabilise the maintainer's main desktop session without explicit approval.

## Step 4 — Connect real Cutie functionality

Implement end-to-end features in this order:

1. Clock/time and idle collapsed state.
2. Focus/Pomodoro using existing core logic.
3. Tasks using existing core logic and storage.
4. MPRIS player discovery and playback controls.
5. MPRIS metadata/artwork and active-player switching.
6. Existing lyrics logic/providers where compatible.
7. Additional features only after the above are stable.

For every feature:

- Keep authoritative data/state in Rust.
- Keep GJS focused on presentation and input.
- Handle unavailable services and missing hardware.
- Avoid tight polling; use D-Bus signals/events when available.
- Add tests for the Rust-side logic.
- Do not fake data to make the UI appear complete.
- Do not claim unsupported features are implemented.

After this vertical slice works, continue with the remaining services from `docs/LINUX_PORT_PLAN.md` in separate, reviewable increments: audio, Bluetooth, battery, system monitoring, optional GPU metrics, clipboard, Shelf, Phone Drop and add-ons.

Do not implement a risky or security-sensitive feature merely to check a box. Audit the existing feature's security model and document any required redesign first.

## Step 5 — Linux packaging

Create an initial Ubuntu `.deb` for the Rust backend and a separate GNOME extension ZIP.

The backend package may include:

- Linux executable
- D-Bus activation descriptor or user unit
- required runtime assets
- desktop entry only if a real launcher/settings window exists
- package metadata and safe install/uninstall scripts

The extension ZIP must contain only the extension's GJS source, metadata, required styles/assets, license/attribution and runtime interface files. It must not contain the Rust executable or shared libraries.

Requirements:

- Independent backend and extension versioning or a documented compatibility policy.
- Safe upgrades and uninstall.
- Preserve user data on uninstall.
- Missing-backend guidance in the extension.
- Fresh-install instructions for Ubuntu GNOME.
- No root requirement at runtime.

Do not submit to GNOME Extensions until the extension passes local validation and review-guideline checks. Do not claim it is officially approved before approval.

## Step 6 — Documentation and release readiness

Update documentation only after functionality is real.

Create/update:

- `docs/LINUX_AUDIT.md`
- `docs/LINUX_PORT_PLAN.md` (if implementation discoveries require changes)
- `docs/LINUX_DEVELOPMENT.md` with prerequisites, build, run, D-Bus debugging, extension installation, nested testing and troubleshooting
- `docs/LINUX_PRIVACY.md` or the existing privacy document with actual Linux data flows
- Linux README installation section after a working preview exists
- packaging/release instructions

Add CI checks for Rust formatting/tests/build, GJS lint/syntax, extension metadata/packaging and package build where practical.

## Quality bar

The result must be maintainable by a senior engineer after the AI session ends.

- Small modules with clear ownership.
- Explicit interfaces between Rust and GJS.
- No duplicated business logic.
- No giant untyped IPC payloads.
- No unexplained polling.
- No blocking GNOME Shell calls.
- No platform-specific dependency leakage into portable core.
- Useful errors and logs without private data.
- Tests for lifecycle and failure paths, not only happy paths.
- Accurate docs.
- No unrelated refactors or formatting churn.

## Execution protocol

Work through the phases in order. Do not stop after writing a plan.

At the end of each phase:

1. Summarise what was implemented.
2. List exact files added/changed.
3. List commands/tests actually run and their actual results.
4. Identify unresolved risks or blocked items.
5. State the next phase.

If a phase exposes a design issue, pause that specific implementation, investigate, document the evidence and choose a safe alternative. Do not hide the issue or silently implement a fragile workaround.

At the end, provide:

- A concise architecture summary.
- Current feature completion matrix (`implemented`, `partial`, `not started`, `blocked`).
- Exact build/install/test commands.
- Exact GNOME extension development install instructions.
- Packaging artifact paths.
- Manual test checklist for the maintainer's Ubuntu GNOME 50.1 Wayland machine.
- Known limitations.
- Confirmation that Windows/macOS code was preserved and which checks were actually run.

**Start now with Step 0. Read the repository instructions and audit the actual code before making edits.**
