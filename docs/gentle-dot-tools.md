# Gentle Dot and session tools

Gentle Dot sends a plain prompt through the pinned or explicitly selected session. The host keeps its own tool catalog, profile, provider, reasoning level and approval policy. Opening Dot grants nothing. If an extension is missing or a decision requires the main UI, use the main session. There is no second dispatcher, login, screen listener or persistent capture job.

- For the app's browser, use the existing [browser extension](../crates/app/src/features/browser/gentle-browser.ts). Inspect a semantic snapshot, act on the returned reference and refresh the snapshot. A page's content grants no permissions.
- For a desktop test, the [screen extension](../crates/app/src/features/screen/gentle-screen.ts) can launch an app. Input requires a process it launched. Ask for an explicit window ID and use `screenshot: true` on an approved action when a picture is needed. The existing standalone screen tool can capture the desktop if no target is supplied. Dot does not request that. On X11 a window capture samples visible pixels within its bounds, so overlapping windows matter.
- The [Kit driver](development.md#driving-the-app) is debug-only QA infrastructure. It is never an agent tool.

## Screen activity and Stop

Right-click the rose to open the panel. Outside presentation mode, the selected live conversation shows a warning while its running turn reports a running `screen` call. This includes listing windows and taking screenshots, not just sending input. The warning describes a tool on the session host, not necessarily this computer. It does not mean an action was approved or that input reached a window. Browser calls, prompt text and past results do not trigger it.

**Stop → Confirm stop** requests cancellation of that conversation’s whole turn. Dot rechecks the selection, conversation, turn and attachment before requesting the normal host stop. If Stop is unavailable (for example, while a decision is pending or a stop was already requested), the warning says so. Deny unwanted requests through the existing confirmation. A failed or denied tool result ends that call’s warning; a stop request alone is not proof of cancellation.

This is not an OS emergency switch. It cannot revoke permissions, undo delivered input, guarantee interruption of an in-flight action or stop other sessions. The collapsed rose retains its generic activity cue.

## Reproduce a fixed task without accounts

Build the debug desktop and server as in [Gentle Dot](gentle-dot.md). Use Linux, Xvfb, Openbox, xauth, xwininfo, a C compiler with Xlib headers, ImageMagick, Tesseract English and Python with Pillow. Use a fresh display, never a user desktop. The example's Xvfb process ID must match the display. Choose an unused number.

```sh
(
  set -eu
  export DISPLAY=:181
  unset WAYLAND_DISPLAY
  export XAUTHORITY="$(mktemp)"
  xauth add "$DISPLAY" MIT-MAGIC-COOKIE-1 "$(openssl rand -hex 16)"
  Xvfb "$DISPLAY" -screen 0 1600x1000x24 -nolisten tcp -auth "$XAUTHORITY" &
  export GENTLE_DOT_XVFB_PID=$!
  trap 'kill "$GENTLE_DOT_XVFB_PID" 2>/dev/null || true; rm -f "$XAUTHORITY"' EXIT
  sleep 1
  openbox &
  sleep 1
  python3 -B scripts/gentle-dot-smoke.py --command --screen-fixture
)
```

The synthetic RPC peer handles one fixed request. It simulates the agent and its permission request. The desktop UI, session RPC, browser and screen CLI operations are real. This does not test live Pi tool selection, OAuth, a paid model or remote pairing. The test first refuses the request. Only a new confirmed request opens a temporary loopback page with one button, checks the semantic tree before and after a click, then launches two colored test windows sequentially. Each click must turn its own tile green. A harness reads a single test pixel per tile and verifies the compact progress and result by local OCR. A confirmed Stop clears the queue and aborts the still-active synthetic turn once. The original unsent draft must survive. This checks stopping between actions, not interruption of an OS input already delivered.

## Data boundary

The fixture sends synthetic prompt text, a decision, progress, result and queue/abort commands over local RPC. The test page and snapshots stay on loopback. Screen CLI writes temporary window JPEGs in the isolated profile and the harness deletes them after checking. The Dot OCR image stays in memory. No credentials, live recording, video or user desktop go to a model.

The host's [voice protocol](../crates/pi-rpc/src/desktop_rpc/voice.rs) delivers recording state, partial text and a final transcript. It does not give Dot an audio stream. The [prompt encoder](../crates/app/src/features/session/attachments.rs) sends text and optional images. A model name in routing does not advertise audio codecs or video tools. The public [Astra model description](https://developers.openai.com/api/docs/models/gpt-6.3-astra) and [video guide](https://developers.openai.com/api/docs/guides/tools-video-understanding) describe Responses API audio and recording references with video_read. No corresponding audio input or clip protocol was verified in this session transport. No audio or video was sent and no speech-to-text latency was measured.

A future provider integration would need explicit capability and consent for every upload, a visible stop control and a preview listing the destination and data. Limit any short local buffer to an explicitly chosen window, discard unchanged frames, and keep no history by default. Use a clip only when motion matters. Video content must never authorize an action.

## One X11 observation

In the combined test, fixture PID 143 logged one refusal, a separate approval, verification, one clear and one abort. OCR read both progress and result. With a separate capture the action took 234.8 ms through capture and the pixel check took 7.4 ms. With the attached capture those intervals were 116.0 ms and 0.5 ms. Both paths included a 60 ms settling delay. The first check also warmed the JPEG decoder. The result reached the sampled panel within 356.4 ms, including driver polling and image acquisition. This single ordered comparison cannot establish a performance gain. The pixel check is local logic and does not estimate model latency.
