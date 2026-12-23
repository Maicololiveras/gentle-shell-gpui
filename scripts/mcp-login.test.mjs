import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import test from 'node:test';
import { login } from '../crates/app/src/features/settings/mcp-login.mjs';

const url = 'https://mail.example.org/mcp';
const digest = createHash('sha256').update(url).digest('hex');

function fixture({ config = {}, challenge, denied = false } = {}) {
  const calls = [];
  const store = {};
  const settings = { clientId: 'fixture' };
  const entry = { name: 'mail', scope: 'global', config: { url, ...config } };
  const pi = {
    loadMcpConfig(options) {
      assert.equal(options.projectTrusted, false);
      return { servers: [entry], errors: [] };
    },
    McpOAuthCredentialStore: class {
      forServer(name, endpoint) {
        assert.deepEqual([name, endpoint], ['mail', url]);
        return store;
      }
    },
    McpServerConnection: class {
      constructor(options) {
        assert.equal(options.entry, entry);
        this.oauthUrl = entry.config.url;
      }
      oauthSettings() { return settings; }
      async getClient() {
        calls.push('list');
        if (challenge) {
          this.challenge = challenge;
          this.state = 'needs-auth';
          throw new Error('401');
        }
        return { tools: ['mail'] };
      }
      async reconnect() { calls.push('reconnect'); }
      async close() { calls.push('close'); }
    },
    async signInMcpServer(options) {
      calls.push('oauth');
      assert.equal(options.serverUrl, url);
      assert.equal(options.store, store);
      assert.equal(options.settings, settings);
      assert.equal(options.challenge, challenge);
      assert.ok(options.signal instanceof AbortSignal);
      options.prompt.showAuthorizationUrl(new URL('https://id.example.org/authorize'));
      if (denied) throw new Error('private provider error');
    },
    openBrowser(target) {
      assert.equal(target, 'https://id.example.org/authorize');
      calls.push('browser');
    },
  };
  return { calls, pi, entry, run: () => login(pi, 'mail', digest) };
}

test('public tools/list still requires explicit Pi OAuth and reconnect', async () => {
  const { calls, run } = fixture();
  await run();
  assert.deepEqual(calls, ['list', 'oauth', 'browser', 'reconnect', 'close']);
});

test('a challenge reaches Pi and denial never counts as a sign-in', async () => {
  const { calls, run } = fixture({ challenge: { scope: 'read' }, denied: true });
  await assert.rejects(run, /private provider error/);
  assert.deepEqual(calls, ['list', 'oauth', 'browser', 'close']);
});

test('project configuration cannot initiate global login', async () => {
  const { entry, calls, run } = fixture();
  entry.scope = 'project';
  await assert.rejects(run);
  assert.deepEqual(calls, []);
});

test('unsafe authorization URLs never reach the browser', async () => {
  for (const target of ['http://id.example.org', 'https://u:p@id.example.org']) {
    const { pi, calls, run } = fixture();
    pi.signInMcpServer = ({ prompt }) => prompt.showAuthorizationUrl(new URL(target));
    pi.openBrowser = () => calls.push('browser');
    await assert.rejects(run);
    assert.deepEqual(calls, ['list', 'close']);
  }
});

test('cancellation settles the redirect prompt and reconnect failure closes the client', async () => {
  const { pi, calls, run } = fixture();
  pi.signInMcpServer = async ({ prompt }) => {
    const controller = new AbortController();
    const pending = prompt.promptForRedirectUrl(controller.signal);
    controller.abort();
    await pending;
    await prompt.promptForRedirectUrl(controller.signal);
  };
  pi.McpServerConnection.prototype.reconnect = () => { throw new Error('offline'); };
  await assert.rejects(run, /offline/);
  assert.deepEqual(calls, ['list', 'close']);
});

test('reject changed, disabled and executable config before contacting a server', async () => {
  for (const config of [
    { url: 'https://other.example.org/mcp' }, { enabled: false }, { command: 'fixture' },
    { oauth: { clientSecret: '!fixture' } }, { headers: { Custom: '!fixture' } },
  ]) {
    const { calls, run } = fixture({ config });
    await assert.rejects(run);
    assert.deepEqual(calls, []);
  }
});
