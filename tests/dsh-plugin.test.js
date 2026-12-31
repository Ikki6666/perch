import test from 'node:test';
import assert from 'node:assert/strict';
import { hostContext, normalize } from '../dsh-plugin/index.js';

const session = { id: 'dsh-real-shape', header: { cwd: '/tmp/project' } };

test('DSH observer maps documented turn, approval, and question events', () => {
  const started = normalize(session, { type: 'turn/start', data: { turn: 4 } }, 1000);
  assert.deepEqual(started, [{
    source: 'dsh',
    sessionId: 'dsh-real-shape',
    cwd: '/tmp/project',
    title: '',
    roundId: 'turn:4',
    ts: 1000,
    type: 'start',
  }]);

  const approval = normalize(session, {
    type: 'approval/asked',
    data: { id: 'approval-1', toolName: 'bash', reason: '需要运行命令' },
  }, 1001)[0];
  assert.equal(approval.type, 'wait');
  assert.equal(approval.tool, 'bash');
  assert.equal(approval.callId, 'approval-1');

  const decided = normalize(session, {
    type: 'approval/decided',
    data: { id: 'approval-1', outcome: 'allowed-once' },
  }, 1002)[0];
  assert.equal(decided.type, 'resolve');
  assert.equal(decided.callId, 'approval-1');

  const question = normalize(session, {
    type: 'tool/call',
    data: { turn: 4, callId: 'q1', name: 'ask_user_question', arguments: '{"questions":[{"question":"继续吗？"}]}' },
  }, 1003)[0];
  assert.equal(question.type, 'wait');
  assert.equal(question.text, '继续吗？');

  const finished = normalize(session, {
    type: 'turn/end',
    data: { turn: 4, reason: { kind: 'completed' } },
  }, 1004)[0];
  assert.equal(finished.type, 'end');
  assert.equal(finished.status, 'done');
});

test('DSH observer ignores subagents and unknown future events', () => {
  assert.deepEqual(normalize({ id: 'child', header: { origin: 'subagent' } }, { type: 'turn/start', data: { turn: 1 } }), []);
  assert.deepEqual(normalize(session, { type: 'future/event', data: {} }), []);
});

test('DSH observer carries only terminal identity fields to the local spool', () => {
  assert.deepEqual(
    hostContext({
      TERM_PROGRAM: 'WarpTerminal',
      __CFBundleIdentifier: 'dev.warp.Warp-Stable',
      TMUX: '/tmp/tmux-501/default,2,0',
      TMUX_PANE: '%9',
      API_KEY: 'must-not-leak',
    }),
    {
      TERM_PROGRAM: 'WarpTerminal',
      __CFBundleIdentifier: 'dev.warp.Warp-Stable',
      TMUX: '/tmp/tmux-501/default,2,0',
      TMUX_PANE: '%9',
    },
  );
  assert.deepEqual(hostContext({ __CFBundleIdentifier: 'com.deepseek.dsh' }), {
    __CFBundleIdentifier: 'com.deepseek.dsh',
  });
});
