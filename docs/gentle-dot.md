# Gentle Dot

Open **Configuration → General → Gentle Dot**. Every launch starts with the main window alone and presentation mode on. **Both windows** activates a second GPUI window. **Bubble only** minimizes the original window after the second one opens. **Main window** turns Dot off. Closing Dot or choosing **Restore main window** also returns to the original workspace. If the compositor refuses focus, select Gentle Shell from the app switcher.

Choose **Bubble** for a draggable rose or **Compact panel** to open the conversation expanded. Change the style, avatar, presentation mode and window mode in Configuration. The sparkle button expands or collapses the conversation temporarily. Both windows follow the application theme.

Presentation mode renders only the bundled rose, a generic session label and status. It excludes conversation text, identifying details, requests and session controls. It does not redact the main app when you return. The rose in `crates/app/src/features/companion/rose.svg` is original artwork under MIT. Local PNG and JPEG imports are limited to 2 MiB and 2048 pixels per side. Only a normalized PNG thumbnail is saved. Restore rose removes it.

## Conversation

Choose the session in the main window. Dot follows only the focused agent pane. Switch machines, sessions, connectors, permissions, profiles, providers or models in the main app. No extra agent, credential store, login, host discovery, or RPC subscription is created. Dot observes existing UI state while enabled. It coalesces updates for 50 ms and previews up to six recent text messages, newest first, without tool output or thinking blocks.

With presentation mode off, **Message** sends a single line of plain text (up to 2048 bytes) through the attached idle session. It rejects slash and shell commands. The main draft and attachments stay untouched. Changes to backend, conversation, attachment, profile, model, provider or reasoning level invalidate the quick action. Pending queue edits and queued messages block sending. The runtime enforces authentication and permissions. A disconnected machine or stale inventory disables actions. A reported error directs you to the main session. Dot does not probe provider credentials to predict revocation.

**Review request** shows a pending confirmation. Yes and no answer that exact request through the normal session dialog. Cancel dismisses the card without responding. Other requests stay in the main app. **Stop** requires a second click on the same attached turn. Temporary compact input clears on mode changes and closing. Quitting still uses the ordinary shutdown rules.

The paperclip picks one local file into the compact draft. Review or remove it before sending. Images require a model with image input and use the host’s image size and format checks. Other files are sent as path references, rechecked for existence, size and canonical path. Use the main composer for remote machines and multiple files.

For local sessions with an installed speech model and start, stop and cancel capabilities, click the microphone to dictate. Stop and transcribe appends the final text to the compact draft for review. Cancel discards that recording. Changing sessions or closing the panel clears the compact draft and requests cancellation. The main draft stays independent. If voice is advertised but requires setup, use the main composer. No audio goes into the agent prompt.

## Reproduce

Use the [desktop prerequisites](development.md) and Python 3. On Windows use `python`. Run from the repository root.

```sh
cargo fmt --all -- --check
node scripts/check-locales.mjs
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --no-fail-fast
cargo build --locked -p gentle-shell-gpui -p gentle-shell-server --features gentle-shell-gpui/driver
python3 scripts/gentle-dot-smoke.py --command
```

Build with the driver immediately before the smoke test. A default Cargo test or build can replace the desktop binary. The driver launches the real debug desktop with an isolated home and a synthetic command backend. It checks opt-in, both styles, three restorations, private controls, an unconfirmed stop, a quick prompt, a declined confirmation, queued messages, one worker PID and draft delivery. Timing includes driver polling and measures the visible control in the accessibility tree. It does not measure a real model or frame presentation.

For Linux use the Xvfb command in CI. Add `--idle` for time to the first driver window in milliseconds, CPU percent of one core over five seconds after the fixture settles, RSS in MiB, file descriptors and threads. Point `DOT_TEST_BIN` to another checkout's debug directory to compare. Use `--theme` only in a fresh isolated 1600×1000 Xvfb display with Openbox, xwininfo and ImageMagick. It changes Gentleman-Cute to Studio Light and samples a background pixel in each application window without saving screenshots.

The local environment rejected resident server AF_UNIX binds with OS error 1. The original base cc4e431 and early integration had the same 172 server failures by name. Hosted workspace tests and the command fixture must be evaluated separately. No live account, real paired machine, recording device, physical monitor or Wayland session is required or tested by this script.

## Local measurements

Debian 13 x86_64, Rust 1.100.1, debug Kit driver, Xvfb 1600×1000, Openbox, software Vulkan and a fresh profile for each launch. Three runs per version in the order base, integration, integration, base, base, integration. The integration sample preceded the final queued-status label. The baseline was ddb60b82. The timing includes process creation and the driver's first window response. CPU measures the desktop process alone.

| Version | Startup ms | Idle CPU % | RSS MiB | FDs | Threads |
| --- | --- | --- | --- | --- | --- |
| Official | 2756.6, 1924.4, 1733.7 | 48.72, 33.98, 28.52 | 335.4, 348.9, 348.6 | 24, 24, 24 | 61, 61, 61 |
| Dot off | 1875.6, 1866.9, 1619.4 | 33.97, 26.76, 31.40 | 337.8, 337.4, 350.4 | 24, 24, 24 | 60, 61, 61 |

These samples are too noisy to claim a speedup. The live theme test observed the same window IDs before and after selection, with main background RGB changing from (19, 14, 19) to (236, 237, 235) and compact background from (16, 12, 15) to (238, 238, 237).

With Dot expanded, the local command fixture recorded 21.9 ms from click to receiving the prompt, 26.5 ms from that receipt to the review button and 35.3 ms from clearing a burst of 64 queue updates to the message button becoming available. Each is one sample and includes Kit polling. No second worker or duplicate delivery appeared.
