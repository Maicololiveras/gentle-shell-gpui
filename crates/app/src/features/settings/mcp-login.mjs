import { createHash } from 'node:crypto';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// Embedded by connection.rs. cwd is the selected bundle's Pi package, never
// a project. Only the server name and the confirmed endpoint digest cross argv.
async function main() {
  process.exitCode = 1;
  const load = file => import(pathToFileURL(resolve('dist', file)).href);
  const { getAgentDir } = await load('config.js');
  if (resolve(getAgentDir()) !== resolve(process.env.PI_CODING_AGENT_DIR)) return;
  const { loadMcpConfig } = await load('extensions/mcp/config.js');
  const runtime = await load('extensions/mcp/runtime.js');
  const { openBrowser } = await load('utils/open-browser.js');
  const [, name, digest] = process.argv;
  await login({ ...runtime, loadMcpConfig, openBrowser }, name, digest);
  process.exitCode = 0;
}

export async function login(pi, name, digest) {
  const agentDir = process.env.PI_CODING_AGENT_DIR;
  const cwd = process.cwd();
  const { servers, errors } = pi.loadMcpConfig({ agentDir, cwd, projectTrusted: false });
  const entry = servers.find(server => server.name === name && server.scope === 'global');
  const config = entry?.config;
  if (errors.length || !config || config.enabled === false || 'command' in config ||
      createHash('sha256').update(config.url).digest('hex') !== digest ||
      [config.oauth?.clientSecret, ...Object.values(config.headers ?? {})]
        .some(value => value?.trimStart().startsWith('!'))) {
    throw new Error();
  }
  const credentials = new pi.McpOAuthCredentialStore();
  const connection = new pi.McpServerConnection({
    entry, cwd, credentials, createTransport: pi.createDefaultTransport, onTools() {},
  });
  try {
    const serverUrl = connection.oauthUrl;
    if (!serverUrl || serverUrl !== config.url) throw new Error();
    try {
      // Capture a 401 challenge, but public tools/list is not proof of login.
      await connection.getClient();
    } catch (error) {
      if (connection.state !== 'needs-auth') throw error;
    }
    await pi.signInMcpServer({
      serverUrl,
      store: credentials.forServer(name, serverUrl),
      settings: connection.oauthSettings(),
      challenge: connection.challenge,
      signal: AbortSignal.timeout(300_000),
      prompt: {
        showAuthorizationUrl(url) {
          if (url.protocol !== 'https:' || url.username || url.password) throw new Error();
          pi.openBrowser(url.href);
        },
        async promptForRedirectUrl(signal) {
          if (!signal.aborted) {
            await new Promise(resolve => signal.addEventListener('abort', resolve, { once: true }));
          }
        },
      },
    });
    connection.challenge = undefined;
    await connection.reconnect();
  } finally {
    await connection.close();
  }
}
