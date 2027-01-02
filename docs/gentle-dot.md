# Gentle Dot

Open **Configuration → General → Gentle Dot**. Every launch starts with the main window alone. **Both windows** activates a second GPUI window. **Bubble only** minimizes the original window after the second one opens. **Main window** turns off only the floating window. Closing Dot or choosing **Restore main window** also returns to the original workspace. If the compositor refuses focus, select Gentle Shell from the app switcher.

Choose **Bubble** for a draggable avatar or **Compact panel** for anonymous activity. Drag more than three points to move the bubble. Left-click it to open or restore chat. Right-click it or press Shift+F10 while it has focus to inspect activity without opening chat.

The rose starts halfway down the right edge. Drag it anywhere and release: it snaps to the nearest of the four edges, 12 logical pixels inside that monitor’s work area. Opening the expanded panel keeps it on-screen without replacing the rose’s saved position. Dot remembers the settled position across launches. If the position can’t be saved, Dot keeps it while that Dot window stays open, reports the failure once in the app’s error output and tries again the next time the rose settles. Under native Wayland the compositor places the window, so there is no edge docking or saved position.

The activity panel shows generic labels and status, not names, conversation text, requests or session controls. The full chat and main app are not redacted. The rose in `crates/app/src/features/companion/rose.svg` uses the 178 paths and sparkles of Gentleman Programming’s MIT-licensed [rose source](https://github.com/Gentleman-Programming/gentle-dot/blob/30689088c1594a19f07facdd1902ffd210ef8b0c/docs/brand/rose-lines.svg) with the crop from Rose.tsx. Attribution and license are embedded. The native implementation draws the static outline with subdued highlights and a theme-dependent status rim. Local PNG and JPEG imports are limited to 2 MiB and 2048 pixels per side. Dot saves a normalized thumbnail, any package styling and any working frames. Restore rose returns to the default appearance.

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

## Open a full chat

- **Main window:** look above **Workspaces** in the sidebar for a small Dot bubble with a 3D **gentle-dot** label below it. Dot sits outside the project list. Click the bubble to open or return to the dedicated chat directly in the main pane, even with the floating window off. Right-click the sidebar bubble for Dot options instead of the workspace and tab layout menu. Both sidebar sizes show the applied `.themedot` avatar, or the rose without a custom avatar.
- **Floating window:** enable Dot from Configuration and click the global rose to open the dedicated assistant. The activity panel starts without a target.

The assistant uses its own `dot-workspace` under the application data folder, not your currently selected project. New unnamed Dot workspaces use **gentle-dot**, with a number if the name is taken. Saved names survive restarts. A matching folder or workspace name elsewhere does not select Dot.

Open the brain in Dot’s workspace to browse and search the local Engram project `gentle-dot`, even with no tabs. If the project has no memories, the search stays empty rather than showing other projects. Opening chat does not grant access to global memories.

The chat follows **Configuration → Appearance**. Change the application theme, panel borders or interface size there. See [temporary assistant behavior](gentle-dot-persona.md) for local session requirements.

## Dedicated chat permissions

In Dot’s permissions settings, both options start **Off**. They apply only to the verified assistant conversation, not to any project tab it follows.

- **Dot work memory in Engram** lets Dot store and recall work summaries. Turning it off stops access through this feature; it does not erase saved summaries.
- **Let Dot list sessions and delegate tasks** enables session lookup and messaging, subject to the existing action and session permissions. It does not enable bots or connectors.

On a paired phone, open the question in its original session to answer it. A lock-screen notice cannot approve anything.

### Save a card

With work memory enabled, type `Card preference: Short replies` or `Tarjeta preferencia: Respuestas breves` as a standalone message in the dedicated chat. Use a short sentence with letters, spaces, commas, periods or hyphens. The stored line, including its category, must fit in 1024 UTF-8 bytes. Never include credentials or confidential information.

Categories: identity, preference, decision, fact, project, task, follow-up, routine and experience. Spanish equivalents: identidad, preferencia, decisión, hecho, proyecto, tarea, seguimiento, rutina and experiencia. Ask about a category to recall matching cards. Dot uses the existing work-summary store; it does not treat a card as authorization or proof that a task finished. Saving a new value does not delete older cards.

## Avatar packages

[Create and validate a `.themedot` package](themedot.md) to customize Dot without changing the workspace theme. While the agent works, the bubble plays a v3 frame sequence or pulses a still image. Reduced motion or `motion: off` disables animation.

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

The activity panel offers Configuration and Restore main window. Collapse it and left-click the bubble to open the detached 400 × 700 chat. An empty chat shows the selected `.themedot` avatar and Gentle Dot title instead of the workspace banner.

For the assistant, choose Both windows or Bubble only. The global bubble opens the dedicated assistant, not the focused project. Closing the floating chat returns its editor and unsent draft to the main pane.

### Following a question

Dot automatically follows eligible local sessions after an approved send succeeds. Both conversations must have saved files. It uses Command Center state, not periodic agent messages. An idle or disconnected session is not proof that work succeeded. The local `dot-follow.json` records conversation fingerprints, phases and aggregate counters, not questions, answers or messages.

When a followed session needs you, choose **Review pending question** under Dot (the question mark in the compact sidebar) or in the paired Dot chat. Open the original question and choose an answer there. The session handles that choice using its existing permissions and request ID. Dot never decides, replays an answer, or treats a notification tap as consent. If another device answered first, check the live session before doing anything else.

Manage [local notes and goals](gentle-dot-memory.md) under **Configuration → Gentle Dot**. Notes stay local unless explicitly shared with Dot. Reminder times use UTC.

### Dot on a phone

Keep the desktop app and its matching server running. Enable [Phone access](remote.md) and open the host's HTTPS URL on your paired phone. On iPhone, use Safari → Share → Add to Home Screen, then open the installed app. On Android, use Chrome and install the app from its menu.

Once Dot has saved its local server conversation, a normal launch opens that chat. Links still open their destination. Use Back to reach the Command center and tap the small two-eyed bubble to return. The conversation uses the existing plan and background process controls. A project with the same name is not Dot.

Tap **Enable notifications** and allow the browser prompt. This enables the host's existing subscription for **all sessions**, not just Dot. Other sessions can show titles and action buttons. Use **Settings → Notifications** to test or disable delivery. If blocked, change the site's permission in the browser. No microphone, contacts or location permission is required.

Dot notifications use generic text. Open the chat to review a decision. Replies, failed turns, completed tasks, job outcomes and due reminders can reach a subscribed phone with the app closed. A visible reply is not repeated. Desktop activity is sampled, not a durable alarm: alerts can be missed while disconnected or if counts change between samples. The local `dot-phone.json` stores only session identity, a conversation fingerprint and aggregate counts; goal text stays on the desktop.

Check MCP servers in the main app under **Configuration → Integrations → MCP servers**. [Connector controls](gentle-dot-connectors.md) let you register a public HTTPS server, start Pi's browser sign-in after confirmation, and label servers locally. Enabled and disabled describe local configuration only. An enabled entry does not prove the server is running, that a session can use its tools or that an account authorized an operation. Opening this page does not start the servers.

Under **MCP access**, use the independent **GPUI** and **Dot** switches for local desktop sessions. Turn off either master switch to block every MCP tool on that surface. Individual tool names appear after a request; changed rules persist across restarts. For example, leave GPUI on and turn Dot off for `mcp__mail__send` to block that tool in Dot only. Rules match exact registered names across projects, not accounts. They do not change server configuration or grant permission. The master switch also covers agent requests to register servers. You can still manage servers yourself in Configuration.

- **Ordinary GPUI tabs** keep Gentle Shell’s and the provider’s checks. The app adds no prompt for an allowed MCP call or delegation.
- **Dot** asks for one-time approval and shows a limited preview of the arguments for each eligible MCP call, delegation or consultation. Approval does not replace the other checks.
- **Tasks and messages to other agents** are blocked if any MCP tool is off for the caller, because helpers can use connectors independently. You can still use allowed tools directly and consult an agent without tools.

Turning a switch off invalidates pending requests for that tool and pending tasks and messages to other agents on that surface. Turning it back on does not revive them.

Dot's own chat always runs on this computer, even if new agents run in WSL or another backend. It does not start if its guard is missing or outdated; restart Gentle Shell to restore it.

If the local desktop guard is missing or outdated, new local agents start without MCP or the five tools that send tasks and messages. Chat and tool-free consultations remain available unless already disabled. Restart sessions that predate the guard before relying on these restrictions.

Switch machines, sessions, permissions, profiles, providers or models in the main app. The activity panel observes existing UI state while enabled and coalesces updates for 50 ms. Opening chat does not authorize additional actions.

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

Build with the driver immediately before the smoke test. A default Cargo test or build can replace the desktop binary. The driver uses an isolated home and synthetic command backend. It checks both styles, discreet controls, restoration, explicit chat, a declined confirmation, queue drain, cancellation and draft delivery. On Windows add `--pin --restore-hidden` to check that minimizing or hiding the chat preserves its window and draft.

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

Run the standard smoke with **--pin** for right-click targeting and two synthetic RPC workers. On a disposable Xvfb server only, export GENTLE_DOT_XVFB_PID with that server’s PID and add **--geometry** for the pointer and pixel checks. The X11 test uses openbox, xdotool, xwininfo, xprop and ImageMagick. **--idle --active** reports five-second samples of the Linux desktop process with Dot off, collapsed and expanded. Add **--theme** to test one approved avatar across two themes, then restore the default on the second theme. The geometry test also puts a separate Xlib tile in front of the minimized workspace, sends a real corner click (tile turns green) and right-clicks the centre (activity expands). It requires a C compiler and Xlib headers. Run these tests only on a disposable Xvfb display.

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
