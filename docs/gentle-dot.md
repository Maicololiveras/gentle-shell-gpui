# Gentle Dot

Open **Configuration → General → Gentle Dot**. Every launch starts with the main window alone and presentation mode on. **Both windows** activates a second GPUI window. **Bubble only** minimizes the original window after the second one opens. **Main window** turns Dot off. Closing Dot or choosing **Restore main window** also returns to the original workspace. If the compositor refuses focus, select Gentle Shell from the app switcher.

Choose **Bubble** for a draggable rose or **Compact panel** to open the conversation expanded. Change the style, avatar, presentation mode and window mode in Configuration. Click the rose to open chat. Drag more than three points to move it. The sparkle button collapses chat. Both windows follow the application theme.

Presentation mode renders only the bundled rose, a generic session label and status. It excludes conversation text, identifying details, requests and session controls. It does not redact the main app when you return. The rose in `crates/app/src/features/companion/rose.svg` uses the 178 paths and sparkles of Gentleman Programming’s MIT-licensed [rose source](https://github.com/Gentleman-Programming/gentle-dot/blob/30689088c1594a19f07facdd1902ffd210ef8b0c/docs/brand/rose-lines.svg) with the crop from Rose.tsx. Attribution and license are embedded. The native implementation draws the static outline with subdued highlights and a theme-dependent status rim. Local PNG and JPEG imports are limited to 2 MiB and 2048 pixels per side. Only a normalized PNG thumbnail is saved. Restore rose removes it.

## Avatar packages

The optional [rose package](examples/rose.themedot) was generated from the upstream [brand PNG](https://github.com/Gentleman-Programming/gentle-dot/blob/30689088c1594a19f07facdd1902ffd210ef8b0c/docs/assets/brand/rose.png), © 2026 Gentleman Programming, under the [MIT license embedded with the rose](../crates/app/src/features/companion/rose.svg). Restore rose returns to the traced disc artwork.

A prompt for an agent can say “Use the local flower.png file to create and validate flower.themedot. Leave application to me.” Use a new destination. These commands run without opening the desktop or starting a session.

```sh
gentle-shell-gpui --themedot create flower.png flower.themedot
gentle-shell-gpui --themedot validate flower.themedot
```

Version 1 is one UTF-8 JSON object with exactly two fields. The integer `version` is 1. The string `avatar` contains standard base64 PNG or JPEG bytes. The file limit is 3 MiB, decoded image limit 2 MiB and 2048 pixels per side. The importer decodes and re-encodes a thumbnail within 192 × 192. No paths, URLs, styles, executable content, login or session settings are interpreted. Unknown fields and versions are refused. The CLI returns zero on success and never overwrites an existing output.

In Configuration → Gentle Dot choose Import, review the preview, then Apply avatar or Cancel. Restore rose removes only the normalized local thumbnail. Changing the application theme changes the frame and surfaces independently. A `.gentletheme` can contain scene data and goes through the host theme installer. It is never interpreted as an avatar.

## Conversation

Right-click a built agent tab and choose **Convert this session to Gentle Dot**. This pins that tab’s focused pane, including its conversation generation and remote machine fingerprint and session ID where applicable. The main window stays open. Switch to another main tab without redirecting Dot. The pinned surface starts collapsed. A closed or replaced target cannot silently become a different session.

For **Assistant**, use Both windows or Bubble only in Configuration. The initial target is the current pane. Select another open session in the compact list, independently of main focus. Keep one idle conversation for questions while another session works. You can view the latest known machine inventory, bots and reported activity. Unattached sessions are observational and must be opened in the main app. Sleeping sessions are never awakened to count them. Turn presentation mode off in the main window to see names and send messages.

**Stop task** asks for confirmation against an identified, currently running job or subagent and uses its advertised cancellation method. **Stop** on a conversation is separately bound to its current turn. The runtime has no general clarification method accepting a job ID. No chat or abort is substituted for that operation. Dot does not create another assistant when the only open session is busy.

Switch machines, sessions, connectors, permissions, profiles, providers or models in the main app. No extra agent, credential store, login, host discovery, or RPC subscription is created. Dot observes existing UI state while enabled. It coalesces updates for 50 ms and previews up to six recent text messages, newest first, without tool output or thinking blocks.

With presentation mode off, **Message** sends a single line of plain text (up to 2048 bytes) through the attached idle session. It rejects slash and shell commands. The main draft and attachments stay untouched. Changes to backend, conversation, attachment, profile, model, provider or reasoning level invalidate the quick action. Pending queue edits and queued messages block sending. The runtime enforces authentication and permissions. A disconnected machine or stale inventory disables actions. A reported error directs you to the main session. Dot does not probe provider credentials to predict revocation.

**Review request** shows a pending confirmation. Yes and no answer that exact request through the normal session dialog. Cancel dismisses the card without responding. Other requests stay in the main app. **Stop** requires a second click on the same attached turn. Compact drafts stay in process memory when switching targets, collapsing or restoring the main window. They are checked against the original session on return. Presentation mode drops compact drafts. Pending confirmations never transfer. Quitting still uses the ordinary shutdown rules.

The paperclip picks one local file into the compact draft. Review or remove it before sending. Images require a model with image input and use the host’s image size and format checks. Other files are sent as path references, rechecked for existence, size and canonical path. Use the main composer for remote machines and multiple files.

For local sessions with an installed speech model and start, stop and cancel capabilities, click the microphone to dictate. Stop and transcribe appends the final text to the compact draft for review. Cancel discards that recording. Changing sessions or closing the panel requests cancellation of dictation. The main draft stays independent. If voice is advertised but requires setup, use the main composer. No audio goes into the agent prompt.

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

## Reference and coverage

[Gentle Dot at 3068908](https://github.com/Gentleman-Programming/gentle-dot/tree/30689088c1594a19f07facdd1902ffd210ef8b0c) supplies the reference behavior. [Issue 84](https://github.com/Gentleman-Programming/gentle-dot/issues/84) proposes additional orchestration. The earlier GPUI integration c912162 used a 156 × 76 toolbar tied to the focused tab. It already had local dictation, a single attachment and guarded session actions.

| Upstream implementation | Native implementation and evidence | Remaining difference |
| --- | --- | --- |
| desktop shell.rs, DotSurface.tsx, Rose.tsx | GPUI window with 66-point visible disc, drag threshold, status rim, theme and local avatar. X11 geometry test measures shape, input and movement. | No global shortcut, tray binding, snapping, animated lights or exact motion parity. Wayland controls stacking. Windows region and macOS transparent floating window need physical checks. |
| ChatSurface.tsx, Composer.tsx, bridge.ts history and switchAfterStop | Existing SessionView owns messages, profiles and models. Right-click and assistant tests use two independent RPC fixtures. Switching selection sends no abort. | Six recent text messages in Dot. Full history, memory management, provider settings and actual reauthentication remain in GPUI. No separate Engram namespace or auto-rotation. |
| bridge.ts, profiles.ts and supervisor | Existing link, remote lease, effective model, reasoning, profile and host approvals are checked. Session and inventory tests exercise replacement and disconnection. | No additional daemon, MCP proxy, connector setup, mobile client or private login. Live revocation depends on host reporting. |
| voice.ts transcription and speech, Composer.tsx attachments | Desktop voice start, stop, cancel and final text on local models. Attachment checks and simulated dictation in app tests. | No remote speech service, TTS, live duplex, arbitrary multi-file upload or physical mic test. |
| Desktop supervision and issue 84 tasks | List and cancel identified jobs and subagents on their owner using Desktop RPC. Separate sessions can continue concurrently. | No detached task submission, ID-based clarification, cross-device replay, persistent result ledger or second machine test. |
| computer registration, glow and emergency stop | Host screen and browser tools keep approvals and process boundaries. See [isolated fixture](gentle-dot-tools.md). | No continuous recording, desktop control overlay or emergency input revocation from Dot. Turn and job stop have narrower meanings. |
| Supervisor restart and recovery | Closing the surface leaves host sessions running. Reopening checks the target. Existing host recovery remains in charge. | No independent respawn, disk persistence of Dot drafts or forced resume after disconnect. |

Run the standard smoke with **--pin** for right-click targeting and two synthetic RPC workers. On a disposable Xvfb server only, export GENTLE_DOT_XVFB_PID with that server’s PID and add **--geometry** for the pointer and pixel checks. The X11 test uses openbox, xdotool, xwininfo, xprop and ImageMagick. **--idle --active** reports five-second samples of the Linux desktop process with Dot off, collapsed and expanded. Add **--theme** to test one approved avatar across two themes, then restore the default on the second theme. The geometry test also puts a separate Xlib tile in front of the minimized workspace, sends a real corner click (tile turns green) and clicks the centre (chat expands). It requires a C compiler and Xlib headers. Run these tests only on a disposable Xvfb display.

### Orchestrator sample

On one Linux X11 run per build with fresh profiles, c912162 took 1751.8 ms to first window, 28.79% process CPU over five seconds, 349.8 MiB RSS, 24 file descriptors and 61 threads. The 821d40d app took 1843.7 ms with Dot off, 25.20% CPU, 350.9 MiB, 24 descriptors and 61 threads. Later five-second samples on that session showed 1.60% CPU and 396.6 MiB collapsed, then 2.00% and 400.2 MiB expanded, both with 24 descriptors and 63 threads. Startup work and the settings screen confound this comparison. It establishes neither a speedup nor an idle cost bound.

In the isolated fixture, the visible disc changed 3436 of 4356 pixels. Drag moved the 66 × 66 window from (550,405) to (681,559) without opening it. A prompt reached the fixture in 4.3 ms, the review control followed in 40.5 ms and queue drain to ready took 22.0 ms. These are single samples with driver overhead. The remaining measurements below predate this branch.

## Local measurements

Debian 13 x86_64, Rust 1.100.1, debug Kit driver, Xvfb 1600×1000, Openbox, software Vulkan and a fresh profile for each launch. Three runs per version in the order base, integration, integration, base, base, integration. The integration sample preceded the final queued-status label. The baseline was ddb60b82. The timing includes process creation and the driver's first window response. CPU measures the desktop process alone.

| Version | Startup ms | Idle CPU % | RSS MiB | FDs | Threads |
| --- | --- | --- | --- | --- | --- |
| Official | 2756.6, 1924.4, 1733.7 | 48.72, 33.98, 28.52 | 335.4, 348.9, 348.6 | 24, 24, 24 | 61, 61, 61 |
| Dot off | 1875.6, 1866.9, 1619.4 | 33.97, 26.76, 31.40 | 337.8, 337.4, 350.4 | 24, 24, 24 | 60, 61, 61 |

These samples are too noisy to claim a speedup. The live theme test observed the same window IDs before and after selection, with main background RGB changing from (19, 14, 19) to (236, 237, 235) and compact background from (16, 12, 15) to (238, 238, 237).

With Dot expanded, the local command fixture recorded 21.9 ms from click to receiving the prompt, 26.5 ms from that receipt to the review button and 35.3 ms from clearing a burst of 64 queue updates to the message button becoming available. Each is one sample and includes Kit polling. No second worker or duplicate delivery appeared.
