# Dot memory and goals

In **Settings → Gentle Dot → Memory and goals**, write a note and select **Save locally**. This also stops sharing any previous note. To erase the note, clear the field and save locally. Unsaved edits do not replace the saved note.

**Share with Dot via Engram** writes only the current note (up to 4096 UTF-8 bytes) to GPUI’s local Engram. The project is always `gentle-dot`, scope `project`, topic `gentle-dot/shared-note`. No workspace project, chat history, goals or other notebook fields are sent. Previously saved notes stay local until explicitly shared again. Keep Settings open and the note unchanged until the save finishes. If confirmation fails, sharing stays off even though Engram may have received the write.

**Stop sharing** revokes approval for future Dot requests without deleting the local note or Engram’s copy. To replace the shared text, stop sharing, edit, then share again. Revocation cannot recall requests already sent. Anyone with access to that Engram project may be able to read its copy, including through Engram’s own sync settings. Do not put secrets in the note.

For each authorized Dot turn, the app checks that Engram still has exactly the approved text. If Engram is unavailable, slow, missing the note or returns different text, Dot omits the note; there is **no local fallback**. Ordinary chats do not use it. Local approval and the active persona must still match after the background check.

The [Engram HTTP API](https://github.com/Gentleman-Programming/engram/blob/main/DOCS.md) must advertise isolated session registration on `/health`. Sharing uses an isolated project-owned session (`POST /sessions`), `POST /observations` with prompt capture disabled, and a scoped `/search` for the `Gentle Dot` preference. The type filter keeps newer task summaries out of the 40-result note check. GPUI still requires one exact project, scope, topic and text match. Dot uses GPUI’s loopback Engram connection, never a remote folder’s relay. It does not start or reconfigure Engram.

## Automatic task memory

Only the dedicated global **gentle-dot** assistant uses task memory. A converted chat, another tab in the same folder, a similarly named folder, or a remote agent does not qualify. Privacy mode blocks both recall and new saves. **Stop sharing** applies to the editable note, not task summaries.

For a completed task, the extension can send a short summary such as `Configuré: conectores gmail outlook gentle dot` (at most 1024 UTF-8 bytes). It does not send the transcript to this endpoint. GPUI rejects invalid text and common secret markers. Engram stores these as `discovery` observations titled **Gentle Dot task** under `gentle-dot/task/<summary digest>` in the same isolated project and session. Identical summaries reuse a topic. Access and sync considerations for the shared note also apply to these records.

For recall, the extension sends only keywords (at most 240 UTF-8 bytes). GPUI first checks up to 12 results in `gentle-dot` and returns at most three distinct task summaries, never the shared note. Keyword searches match whole words and treat `bot` and `bots` as equivalent. For retrospective questions such as “¿Qué hicimos ayer?”, the reserved query `recent` requests the newest observations instead of matching a keyword. Results include the Engram update date (or creation date) when available. This is a bounded recent list, not a complete history of a given day.

**Not available in Dot's own chat today:** recall stays inside `gentle-dot`. The code can also search global notes, as follows. Only when a keyword search in `gentle-dot` succeeds but finds no match may Dot read relevant observations explicitly marked `scope=global` in GPUI’s local Engram. This fallback never runs for `recent` or on errors. Dot saves only to `gentle-dot`. The memory browser and manual note sharing remain limited to that project.

These are internal desktop requests, not model tools. A disconnected requester, changed session or unavailable Engram can prevent a save or recall; a write already dispatched cannot be recalled. Dot does not retry uncertain writes.

## Goals

Add a goal with an optional reminder, for example `2026-09-14 16:30` **UTC**. Once due, an open goal stays marked until completed or deleted. Reopening it restores its original reminder. The discreet bubble, always on in the app, hides the due indicators. Otherwise the orb shows a warning edge and the quick panel's Settings button shows a due count. Goal titles remain in Settings. These indicators are not system alarms or bot jobs. With [phone notifications](gentle-dot.md#dot-on-a-phone) enabled, an increase in the due count can trigger a generic Web Push reminder. No goal text is sent.

Notes, consent and goals are stored as plain JSON in `gentle-dot-memory.json` under the app data directory, separate from project files and conversation history. An isolated app data directory gets a separate notebook, **not** a separate Engram. For testing, also point the app at a disposable loopback Engram.
