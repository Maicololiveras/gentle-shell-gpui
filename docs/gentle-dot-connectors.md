# Connect an MCP server

Open **Configuration → Gentle Dot** and choose **MCP servers** to register a server, **Connectors** to link a service label, or **MCP permissions** to change tool access. Each shortcut opens its section of **Configuration → Integrations → MCP servers** on the local desktop. This page uses the local Gentle Shell agent directory, not the GPUI data folder. A separate desktop window with its own data directory can still change the same MCP profile. Check the directory in the confirmation before proceeding.

The list comes first. It shows global profile entries, not a catalog of services and not a live connection test. Enabled local processes are started by Pi with the session, not by browser login. If the configuration is unreadable, fix it and refresh Settings before registering a server.

1. For an existing server, skip registration. For a new one, enter a unique name and the trusted server's **public MCP endpoint**. Use a plain HTTPS domain and path, not a service homepage, account sign-in URL, token or command. The form excludes credentials, query strings, fragments, custom ports and IP literals. The address is passed to Pi as a process argument. Registration does not test the server or authorize an account. Pi may automatically start enabled servers in new sessions.
2. Select **Register server** and review the details. GPUI checks the current profile for an existing definition, including disabled entries, before using Pi's `mcp add`. Do not edit this profile concurrently: Pi's add operation can replace a definition. The list refreshes after registration. Use the Configuration refresh button for external changes.
3. For an enabled HTTPS server supporting OAuth, select **Connect**, confirm, and authorize the intended account in the browser. Wait for sign-in confirmation in Configuration. HTTPS alone does not guarantee OAuth support. Local command servers use their own setup; configure those, removal and sign-out through the appropriate Pi tools. Removing a definition does not revoke provider access.
4. After a successful registration or sign-in in this app, the dedicated local Gentle Dot workspace checks for changes once a minute, even when its window is in the background. When Dot is ready and idle, it restarts its agent once for all pending changes and resumes the same chat. Other sessions (including chats opened in Dot) and changes made outside the app need a manual reload or a new session. Ask the agent to perform a read-only operation and check the result. A configured name, an authorization, and an actual successful tool call are different checks. A trusted project's server definition can override a global definition.

### Configure a service

Choose **Steps** (**Pasos**) on any connector row for setup instructions and troubleshooting. You can keep the guide open while filling in the form. Choose **Configure** on a service row to review its server name and HTTPS address. Or choose a server already in the list. If a service already has a server, review the old → new selection before confirming. The old server is not removed. A changed selection is not overwritten if it no longer matches what you reviewed. The local association is not a sign-in or access grant. Several services can share a server. Clearing an association does not remove it from Pi.

- Gmail, Google Calendar and Google Drive use the [Google Workspace MCP endpoints](https://developers.google.com/workspace/guides/configure-mcp-servers). Your administrator may need to enable the service and register an OAuth client. See [Use your own OAuth client](#use-your-own-oauth-client).
- For Outlook, OneDrive and Teams, use the Work IQ MCP address approved for your organization under [Microsoft 365 admin center → Agents → Tools](https://learn.microsoft.com/en-us/microsoft-agent-365/tooling-servers-overview). You can reuse that server for all three.
- [Slack](https://docs.slack.dev/ai/slack-mcp-server) requires an approved client and workspace access. A custom server requires its own trusted URL.

### Use your own OAuth client

Google's sign-in server does not register clients automatically, so **Connect** fails for Gmail, Google Calendar and Google Drive until the server has an OAuth client you created. Slack works the same way with a Slack app. The registration form has two optional fields for this: **OAuth client ID** and **OAuth client secret**. Leave both empty for any other server.

For Google:

1. In [Google Cloud Console](https://console.cloud.google.com/), select or create a project and configure its OAuth consent screen.
2. Under **APIs & Services → Library**, enable the MCP API for each service you will use (for example the Gmail MCP API and the Google Calendar MCP API), as described in [Configure the Google Workspace MCP servers](https://developers.google.com/workspace/guides/configure-mcp-servers).
3. Under **APIs & Services → Credentials**, create an **OAuth client ID** of type **Desktop app**. Pi receives the browser callback on this computer.
4. In GPUI, choose **Configure** on the Gmail, Google Calendar or Google Drive row, keep the suggested name and address, and paste the client ID and client secret. Select **Register server** and confirm.
5. Select **Connect** on the row, confirm, and authorize the account in the browser.

**Google 403 (`access_denied`) while the app is in testing:** In the Google Cloud project that owns the OAuth client, open **Google Auth Platform → Audience → Test users → Add users**. Add the exact email address you will use in the browser and save. If you do not manage the project, ask its owner to add you. Return to **Configuration → Integrations → MCP servers**, select **Connect** again and choose that same account. If access is still denied, check your organization’s policies with its administrator.

A tool list does not prove sign-in: Google can list tools without an account. If sign-in is not confirmed, check the selected server, OAuth client and profile in Configuration before retrying **Connect**.

The client ID uses letters, digits, dots, hyphens and underscores, starts with a letter, digit or underscore (Google IDs end in `.apps.googleusercontent.com`). Surrounding spaces are removed from both fields. The secret can be the value itself or `${NAME}`, which Pi reads from the environment variable `NAME` (capital letters, digits and underscores) when it signs in; GPUI rejects any other `$`, any value starting with `!`, so it never runs a command, and any value starting with `-`, which Pi would read as an option. The secret field is masked, and both OAuth fields are cleared when the registration attempt ends, whether you confirm or cancel. The confirmation shows the client ID and `Secret: configured`, never the secret. GPUI passes both values to Pi's `mcp add` as separate process arguments, not through a shell. Pi stores them in the profile's `mcp.json` under `oauth`.

A literal secret is briefly visible to other local processes on the `pi mcp add` command line while it runs, and it stays in plain text in `mcp.json`. `${NAME}` avoids both: only the variable name is passed and saved. Agents cannot provide these fields.

### Request registration from chat

In a local GPUI or Gentle Dot chat, ask the agent to register a named public HTTPS MCP endpoint. The `gentle_register_mcp` tool requests confirmation in the desktop app. Review the URL and profile before approving: a new server can provide tools to subsequent sessions. Never put credentials in a message. This action cannot sign in, supply a command or select a different profile.

The GPUI and Dot switches restrict tools by their exact registered names, independently of labels. They do not override Pi or provider checks. Dot asks for confirmation on each eligible call. A tool appears after its first request. Use the master switch before the first request to prevent access on either surface.
