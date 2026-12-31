import fs from 'node:fs/promises';
import path from 'node:path';

function val(rows, name) {
  return rows?.[name]?.val;
}

function sessionId(file) {
  return path.basename(file, '.json').replace(/^session-/, '');
}

function parseProjection(file, value, bytes, stat) {
  if (value?.version !== 1 || !value.record) return null;
  const rows = value.record.rows || {};
  const boundary = val(rows, 'turnBoundary') || {};
  const stats = val(rows, 'sessionStats') || {};
  const active = val(rows, 'userQuestions')?.questions?.active || [];
  const questions = active.map(item => ({
    callId: String(item.callId || ''),
    text: String(item.questions?.find(question => question.question || question.header)?.question
      || item.questions?.find(question => question.question || question.header)?.header
      || '等待你的回复'),
  })).filter(item => item.callId);
  return {
    file,
    fingerprint: `${stat.size}:${stat.mtimeMs}`,
    sessionId: sessionId(file),
    title: String(val(rows, 'title') || ''),
    cwd: String(value.record.identity?.cwd || ''),
    open: boundary.openTurnStartSeq !== null && boundary.openTurnStartSeq !== undefined,
    turn: Number(boundary.lastTurn ?? stats.lastTurn ?? 0),
    ts: Number(val(rows, 'sessionListMetadata')?.lastPromptAt || stat.mtimeMs),
    flowTs: Math.round(stat.mtimeMs),
    questions,
    bytes,
  };
}

export class DshPoller {
  constructor(hub, { home, dataDir }) {
    this.hub = hub;
    this.home = home;
    this.dataDir = dataDir;
    this.files = new Map();
    this.offset = 0;
    this.hooks = 0;
  }

  round(parsed) {
    return parsed.turn > 0 ? `turn:${parsed.turn}` : `observed:${parsed.sessionId}`;
  }

  async readSpool() {
    const file = path.join(this.home, '.agent-hub', 'dsh-events.jsonl');
    let stat;
    try { stat = await fs.stat(file); } catch { return; }
    if (stat.size < this.offset) this.offset = 0;
    if (stat.size - this.offset > 1024 * 1024) { this.offset = stat.size; return; }
    const handle = await fs.open(file, 'r');
    try {
      const length = stat.size - this.offset;
      if (length <= 0) return;
      const buffer = Buffer.alloc(length);
      await handle.read(buffer, 0, length, this.offset);
      const end = buffer.lastIndexOf(10) + 1;
      this.offset += end;
      for (const line of buffer.subarray(0, end).toString('utf8').split('\n')) {
        if (!line) continue;
        try {
          const event = JSON.parse(line);
          if (event.source === 'dsh' && event.sessionId) {
            this.hub.ingest(event);
            this.hooks += 1;
          }
        } catch {}
      }
    } finally { await handle.close(); }
  }

  apply(parsed) {
    const previous = this.files.get(parsed.file);
    const sid = parsed.sessionId;
    const round = this.round(parsed);
    const id = `dsh:${sid}`;
    const existing = this.hub.sessions.get(id);
    const oldQuestions = new Set(previous?.questions || []);
    const currentQuestions = new Set(parsed.questions.map(item => item.callId));
    if (parsed.open && (!existing || !previous?.open || previous.round !== round)) {
      this.hub.ingest({ source: 'dsh', sessionId: sid, cwd: parsed.cwd, title: parsed.title, roundId: round, type: 'start', ts: parsed.ts });
    } else if (!existing && parsed.questions.length) {
      this.hub.ingest({ source: 'dsh', sessionId: sid, cwd: parsed.cwd, title: parsed.title, roundId: round, type: 'start', ts: parsed.ts });
    }
    if (parsed.open || parsed.questions.length) {
      this.hub.ingest({ source: 'dsh', sessionId: sid, cwd: parsed.cwd, title: parsed.title, roundId: round, type: 'meta', ts: parsed.flowTs });
    }
    for (const question of parsed.questions) {
      if (!oldQuestions.has(question.callId)) {
        this.hub.ingest({ source: 'dsh', sessionId: sid, cwd: parsed.cwd, title: parsed.title, roundId: round, type: 'wait', callId: question.callId, tool: 'ask_user_question', text: question.text, ts: parsed.ts });
      }
    }
    for (const callId of oldQuestions) {
      if (!currentQuestions.has(callId)) {
        this.hub.ingest({ source: 'dsh', sessionId: sid, roundId: round, type: 'resolve', callId, ts: parsed.flowTs });
      }
    }
    if (!parsed.open) {
      const terminal = ['done', 'error', 'aborted'].includes(this.hub.sessions.get(id)?.status);
      if (previous?.open && !terminal) {
        this.hub.ingest({ source: 'dsh', sessionId: sid, roundId: round, type: 'end', status: 'done', ts: parsed.flowTs });
      }
    }
    this.files.set(parsed.file, { ...parsed, round, questions: [...currentQuestions] });
  }

  async poll() {
    await this.readSpool();
    const dir = path.join(this.dataDir, 'storages', 'session_projcache', 'sessions');
    let names;
    try { names = await fs.readdir(dir); } catch {
      this.hub.health('dsh', 'error', '未找到 DSH 会话投影目录');
      return;
    }
    for (const name of names.filter(name => name.endsWith('.json'))) {
      const file = path.join(dir, name);
      try {
        const stat = await fs.stat(file);
        const fingerprint = `${stat.size}:${stat.mtimeMs}`;
        if (this.files.get(file)?.fingerprint === fingerprint) continue;
        const bytes = await fs.readFile(file, 'utf8');
        const parsed = parseProjection(file, JSON.parse(bytes), bytes, stat);
        if (parsed) this.apply(parsed);
      } catch {}
    }
    this.hub.health('dsh', this.hooks ? 'ok' : 'partial', this.hooks
      ? '已连接 DSH 会话投影与 Perch 插件'
      : '已连接 DSH 会话投影（只读）；安装可选插件可精确识别审批');
  }
}
