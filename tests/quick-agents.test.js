import test from 'node:test';
import assert from 'node:assert/strict';
import { defaultPreferences, validatePreferences } from '../src/desktop/preferences.ts';
import { openAgentApp } from '../src/desktop/host.ts';

test('quick Agent defaults cover Codex, WorkBuddy, and DSH', () => {
  assert.deepEqual(defaultPreferences().quickAgents, ['codex', 'workbuddy', 'dsh']);
  assert.equal(defaultPreferences().avatarSlot, 0);
  assert.equal(defaultPreferences().trayIcon, 'bird');
  assert.equal(defaultPreferences().trayShowRunning, true);
  assert.equal(defaultPreferences().trayShowDone, true);
  assert.equal(defaultPreferences().windowOpacity, 100);
  assert.equal(defaultPreferences().avatarImage, '');
  assert.equal(validatePreferences({ ...defaultPreferences(), avatarImage: 'data:image/png;base64,AAAA' }).avatarImage, 'data:image/png;base64,AAAA');
  assert.throws(() => validatePreferences({ ...defaultPreferences(), avatarImage: 'javascript:alert(1)' }));
  assert.throws(() => validatePreferences({ ...defaultPreferences(), avatarImage: `data:image/png;base64,${'A'.repeat(400_000)}` }));
  const legacy = validatePreferences({ avatarStyle: 'animal', visibleCount: 8, animation: true, size: 'small' });
  assert.deepEqual(legacy.quickAgents, ['codex', 'workbuddy', 'dsh']);
  assert.equal(legacy.trayIcon, 'bird');
  assert.equal(legacy.trayShowRunning, true);
  assert.equal(legacy.trayShowDone, true);
  assert.equal(legacy.windowOpacity, 100);
  assert.equal(legacy.avatarSlot, 0);
  assert.equal(validatePreferences({ ...defaultPreferences(), trayIcon: 'agent-hub' }).trayIcon, 'bird');
  assert.equal(validatePreferences({ ...defaultPreferences(), avatarSlot: 9 }).avatarSlot, 9);
  assert.throws(() => validatePreferences({ ...defaultPreferences(), avatarSlot: 10 }));
});

test('quick Agent preferences reject duplicates and unknown clients', () => {
  const base = defaultPreferences();
  assert.throws(() => validatePreferences({ ...base, quickAgents: ['codex', 'codex'] }));
  assert.throws(() => validatePreferences({ ...base, quickAgents: ['codex', 'unknown'] }));
  assert.throws(() => validatePreferences({ ...base, trayIcon: 'unknown' }));
  assert.throws(() => validatePreferences({ ...base, trayShowRunning: 1 }));
  assert.throws(() => validatePreferences({ ...base, windowOpacity: 54 }));
  assert.throws(() => validatePreferences({ ...base, windowOpacity: 101 }));
  assert.equal(validatePreferences({ ...base, windowOpacity: 70 }).windowOpacity, 70);
  assert.deepEqual(validatePreferences({ ...base, quickAgents: ['dsh', 'codex'] }).quickAgents, ['dsh', 'codex']);
});

test('quick Agent buttons use the allowlisted native desktop command', async t => {
  const calls = [];
  globalThis.window = { parent: { __AGENT_STUDIO_EMBED_HOST__: { desktop: true, invoke: async (command, args) => {
    calls.push({ command, args });
  } } } };
  t.after(() => { delete globalThis.window; });
  await openAgentApp('workbuddy');
  assert.deepEqual(calls, [{
    command: 'plugin:agent-studio|open_agent_app',
    args: { source: 'workbuddy' },
  }]);
});
