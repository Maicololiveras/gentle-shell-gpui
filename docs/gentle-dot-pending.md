# Gentle Dot: what is left before a release

> Older checklist, kept for its review notes. The current state is in [gentle-dot-estado.md](gentle-dot-estado.md).

Work in progress. Do not merge or ship this branch yet: the independent review is not approved.

## Included

Dot's own chat and sidebar entry, right-click menu, avatars and themes, docking on Windows, Linux and macOS, connectors with sign-in from Configuration, its own notes plus read-only global notes, and actions that need consent.

## Checked

| Check | Result |
| --- | --- |
| Full Windows and Linux suites on the previous revision | 3599 and 4033 passed, none failed |
| Extension tests on this revision | 52 passed |
| Linux: Dot, companion and backend tests on this revision | 125 passed |
| Linux: full suite, one revision earlier | Interrupted. 1 failure in `a_machine_that_no_longer_knows_this_computer_shows_refused`, which this branch does not change; it passed 5 of 5 repeats |
| Windows: full suite on this revision | Not run |
| macOS on this revision | Not run |

## Left to do, in order

1. **Run the full suites on Windows and Linux** on this exact revision.
2. **Finish the independent review.** The whole change is over the reviewer's size limit, so review it commit by commit (13). Only `feat(pi-rpc)` was reviewed, and it was rejected. The rejected fix recognized Dot's folder by name; this revision uses its exact location and has not been reviewed. Disclose both stopped reviews to the next reviewer.
3. **Run macOS.** Earlier results predate this integration.
4. **Try it by hand** with real accounts: left and right click on the rose, connectors, notes, revoking a permission while a request is open, and restarting the app.
5. **Open the pull request** once the steps above pass.

## Areas that need the closest look

- **History:** Dot's own chat must never send older messages to the model, even after a crash, an aborted task or a lost connection to the app.
- **Permissions:** if any connector is off for Dot, it cannot message or assign work to other agents. Turning it back on must not revive old requests.
- **Missing guard:** Dot's own chat must refuse to start if its extension is missing or outdated.
- **Backends:** Dot's own chat always runs on this computer, never in WSL.

## Known limits

- Optional recall can wait up to 130 seconds if Engram stalls. A shorter limit is worth adding.
- A lost and recovered connection during a server registration needs one more test.
- The live mailbox between sessions is not part of this branch.
- Commits are split by area for reading. Only the last one is known to build.
