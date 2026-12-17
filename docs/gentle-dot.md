# Gentle Dot

Configuration → General → Gentle Dot controls the extra GPUI window. Each launch starts with the main window only and presentation mode on. Choose **Both windows** or **Bubble only**. Move the window by dragging its rose. Toggle activity opens the inventory. Restore main window returns to the original workspace. Closing the compact window also requests restoration. The OS handles minimization and activation. If the compositor refuses focus, select Gentle Shell from the app switcher.

Presentation mode uses the bundled rose, generic labels and status only in the compact view. It removes session actions. It does not conceal other applications or redact the main window when you restore it. Turn presentation mode off before using your avatar or navigating to private sessions.

The rose in `crates/app/src/features/companion/rose.svg` is original artwork for this project under MIT. No network requests or third-party artwork are needed. Local PNG and JPEG files are limited to 2 MiB and 2048 pixels per side. Only a normalized PNG thumbnail is saved in the application data directory. Restore rose removes it.

## Ownership and actions

The existing workspace owns agent tabs. Dot has a weak reference and reads the same catalog as the Machines sidebar. App-managed agents include running command or WSL backends. Disconnected catalogs remain marked stale until a fresh list arrives. Viewing a row never attaches a session. Sleeping sessions have no actions.

**Open** navigates via the existing attach-only route. **Message** sends a single line of plain text (up to 2048 bytes) to an idle, attached session using its existing prompt path. It rejects slash and shell commands. The main composer and its attachments remain untouched. **Review request** shows the title and message of a pending confirmation. Yes and no answer that exact request through the normal session dialog. Cancel dismisses the card without responding. Use **Open** for other dialog types, attachments or mid-turn messages. Compact input is transient and cleared on mode changes. Switching backend, conversation or attachment invalidates the control. **Stop** requires a second click on the same attached turn. The normal session stop path handles the queue and draft. A changed attachment or turn invalidates confirmation. Quitting the app still uses its ordinary shutdown rules.

## Reproduce

Use a development machine with the [desktop prerequisites](development.md) and Python 3. Run from the repository root.

```sh
cargo fmt --all -- --check
node scripts/check-locales.mjs
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --no-fail-fast
cargo build --locked -p gentle-shell-gpui -p gentle-shell-server --features gentle-shell-gpui/driver
python3 scripts/gentle-dot-smoke.py --command
```

Build with the driver immediately before the smoke test. A subsequent default Cargo build or test can replace the desktop binary. On Windows use `python`. The smoke test launches the actual desktop with a fresh home, data directory and synthetic command backend. It checks both-window reuse, three minimize/restore cycles, private controls, an unconfirmed stop, a quick prompt, a declined confirmation, worker PID and draft delivery. Run on a graphical desktop or use the X11 command in CI. It never sends input to an existing desktop instance.

To test the resident server separately, omit `--command` on a host with working local IPC. A passing command-backend test does not establish that the server can create its socket. Verify each OS, window manager and display scale separately. CI on this fork must be enabled by its owner for push jobs to run.

## Verification on 2026-12-16

Rust sources at `be3582a1ed2d7946e8103e41ca4756a4dfd5c3e6`, Debian 13 x86_64, Rust 1.100.1, Xvfb 1600×1000, Openbox and Mesa software Vulkan. The final workflow and smoke script are included with this note.

- Desktop tests passed (1,871 passed, three ignored), including the synthetic stop test. The relay tests covering reattachment passed. Both desktop and server debug binaries built with the driver enabled for the desktop.
- The script above with `--command` observed main window 4294967297, reused window 4294967298 from Both in the first Bubble-only transition and created 12884901890 on the second cycle. The main window went from visible to hidden to visible twice. No session controls appeared in presentation mode. The second cycle armed Stop and restored without confirming. The composer returned the same unsent text. The isolated fixture recorded PID 135 for start, work, completion and one delivery of the draft.
- The workspace suite before the final controls and a separate checkout at `cc4e4317669fead5ebf16390b91060cb590aec59` had the same 172 server failures by name (2 server unit tests, 11 local tests, 155 server integration tests and 4 state-ownership tests). The resident server failed to bind its Unix socket with OS error 1 in this environment. These failures remain unresolved. The fixture above uses the supported command backend.
- The [first hosted run with the smoke test](https://github.com/Maicololiveras/gentle-shell-gpui/actions/runs/49938426498) passed on Ubuntu. Windows passed Clippy, tests and build, then failed to seed the draft. The command fixture now reports a POSIX home on all desktops. No physical display tests or Wayland run were verified here. This run did not exercise a real remote machine or a live provider.


## Integration verification

[Run 49940911583](https://github.com/Maicololiveras/gentle-shell-gpui/actions/runs/49940911583) at 4e91e02 passed Clippy, workspace tests, debug builds and the two-cycle driver smoke test on Windows, macOS 15 Intel and Ubuntu X11. It predates the quick prompt and confirmation controls. After merging upstream ddb60b82 the expanded three-cycle test passed locally on X11. The same process logged start, work, completion, one quick message, one declined confirmation and one delivery of the original draft.
