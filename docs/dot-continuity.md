# Gentle Dot on Windows

Choose **Gentle Dot** in the command palette with the local backend selected. Switching projects leaves Dot’s conversation and unsent draft in its own editor. Drafts are not recovered after restart.

Before the first saved message, only the original live editor can be verified. After a restart, Dot requires a unique matching agent tab in its workspace, a matching session file and bookmark, and, for a server-managed tab, a current local server listing for that conversation. If verification fails, the command reports an error instead of using the focused project.

## Check in an [isolated instance](development.md#isolated-testing) with a disposable agent profile

1. On first run, complete the normal welcome. With setup complete, launch without saved workspaces, a folder or a prompt. Check that the Command center opens without a folder prompt and no Dot workspace exists. Open Gentle Dot, send a test message, wait for it to save and leave a second message unsent.
2. Switch projects, leave a different draft, then open Gentle Dot. Check the original message and both editors’ respective drafts. Restart normally, wait for the local server to connect, and verify the saved Dot conversation, not just the title.
3. With the test app closed, replace its disposable `dot-assistant.json` with invalid JSON. Reopen a project and invoke Gentle Dot. Expect an error and no conversation change or send.
