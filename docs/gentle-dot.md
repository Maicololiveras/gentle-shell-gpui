# Gentle Dot

Open **Configuration → General → Gentle Dot**. Every launch starts with the main window alone and presentation mode on. **Both windows** activates a second GPUI window. **Bubble only** minimizes the original window after the second one opens. **Main window** turns off only the floating window. Closing Dot or choosing **Restore main window** also returns to the original workspace. If the compositor refuses focus, select Gentle Shell from the app switcher.

Choose **Bubble** for a draggable rose or **Compact panel** for the activity controls. Drag more than three points to move the rose. With presentation mode on, the rose shows only anonymous activity. Turn presentation mode off before opening a conversation from the floating rose.

The rose starts halfway down the right edge. Drag it anywhere and release: it snaps to the nearest of the four edges, 12 logical pixels inside that monitor’s work area. Opening the expanded panel keeps it on-screen without replacing the rose’s saved position. Dot remembers the settled position across launches. If the position can’t be saved, Dot keeps it while that Dot window stays open, reports the failure once in the app’s error output and tries again the next time the rose settles. Under native Wayland the compositor places the window, so there is no edge docking or saved position.

Presentation mode renders only the bundled rose, a generic session label and status. It excludes conversation text, identifying details, requests and session controls. It does not redact the main app when you return. The rose in `crates/app/src/features/companion/rose.svg` uses the 178 paths and sparkles of Gentleman Programming’s MIT-licensed [rose source](https://github.com/Gentleman-Programming/gentle-dot/blob/30689088c1594a19f07facdd1902ffd210ef8b0c/docs/brand/rose-lines.svg) with the crop from Rose.tsx. Attribution and license are embedded. The native implementation draws the static outline with subdued highlights and a theme-dependent status rim. Local PNG and JPEG imports are limited to 2 MiB and 2048 pixels per side. Dot saves a normalized thumbnail, any package styling and any working frames. Restore rose returns to the default appearance.

## Platform support

The tray icon and the global shortcut exist only while Dot is enabled. Configuration → Gentle Dot says when either is unavailable, and one keeps working without the other.

| | Windows | Linux | macOS |
| --- | --- | --- | --- |
| Edge docking | Yes | X11 and XWayland only. Uses the window manager’s work area where it is published. | Yes, clear of the menu bar and the Dock |
| Tray | Notification area icon | StatusNotifierItem, if the desktop provides a watcher | Menu bar item |
| Global shortcut | Ctrl+Alt+Space | Desktop portal with GlobalShortcuts, after your approval. Dot asks for Ctrl+Alt+Space, but the desktop decides the final keys. | Ctrl+Option+Space |

On Windows and macOS the tray item and the shortcut both expand or collapse Dot. On Linux the tray icon collapses an open panel and otherwise only brings the rose forward. It never expands Dot, because any program on the session bus can activate a tray item. An approved portal shortcut can expand it. If the portal restarts, Dot asks for approval again. While its window stays open, Dot makes at most four approval requests in total, including the first. After you decline, it doesn’t ask again until you reopen Dot.

Docking and the tray on Windows were checked on a real desktop. The Linux and macOS versions have automated tests only for their placement rules and simulated events. They have not been checked by hand on a physical Linux or macOS desktop.

## Choose the bots Dot manages

In **Configuration → Gentle Dot**, below the goals, **Assign bot** lists available bots on connected owner machines. Only bots you assign and confirmed creations by Dot join its list. **Remove** revokes Dot's management access without deleting the bot or cancelling work. Assignment does not start work or override action permissions.

Right-click the rose to see Gentle Dot and its connected bots, even with a pinned session. The roster is separate from open conversations: it does not redirect quick messages. Presentation mode hides the roster.

## Open a full chat

- **Main window:** look above **Workspaces** in the sidebar for a small Dot bubble with a 3D **gentle-dot** label below it. Dot sits outside the project list. Click the bubble to open or return to the dedicated chat directly in the main pane, even with the floating window off. This does not change a pinned session. Right-click the sidebar bubble for Dot options instead of the workspace and tab layout menu. Both sidebar sizes show the applied `.themedot` avatar, or the rose in presentation mode or without a custom avatar.
- **Floating window:** enable Dot from Configuration and click the global rose to open the dedicated assistant. The activity panel starts without a target. Pick a session explicitly before using its quick editor or Stop button.
- **Existing conversation:** right-click an agent tab, choose **Convert this session to Gentle Dot**, then click the rose. Dot displays that session's GPUI chat in a separate window. The original pane offers a way back instead of mounting the editor twice. Close the chat to return the draft and history to the workspace.

The assistant uses its own `dot-workspace` under the application data folder, not your currently selected project. New unnamed Dot workspaces use **gentle-dot**, with a number if the name is taken. Saved names survive restarts. A matching folder or workspace name elsewhere does not select Dot.

Open the brain in Dot’s workspace to browse and search the local Engram project `gentle-dot`, even with no tabs. If the project has no memories, the search stays empty rather than showing other projects. With presentation mode off, the dedicated assistant can also [recall relevant global memories](gentle-dot-memory.md) read-only when a successful keyword search in `gentle-dot` finds no match. It writes only to `gentle-dot`.

The chat follows **Configuration → Appearance**. Change the application theme, panel borders or interface size there. See [temporary assistant behavior](gentle-dot-persona.md) for local session requirements.

## Avatar packages

[Create and validate a `.themedot` package](themedot.md) to customize Dot without changing the workspace theme. Turn off presentation mode to see the applied avatar. While the agent works, the bubble plays a v3 frame sequence or pulses a still image. Reduced motion or `motion: off` disables animation.

The optional [rose package](examples/rose.themedot) was generated from the upstream [brand PNG](https://github.com/Gentleman-Programming/gentle-dot/blob/30689088c1594a19f07facdd1902ffd210ef8b0c/docs/assets/brand/rose.png), © 2026 Gentleman Programming, under the [MIT license embedded with the rose](../crates/app/src/features/companion/rose.svg). Restore rose returns to the traced disc artwork.

A prompt for an agent can say “Use the local flower.png file to create and validate flower.themedot. Leave application to me.” Use a new destination. These commands run without opening the desktop or starting a session.

```sh
gentle-shell-gpui --themedot create flower.png flower.themedot
gentle-shell-gpui --themedot validate flower.themedot
```

Version 1 is one UTF-8 JSON object with exactly two fields. The integer `version` is 1. The string `avatar` contains standard base64 PNG or JPEG bytes. The file limit is 3 MiB, decoded image limit 2 MiB and 2048 pixels per side. The importer decodes and re-encodes a thumbnail within 192 × 192. No paths, URLs, styles, executable content, login or session settings are interpreted. Unknown fields and versions are refused. The CLI returns zero on success and never overwrites an existing output.

In Configuration → Gentle Dot choose Import, review the preview, then Apply avatar or Cancel. Restore rose resets the applied Dot package. Changing the application theme changes the frame and surfaces independently. A `.gentletheme` can contain scene data and goes through the host theme installer. It is never interpreted as an avatar.

The detached chat has no extra Dot toolbar or menu. It uses the native Pill composer with activity above and model and usage below. Closing the window returns the editor to the workspace’s input style. The rose pulses while the selected agent works, unless reduced motion or the package’s motion setting disables animation.

On Windows, press **Ctrl+Shift+U** in the detached chat to read the latest completed answer with a local system voice. Press it again to stop. Review integrations in the main window’s Configuration.

## Bot and session permissions

In **Configuration → General → Gentle Dot**, choose **Always ask** (default), **Always allow** or **Deny** separately for listing sessions, sending a message, listing bots, creating a bot, reading assignments, submitting an assignment, starting it, reading a schedule and changing a schedule. These settings apply to the local Dot assistant tool, not to manual controls. They do not grant server ownership, change a session’s permissions or approve tool requests in another session.

- Ask “Which sessions are open?” then “Send the QA session this update: the build passed.” Dot targets another attached local conversation by ID, not by matching a title. Only plain messages to ready sessions are accepted. Dispatch does not mean the recipient finished the task.
- Ask “Create a bot that checks the build in this project.” Creating the definition, assigning work and starting it are separate operations. The owner connection must support bots.
- Ask “Schedule this bot to check failures Monday through Friday at 09:00.” The host must first report its clock and schedule. The rule includes its work text. A scheduled run can start later without another Dot prompt; disable the rule to stop future runs. Revoking permission to change schedules is not the same as disabling a rule.

When asked, review the destination and content before allowing a single action. Expired or disconnected proposals cannot grant permission. If the result is unconfirmed, check the destination before sending again. A session started before the Dot extension was installed needs to load it before the tool is available.

## Compact activity controls

Right-click the rose or press Shift+F10 with it focused to open quick actions: open chat, show Configuration, inspect activity or restore the main window. Presentation mode hides Open chat. Left-click opens the detached 400 × 700 chat. An empty chat shows the selected `.themedot` avatar and Gentle Dot title instead of the workspace banner. The quick editor below is separate from the full GPUI chat. Its text and file limits apply only to quick messages.

Right-click a built agent tab and choose **Convert this session to Gentle Dot**. This pins that tab’s focused pane, including its conversation generation and remote machine fingerprint and session ID where applicable. The main window stays open. Switch to another main tab without redirecting Dot. The pinned surface starts collapsed. A closed or replaced target cannot silently become a different session.

For **Assistant**, use Both windows or Bubble only in Configuration. Dot starts without a target. It neither selects the focused pane nor starts an agent. Turn presentation mode off in the main window and select an open session in the compact list to send messages, or click the global rose to open the dedicated assistant. Keep one idle conversation for questions while another session works. You can view the latest known machine inventory, bots and reported activity. Unattached sessions are observational and must be opened in the main app. Sleeping sessions are never awakened to count them.

With presentation mode off, choose **Open chat** on a pinned or explicitly selected live session. This moves the existing chat and draft into a separate window. It uses the main app’s composer, submission and approvals, not a new agent. Close the chat window or choose **Bring chat back** in the original pane to return it. Changing the selection or enabling presentation mode also closes the separate chat.

**Stop task** asks for confirmation against an identified, currently running job or subagent and uses its advertised cancellation method. **Stop** on a conversation is separately bound to its current turn. The runtime has no general clarification method accepting a job ID. No chat or abort is substituted for that operation. Selecting a busy session does not automatically create another agent.

Manage [local notes and goals](gentle-dot-memory.md) under **Configuration → Gentle Dot**. Notes stay local unless explicitly shared with Dot. Reminder times use UTC.

Check MCP servers in the main app under **Configuration → Integrations → MCP servers**. [Connector controls](gentle-dot-connectors.md) let you register a public HTTPS server, start Pi's browser sign-in after confirmation, and label servers locally. Enabled and disabled describe local configuration only. An enabled entry does not prove the server is running, that a session can use its tools or that an account authorized an operation. Opening this page does not start the servers.

Under **MCP access**, use the independent **GPUI** and **Dot** switches for local desktop sessions. Turn off either master switch to block every MCP tool on that surface. Individual tool names appear after a request; changed rules persist across restarts. For example, leave GPUI on and turn Dot off for `mcp__mail__send` to block that tool in Dot only. Rules match exact registered names across projects, not accounts. They do not change server configuration or grant permission. The master switch also covers agent requests to register servers. You can still manage servers yourself in Configuration.

- **Ordinary GPUI tabs** keep Gentle Shell’s and the provider’s checks. The app adds no prompt for an allowed MCP call or delegation.
- **Dot** asks for one-time approval and shows a limited preview of the arguments for each eligible MCP call, delegation or consultation. Approval does not replace the other checks.
- **Tasks and messages to other agents** are blocked if any MCP tool is off for the caller, because helpers can use connectors independently. You can still use allowed tools directly and consult an agent without tools.

Turning a switch off invalidates pending requests for that tool and pending tasks and messages to other agents on that surface. Turning it back on does not revive them.

Dot's own chat always runs on this computer, even if new agents run in WSL or another backend. It does not start if its guard is missing or outdated; restart Gentle Shell to restore it.

If the local desktop guard is missing or outdated, new local agents start without MCP or the five tools that send tasks and messages. Chat and tool-free consultations remain available unless already disabled. Restart sessions that predate the guard before relying on these restrictions.

Switch machines, sessions, permissions, profiles, providers or models in the main app. No extra agent, credential store, login, host discovery, or RPC subscription is created. Dot observes existing UI state while enabled. It coalesces updates for 50 ms. The right-click panel lists session names with their status, not conversation history. **Open chat** opens the pinned or explicitly selected conversation, or the dedicated assistant if nothing is selected. The recipient stays above the quick editor when you scroll. A left click on the global rose still opens the dedicated assistant.

With presentation mode off, the quick editor starts at one line and grows to three below the session list. Type while the agent works or a confirmation is pending. **Send message** stays disabled until the session is ready; nothing sends automatically. Click the field to focus it. Press Shift+Enter for a new line and Enter to send, or click **Send message**. Dot accepts up to 2048 bytes of plain text after trimming outer whitespace. A slash or shell command at the start of any line, even after indentation, blocks the whole message. The main draft and attachments stay untouched. Changes to backend, conversation, attachment, profile, model, provider or reasoning level invalidate the quick action. Pending queue edits and queued messages block sending. The runtime enforces authentication and permissions. A disconnected machine or stale inventory disables actions. A reported error directs you to the main session. Dot does not probe provider credentials to predict revocation.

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
| desktop shell.rs, DotSurface.tsx, Rose.tsx | GPUI window with 66-point visible disc, drag threshold, status rim, theme and local avatar. X11 geometry test measures shape, input and movement. | See [platform support](#platform-support) for docking, tray and shortcut. No animated lights or exact motion parity. Wayland controls stacking. The Windows region, Linux docking, tray and portal shortcut, and the macOS floating window, docking, menu bar item and hotkey need physical checks. |
| ChatSurface.tsx, Composer.tsx, bridge.ts history and switchAfterStop | Existing SessionView owns messages, profiles and models. Right-click and assistant tests use two independent RPC fixtures. Switching selection sends no abort. | Dot follows the loaded live timeline. History paging, memory management, provider settings and actual reauthentication remain in the main window. [Shared notes](gentle-dot-memory.md) use only the `gentle-dot` project in GPUI’s local Engram. This does not isolate existing session history or change independent memory tools. |
| bridge.ts, profiles.ts and supervisor | Existing link, remote lease, effective model, reasoning, profile and host approvals are checked. Session and inventory tests exercise replacement and disconnection. | No additional daemon, MCP proxy, mobile client or private login. Live revocation depends on host reporting. |
| voice.ts transcription and speech, Composer.tsx attachments | Desktop voice start, stop, cancel and final text on local models. Attachment checks and simulated dictation in app tests. | No remote speech service, live duplex, arbitrary multi-file upload or physical mic test. |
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
