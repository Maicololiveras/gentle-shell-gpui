import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

const script = readFileSync(new URL('../sw.js', import.meta.url), 'utf8');
const scope = 'https://phone.example/shell/';
const session = { machine: 'home PC', session: 'one/two' };
const url = `${scope}#/s/home%20PC/one%2Ftwo`;

function worker(windows = []) {
  const handlers = {};
  const notices = [], opened = [], requests = [];
  const self = {
    location: new URL('sw.js', scope),
    addEventListener(type, callback) { handlers[type] = callback; },
    clients: {
      matchAll: async () => windows,
      openWindow: async (href) => opened.push(href),
    },
    registration: { showNotification: async (title, options) => notices.push({ title, ...options }) },
  };
  vm.runInNewContext(script, { self, URL, fetch: async (href) => requests.push(href) });
  function dispatch(type, event) {
    let work;
    handlers[type]({ ...event, waitUntil(promise) { work = promise; } });
    assert.ok(work);
    return work;
  }
  return {
    notices, opened, requests,
    push: (payload) => dispatch('push', { data: { json: () => payload } }),
    click: (data, action = '') => dispatch('notificationclick', { action, notification: { data, close() {} } }),
  };
}

const privatePayload = { dot: true, ...session, title: 'private task', body: 'private message', confirm: true, question: 'private id' };

test('Dot shows only fixed status text and never exposes approvals on the lock screen', async () => {
  const w = worker();
  const messages = {
    waiting: 'A request needs your approval.', error: 'A task failed.', idle: 'A task finished.',
    job_done: 'A job finished.', job_failed: 'A job failed.', reply: 'You have a new reply.',
    reminder: 'A reminder is due.', unknown: 'Open Dot to see what changed.',
    question: 'A session needs your answer.',
  };
  for (const [state, body] of Object.entries(messages)) {
    await w.push({ ...privatePayload, state });
    const notice = w.notices.at(-1);
    assert.equal(notice.title, 'Gentle Dot');
    assert.equal(notice.body, body);
    assert.equal(notice.actions.length, 0);
    assert.equal(notice.requireInteraction, state === 'waiting' || state === 'question');
    assert.doesNotMatch(JSON.stringify(notice), /private/);
    assert.equal(notice.data.dot, true);
    assert.equal(notice.data.session, session.session);
  }
  assert.equal(new Set(w.notices.map(n => n.tag)).size, w.notices.length);
  await w.click(privatePayload, 'approve');
  assert.deepEqual(w.requests, []);
  assert.deepEqual(w.opened, [url]);
});

test('a focused Dot conversation suppresses replies, but not due reminders or approvals', async () => {
  const w = worker([{ url, focused: true, visibilityState: 'visible' }]);
  for (const state of ['reply', 'reminder', 'waiting']) await w.push({ ...privatePayload, state });
  assert.deepEqual(w.notices.map(n => n.body), ['A reminder is due.', 'A request needs your approval.']);
});

test('a closed or background phone can open the exact paired session', async () => {
  const w = worker([{ url, focused: false, visibilityState: 'hidden', async focus() {}, async navigate(href) { w.opened.push(href); } }]);
  await w.push({ ...privatePayload, state: 'reply' });
  await w.click(w.notices[0].data);
  assert.deepEqual(w.opened, [url]);
});

test('ordinary session notifications keep their existing text and confirmation buttons', async () => {
  const w = worker();
  await w.push({ ...privatePayload, dot: false, state: 'waiting' });
  assert.equal(w.notices[0].title, 'private task');
  assert.equal(w.notices[0].body, 'private message');
  assert.deepEqual(Array.from(w.notices[0].actions, a => a.action), ['approve', 'deny']);
});
