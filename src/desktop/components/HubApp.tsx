import * as React from 'react';
import { createHitRegions } from '../hit-regions.js';
import { closeSessionMonitoring, isDesktop, onDesktopPointer, openAgentApp, subscribeDesktop } from '../host.js';
import { openSessionForHost, sessionSourceLabel } from '../../monitor/session-link.js';
import { openSessionAndDismiss } from '../session-actions.js';
import { defaultPreferences, loadPreferences, watchPreferences } from '../preferences.js';
import { discoverAgents } from '../discovery.js';
import { avatarIdentity } from '../avatar.js';
import { AvatarPortrait } from './AvatarPortrait.js';
import type { ConnectionState, Session, Snapshot, SourceHealth } from '../../types/snapshot.js';
import type { QuickAgentId, RailSize } from '../../types/settings.js';
import type { DiscoveredAgent } from '../../types/discovery.js';

type VisualStatus = 'running' | 'approval' | 'reply' | 'done' | 'error' | 'offline';

const SOURCE_NAME: Record<string, string> = {
  codex: 'Codex',
  workbuddy: 'WorkBuddy',
  dsh: 'DeepSeek Harness',
  pi: 'Pi',
  opencode: 'OpenCode',
  'claude-code': 'Claude Code',
};

const STATUS_RANK: Record<VisualStatus, number> = {
  approval: 0,
  reply: 0,
  running: 1,
  error: 2,
  done: 3,
  offline: 4,
};

function sourceIcon(source: string) {
  return source === 'dsh' ? 'dsh' : source;
}

function terminal(session: Session) {
  return ['done', 'error', 'aborted'].includes(session.status);
}

function taskOrder(session: Session) {
  return session.startedAt || session.updatedAt;
}

function visualStatus(session: Session, connection: ConnectionState, health?: SourceHealth): VisualStatus {
  if (connection !== 'connected' || (health && !['ok', 'partial'].includes(health.state))) return 'offline';
  if (session.status === 'error') return 'error';
  if (['done', 'aborted'].includes(session.status)) return 'done';
  if (session.status === 'wait') {
    const request = session.pending?.[0];
    const signature = `${request?.tool || ''} ${request?.text || ''}`;
    return /permission|approval|confirm|credential|通知|确认|允许|拒绝|权限|审批/i.test(signature)
      ? 'approval'
      : 'reply';
  }
  if (session.status === 'running') return 'running';
  return 'offline';
}

function relativeTime(timestamp: number, now = Date.now()) {
  const seconds = Math.max(0, Math.round((now - timestamp) / 1000));
  if (seconds < 10) return '刚刚';
  if (seconds < 60) return `${seconds} 秒前`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  return `${Math.floor(hours / 24)} 天前`;
}

function useClock(interval = 30_000) {
  const [now, setNow] = React.useState(Date.now());
  React.useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), interval);
    return () => window.clearInterval(timer);
  }, [interval]);
  return now;
}

function AgentIcon({ source }: { source: string }) {
  return <img
    className="hub-agent-icon"
    data-source={source}
    src={`${import.meta.env.BASE_URL}icons/agents/${sourceIcon(source)}.png`}
    alt=""
    draggable={false}
  />;
}

function taskTitle(session: Session) {
  return session.title?.trim() || session.project || SOURCE_NAME[session.source] || '未命名任务';
}

function taskMeta(session: Session, status: VisualStatus, now: number) {
  const pending = session.pending?.[0]?.text?.trim();
  if ((status === 'reply' || status === 'approval') && pending) return pending;
  if (status === 'running') return relativeTime(taskOrder(session), now);
  if (status === 'done') return `${relativeTime(session.endedAt || session.updatedAt, now)}完成`;
  if (status === 'error') return `${relativeTime(session.endedAt || session.updatedAt, now)}失败`;
  if (status === 'offline') return '暂时未连接';
  return `${sessionSourceLabel(session)} · ${relativeTime(taskOrder(session), now)}`;
}

export function HubApp() {
  const [snapshot, setSnapshot] = React.useState<Snapshot | null>(null);
  const [connection, setConnection] = React.useState<ConnectionState>('connecting');
  const [expanded, setExpanded] = React.useState(() => {
    try { return localStorage.getItem('agent-hub.expanded.v3') === 'true'; } catch { return false; }
  });
  const [notice, setNotice] = React.useState('');
  const [closedRounds, setClosedRounds] = React.useState<Set<string>>(() => new Set());
  const [size, setSize] = React.useState<RailSize>('small');
  const [avatarSlot, setAvatarSlot] = React.useState(defaultPreferences().avatarSlot);
  const [avatarImage, setAvatarImage] = React.useState('');
  const [quickAgents, setQuickAgents] = React.useState<QuickAgentId[]>(() => defaultPreferences().quickAgents);
  const [discovered, setDiscovered] = React.useState<DiscoveredAgent[] | null>(null);
  const [breathVersion, setBreathVersion] = React.useState(0);
  const [breathing, setBreathing] = React.useState(false);
  const [hoveredQuick, setHoveredQuick] = React.useState<string | null>(null);
  const quickButtons = React.useRef(new Map<string, HTMLButtonElement>());
  const previousDone = React.useRef(0);
  const now = useClock();
  const hit = React.useMemo(() => createHitRegions({ isBlocked: () => false }), []);

  React.useEffect(() => subscribeDesktop(setSnapshot, setConnection), []);
  React.useEffect(() => {
    void discoverAgents().then(setDiscovered).catch(() => {});
  }, []);
  React.useEffect(() => {
    const apply = (value: { size: RailSize; quickAgents: QuickAgentId[]; avatarSlot: number; avatarImage?: string }) => {
      setSize(value.size);
      setQuickAgents(value.quickAgents);
      setAvatarSlot(value.avatarSlot);
      setAvatarImage(value.avatarImage ?? '');
    };
    void loadPreferences().then(apply).catch(() => {});
    return watchPreferences(apply);
  }, []);
  React.useEffect(() => {
    try { localStorage.setItem('agent-hub.expanded.v3', String(expanded)); } catch {}
    const timer = window.setTimeout(() => hit.sync(), 40);
    return () => window.clearTimeout(timer);
  }, [expanded, snapshot?.sessions.length, connection, size, hit]);

  const visible = (snapshot?.sessions || [])
    .filter(session => {
      if (closedRounds.has(`${session.id}:${session.roundId}`)) return false;
      if (terminal(session) && now - (session.endedAt || session.updatedAt) > 30 * 60_000) return false;
      return !session.stale || terminal(session);
    })
    .sort((left, right) => {
      const leftStatus = visualStatus(left, connection, snapshot?.sources[left.source]);
      const rightStatus = visualStatus(right, connection, snapshot?.sources[right.source]);
      return STATUS_RANK[leftStatus] - STATUS_RANK[rightStatus]
        || taskOrder(right) - taskOrder(left)
        || left.id.localeCompare(right.id);
    });
  const counts: Record<VisualStatus, number> = {
    running: 0, approval: 0, reply: 0, done: 0, error: 0, offline: 0,
  };
  for (const session of visible) {
    counts[visualStatus(session, connection, snapshot?.sources[session.source])] += 1;
  }
  React.useEffect(() => {
    const previous = previousDone.current;
    previousDone.current = counts.done;
    if (counts.done <= previous) return;
    setBreathVersion(version => version + 1);
    setBreathing(true);
    const timer = window.setTimeout(() => setBreathing(false), 1250);
    return () => window.clearTimeout(timer);
  }, [counts.done]);
  const companionStatus = connection !== 'connected'
    ? 'offline'
    : counts.approval + counts.reply > 0
      ? 'wait'
      : counts.running > 0
        ? 'running'
        : counts.error > 0
          ? 'error'
          : counts.done > 0 ? 'done' : 'idle';
  const companionName = avatarImage ? '自定义小伙伴' : avatarIdentity('animal', avatarSlot).name;
  const visibleQuickAgents = quickAgents.filter(source =>
    discovered === null || discovered.some(agent => agent.supported && agent.id === source),
  );

  const attachSurface = React.useCallback((node: HTMLElement | null) => {
    hit.register('hub-surface', 'surface', node, 'default', 'gesture');
  }, [hit]);

  // The overlay window does not take keyboard focus, so WKWebView's CSS :hover
  // is unreliable. The native shell forwards cursor coordinates instead; use
  // them to drive the quick-switch hover state deterministically.
  React.useEffect(() => {
    if (!expanded) {
      setHoveredQuick(null);
      return;
    }
    return onDesktopPointer(point => {
      if (!point) {
        setHoveredQuick(null);
        return;
      }
      let next: string | null = null;
      for (const [source, button] of quickButtons.current) {
        const rect = button.getBoundingClientRect();
        // A hovered button is scaled from its centre, so test the unscaled box.
        const centreX = rect.left + rect.width / 2;
        const centreY = rect.top + rect.height / 2;
        if (Math.abs(point.x - centreX) <= button.offsetWidth / 2 + 2
          && Math.abs(point.y - centreY) <= button.offsetHeight / 2 + 2) {
          next = source;
          break;
        }
      }
      setHoveredQuick(current => current === next ? current : next);
    });
  }, [expanded]);

  async function openSession(session: Session) {
    const result = await openSessionAndDismiss(
      session,
      () => openSessionForHost(session),
      isDesktop() ? closeSessionMonitoring : undefined,
    );
    if (result === 'no-link') return setNotice('没有可用的会话跳转链接');
    if (result === 'open-failed') return setNotice('无法打开该会话所在终端或客户端');
    if (result === 'opened-close-failed') return setNotice('已打开，但未能从列表移除');
    if (result === 'opened-close-rejected') return setNotice('任务已发生变化，暂未移除');
    if (result === 'opened-and-closed') {
      setClosedRounds(current => new Set(current).add(`${session.id}:${session.roundId}`));
    }
  }

  React.useLayoutEffect(() => { hit.sync(); });

  return <main className="hub-root" data-size={size}>
    {!expanded ? <button
      key={breathVersion}
      type="button"
      className={`hub-bubble${breathing ? ' is-breathing' : ''}`}
      data-status={companionStatus}
      aria-label={`${companionName}，进行中 ${counts.running} 项，已完成 ${counts.done} 项，展开 Perch 栖伴任务`}
      ref={attachSurface}
      onClick={() => setExpanded(true)}
    >
      {avatarImage
        ? <img className="hub-bubble-image" src={avatarImage} alt="" draggable={false} />
        : <AvatarPortrait style="animal" slot={avatarSlot} status={companionStatus} />}
      <span className="hub-count-badge hub-count-running" data-zero={counts.running === 0} aria-hidden="true">
        {counts.running > 99 ? '99+' : counts.running}
      </span>
      <span className="hub-count-badge hub-count-done" data-zero={counts.done === 0} aria-hidden="true">
        {counts.done > 99 ? '99+' : counts.done}
      </span>
    </button> : <section
      className="hub-panel"
      aria-label="Perch 栖伴任务"
      ref={attachSurface}
    >
      <header className="hub-header">
        <div className="hub-drag" title="拖动窗口">
          <strong>任务</strong>
          {visible.length > 0 && <span className="hub-header-count">{visible.length}</span>}
        </div>
        {visibleQuickAgents.length > 0 && <div className="hub-quick-agents" role="group" aria-label="快速切换 Agent">
          {visibleQuickAgents.map(source => <button
            key={source}
            type="button"
            className="hub-quick-button"
            data-source={source}
            data-hovered={hoveredQuick === source}
            ref={element => {
              if (element) quickButtons.current.set(source, element);
              else quickButtons.current.delete(source);
            }}
            aria-label={`打开 ${SOURCE_NAME[source]}`}
            title={`打开 ${SOURCE_NAME[source]}`}
            onClick={() => void openAgentApp(source).catch(() => setNotice(`无法打开 ${SOURCE_NAME[source]}`))}
          >
            <img src={`${import.meta.env.BASE_URL}icons/agents/${sourceIcon(source)}.png`} alt="" draggable={false} />
          </button>)}
        </div>}
        <button type="button" className="hub-chevron" aria-label="折叠 Perch 栖伴" onClick={() => setExpanded(false)}>
          <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m4.5 6.5 3.5 3 3.5-3" /></svg>
        </button>
      </header>

      <div className="hub-task-list" aria-live="polite">
        {visible.map(session => {
          const status = visualStatus(session, connection, snapshot?.sources[session.source]);
          return <button
            type="button"
            className="hub-task-row"
            data-status={status}
            data-source={session.source}
            key={session.id}
            onClick={() => void openSession(session)}
            title={session.pending?.[0]?.text || taskTitle(session)}
          >
            <span className="hub-agent-wrap" data-source={session.source}>
              <AgentIcon source={session.source} />
              <i className="hub-agent-status" data-status={status} aria-hidden="true" />
            </span>
            <span className="hub-task-copy">
              <strong>{taskTitle(session)}</strong>
              <small>{taskMeta(session, status, now)}</small>
            </span>
            {status === 'done' && <span className="hub-done-tag">
              <svg viewBox="0 0 14 14" aria-hidden="true">
                <path d="m3.1 7.2 2.4 2.4 5.3-5.3" />
              </svg>
              <span>已完成</span>
            </span>}
          </button>;
        })}
        {visible.length === 0 && <div className="hub-empty">
          <strong>没有进行中的任务</strong>
          <span>{connection === 'offline' ? '后台监听暂未连接' : '任务开始后会出现在这里'}</span>
        </div>}
      </div>
    </section>}
    {!!notice && <button type="button" className="hub-notice" onClick={() => setNotice('')}>{notice}</button>}
  </main>;
}
