import test from 'node:test';
import assert from 'node:assert/strict';
import { openSessionAndDismiss } from '../src/desktop/session-actions.ts';

const session = (status, source = 'workbuddy') => ({
  id: `${source}:session-1`,
  source,
  sessionId: 'session-1',
  roundId: 'round-1',
  status,
});

test('completed task opens first, then closes exactly that round', async () => {
  const calls = [];
  const result = await openSessionAndDismiss(
    session('done'),
    async url => { calls.push(['open', url]); },
    async (...args) => { calls.push(['close', ...args]); return true; },
  );
  assert.equal(result, 'opened-and-closed');
  assert.deepEqual(calls, [
    ['open', 'workbuddy://chat/session-1'],
    ['close', 'workbuddy', 'session-1', 'round-1'],
  ]);
});

test('running task opens without dismissing its round', async () => {
  const calls = [];
  const result = await openSessionAndDismiss(
    session('running'),
    async url => { calls.push(['open', url]); },
    async () => { calls.push(['close']); return true; },
  );
  assert.equal(result, 'opened');
  assert.deepEqual(calls, [['open', 'workbuddy://chat/session-1']]);
});

test('a round shown as completed after abort is also dismissed', async () => {
  let closed = false;
  const result = await openSessionAndDismiss(
    session('aborted'),
    () => {},
    async (...args) => {
      closed = args.join('/') === 'workbuddy/session-1/round-1';
      return true;
    },
  );
  assert.equal(result, 'opened-and-closed');
  assert.equal(closed, true);
});

test('failed navigation keeps the completed card monitored', async () => {
  let closed = false;
  const result = await openSessionAndDismiss(
    session('done'),
    async () => { throw Error('cannot open'); },
    async () => { closed = true; return true; },
  );
  assert.equal(result, 'open-failed');
  assert.equal(closed, false);
});

test('close failure is reported separately after a successful navigation', async () => {
  assert.equal(await openSessionAndDismiss(session('done'), () => {}, async () => false), 'opened-close-rejected');
  assert.equal(await openSessionAndDismiss(session('done'), () => {}, async () => { throw Error('offline'); }), 'opened-close-failed');
});

test('CLI sessions resume without a URL deep link', async () => {
  let opened = false;
  const cli = {...session('running', 'pi'), cwd: '/Users/test/project'};
  const result = await openSessionAndDismiss(cli, url => {
    opened = url === null;
  });
  assert.equal(result, 'opened');
  assert.equal(opened, true);
  assert.equal(await openSessionAndDismiss({...cli, cwd: ''}, () => {}), 'no-link');
});
