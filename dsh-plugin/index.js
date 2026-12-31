import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export const name = 'agent-hub-dsh-observer';
export const inject = [];

const SPOOL_LIMIT = 4 * 1024 * 1024;
const titles = new Map();
const HOST_KEYS = [
  'TERM_PROGRAM',
  '__CFBundleIdentifier',
  'TERM_SESSION_ID',
  'ITERM_SESSION_ID',
  'TMUX',
  'TMUX_PANE',
  'KITTY_WINDOW_ID',
  'KITTY_LISTEN_ON',
  'WEZTERM_PANE',
  'GHOSTTY_RESOURCES_DIR',
  'VSCODE_PID',
  'VSCODE_IPC_HOOK_CLI',
  'WARP_IS_LOCAL_SHELL_SESSION',
  'CMUX_SURFACE_ID',
  'ZELLIJ',
  'ZELLIJ_PANE_ID',
  'ZELLIJ_SESSION_NAME',
  'ORCA_TERMINAL_HANDLE',
  'ORCA_WORKTREE_ID',
];

/** Only the fields needed to distinguish a CLI terminal from the desktop app. */
export function hostContext(env = process.env) {
  const host = {};
  for (const key of HOST_KEYS) {
    const raw = env?.[key];
    if (typeof raw !== 'string') continue;
    const value = raw.replace(/[\u0000-\u001f\u007f]/g, '').trim().slice(0, 512);
    if (value) host[key] = value;
  }
  return host;
}

function base(session, ts) {
  return {
    source: 'dsh',
    sessionId: String(session.id || ''),
    cwd: String(session.header?.cwd || ''),
    title: titles.get(String(session.id || '')) || '',
    roundId: '',
    ts,
  };
}

function round(session, turn) {
  return Number.isFinite(Number(turn)) && Number(turn) > 0
    ? `turn:${Number(turn)}`
    : `observed:${String(session.id || '')}`;
}

/**
 * Pure projection from DSH's documented SessionEvent vocabulary to Perch's
 * existing lifecycle events. A malformed or future event is ignored.
 */
export function normalize(session, event, ts = Date.now()) {
  if (!session?.id || session.header?.origin === 'subagent' || session.header?.origin === 'side') return [];
  const data = event?.data || {};
  const result = base(session, ts);
  const attachRound = turn => ({ ...result, roundId: round(session, turn ?? data.turn) });
  switch (event?.type) {
    case 'session/title':
      if (typeof data.title === 'string' && data.title.trim()) titles.set(String(session.id), data.title.trim().slice(0, 240));
      return [{ ...attachRound(), type: 'meta' }];
    case 'turn/start':
      return [{ ...attachRound(data.turn), type: 'start' }];
    case 'turn/end': {
      const kind = String(data.reason?.kind || 'completed');
      const status = /error|fail/i.test(kind) ? 'error' : /abort|cancel|interrupt/i.test(kind) ? 'aborted' : 'done';
      return [{ ...attachRound(data.turn), type: 'end', status }];
    }
    case 'approval/asked':
      return [{
        ...attachRound(),
        type: 'wait',
        callId: String(data.id || data.callId || `${ts}:approval`),
        tool: String(data.toolName || 'approval'),
        text: String(data.reason || `等待审批 ${data.toolName || '工具调用'}`).slice(0, 500),
      }];
    case 'approval/decided':
      return [{ ...attachRound(), type: 'resolve', callId: String(data.id || '') }].filter(item => item.callId);
    case 'tool/call':
      if (String(data.name || '') !== 'ask_user_question') return [];
      return [{
        ...attachRound(),
        type: 'wait',
        callId: String(data.callId || ''),
        tool: 'ask_user_question',
        text: questionText(data.arguments),
      }].filter(item => item.callId);
    case 'tool/result': {
      const callId = String(data.message?.id || data.message?.toolCallId || data.callId || '');
      return callId ? [{ ...attachRound(), type: 'resolve', callId }] : [];
    }
    case 'user/message':
      if (data.source?.kind !== 'user-question-reply' || !data.source.callId) return [];
      return [{ ...attachRound(), type: 'resolve', callId: String(data.source.callId) }];
    default:
      return [];
  }
}

function questionText(raw) {
  try {
    const parsed = JSON.parse(String(raw || '{}'));
    const first = parsed.questions?.find(item => item.question || item.title);
    return String(first?.question || first?.title || '等待你的回复').slice(0, 500);
  } catch {
    return '等待你的回复';
  }
}

function append(events) {
  if (!events.length) return;
  try {
    const dir = path.join(os.homedir(), '.agent-hub');
    fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
    const file = path.join(dir, 'dsh-events.jsonl');
    try {
      if (fs.statSync(file).size >= SPOOL_LIMIT) fs.renameSync(file, `${file}.1`);
    } catch {}
    fs.appendFileSync(file, events.map(item => JSON.stringify(item)).join('\n') + '\n', { mode: 0o600 });
  } catch {
    // Observation must never disturb DSH. Fail closed and keep DSH running.
  }
}

export function apply(ctx) {
  ctx.on('session/event', (session, event) => {
    try {
      const host = hostContext();
      const observed = normalize(session, event);
      append(Object.keys(host).length ? observed.map(item => ({ ...item, host })) : observed);
    } catch {
      // Listener containment: never turn a monitor failure into an agent failure.
    }
  });
}
