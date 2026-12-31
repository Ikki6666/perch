import * as React from 'react';
import { AlertDialog, AlertDialogTrigger, AlertDialogContent, AlertDialogTitle, AlertDialogDescription, AlertDialogCancel, AlertDialogAction } from '@/components/ui/alert-dialog';
import { Collapsible, CollapsibleTrigger, CollapsibleContent } from '@/components/ui/collapsible';
import { Switch } from '@/components/ui/switch';
import type { QuickAgentId, SourceId } from '@/types/settings.js';
import { Button } from '@/components/ui/button';
import { openIntegrationFolder, requestIntegrations } from '../integrations.js';
import { agents } from '../listening.js';
import { errorMessage } from '@/types/commands.js';
import type { IntegrationAction, IntegrationStatus } from '@/types/integrations.js';
import type { DiscoveredAgent } from '@/types/discovery.js';

const labels: Record<IntegrationStatus['status'], string> = {
  installed: '已接入', not_installed: '未接入', partial: '需要修复',
  error: '接入失败', unavailable: '暂不可用', pending: '待处理',
};

const evidenceLabels: Record<DiscoveredAgent['evidence'][number]['kind'], string> = {
  app: '应用', cli: '命令', data: '本机数据', detected: '检测',
};

export function IntegrationManager({disabled, acquire, release, enabled, onEnabledChange, refreshRevision = 0, visibleSources = null, discovered = null, quickAgents = [], quickAgentIds = [], onQuickAgentChange, onQuickAgentsReorder}: {
  refreshRevision?: number;
  visibleSources?: SourceId[] | null;
  enabled: Record<SourceId, boolean>; onEnabledChange: (source: SourceId, enabled: boolean) => void;
  discovered?: DiscoveredAgent[] | null;
  quickAgents?: QuickAgentId[];
  quickAgentIds?: readonly QuickAgentId[];
  onQuickAgentChange?: (source: QuickAgentId, enabled: boolean) => void;
  onQuickAgentsReorder?: (order: QuickAgentId[]) => void;
  disabled: boolean; acquire: () => boolean; release: () => void;
}) {
  const [sources, setSources] = React.useState<IntegrationStatus[]>([]);
  const [expandedSource, setExpandedSource] = React.useState<SourceId | null>(null);
  const [readFailed, setReadFailed] = React.useState(false);
  const [loading, setLoading] = React.useState(true);
  const [active, setActive] = React.useState<string | null>(null);
  const [confirmSource, setConfirmSource] = React.useState<SourceId | null>(null);
  const [message, setMessage] = React.useState('');
  const [openingLocation, setOpeningLocation] = React.useState<string | null>(null);
  const mounted = React.useRef(false);
  const running = React.useRef(false);
  const requestId = React.useRef(0);
  const dragQuick = React.useRef<{ id: QuickAgentId; pointerId: number } | null>(null);
  const [draggingQuick, setDraggingQuick] = React.useState<QuickAgentId | null>(null);
  const quickStrip = React.useRef<HTMLDivElement | null>(null);

  React.useEffect(() => {
    mounted.current = true;
    let current = true;
    const id = ++requestId.current;
    setLoading(true);
    requestIntegrations().then(value => { if (current && id === requestId.current) { setSources(value.sources); setReadFailed(false); setMessage(''); } })
      .catch(error => { if (current && id === requestId.current) { setReadFailed(true); setMessage(`读取失败：${errorMessage(error)}`); } })
      .finally(() => { if (current && id === requestId.current) setLoading(false); });
    return () => { current = false; mounted.current = false; };
  }, [refreshRevision]);

  async function run(action?: IntegrationAction) {
    if (running.current || !acquire()) return;
    running.current = true;
    ++requestId.current;
    setLoading(false);
    setActive(action ? `${action.source}-${action.action}` : 'refresh');
    setMessage('');
    try {
      const value = await requestIntegrations(action);
      if (mounted.current) {
        setSources(value.sources);
        setReadFailed(false);
        const item = action && value.sources.find(item => item.source === action.source);
        setMessage(item ? item.message : '状态已刷新');
      }
    } catch (error) {
      // A partial mutation may already be durable. Re-read without claiming success.
      const failure = errorMessage(error);
      if (action) {
        try {
          const value = await requestIntegrations();
          if (mounted.current) { setSources(value.sources); setReadFailed(false); }
        } catch {
          if (mounted.current) setReadFailed(true); // The retained snapshot is no longer verified.
        }
      }
      if (mounted.current) {
        if (!action) setReadFailed(true);
        setMessage(`操作失败：${failure}`);
      }
    } finally {
      running.current = false;
      release();
      if (mounted.current) setActive(null);
    }
  }

  async function openFolder(source: SourceId, location: string) {
    if (openingLocation !== null) return;
    setOpeningLocation(location);
    setMessage('');
    try {
      await openIntegrationFolder(source, location);
    } catch (error) {
      setMessage(`打开配置文件夹失败：${errorMessage(error)}`);
    } finally {
      if (mounted.current) setOpeningLocation(null);
    }
  }

  function reorderQuick(id: QuickAgentId, target: number) {
    const from = quickAgents.indexOf(id);
    if (from < 0 || target < 0 || target >= quickAgents.length || from === target) return;
    const next = [...quickAgents];
    next.splice(from, 1);
    next.splice(target, 0, id);
    onQuickAgentsReorder?.(next);
  }

  function beginQuickDrag(event: React.PointerEvent<HTMLButtonElement>, id: QuickAgentId) {
    if (event.button !== 0 || quickAgents.length < 2) return;
    dragQuick.current = { id, pointerId: event.pointerId };
    event.currentTarget.setPointerCapture(event.pointerId);
    setDraggingQuick(id);
  }

  function moveQuickDrag(event: React.PointerEvent<HTMLButtonElement>) {
    const drag = dragQuick.current;
    const strip = quickStrip.current;
    if (!drag || drag.pointerId !== event.pointerId || !strip) return;
    const index = quickAgents.indexOf(drag.id);
    const chips = Array.from(strip.querySelectorAll<HTMLElement>('.quick-order-chip'));
    if (index < 0 || chips.length !== quickAgents.length) return;
    const centre = (chip: HTMLElement) => {
      const rect = chip.getBoundingClientRect();
      return rect.left + rect.width / 2;
    };
    if (index > 0 && event.clientX < centre(chips[index - 1])) reorderQuick(drag.id, index - 1);
    else if (index < chips.length - 1 && event.clientX > centre(chips[index + 1])) reorderQuick(drag.id, index + 1);
  }

  function endQuickDrag(event: React.PointerEvent<HTMLButtonElement>) {
    if (dragQuick.current?.pointerId !== event.pointerId) return;
    dragQuick.current = null;
    setDraggingQuick(null);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  }

  const visibleAgents = visibleSources === null
    ? agents
    : agents.filter(([source]) => visibleSources.includes(source));
  return <div className="integration-manager agent-card" aria-label="Agent 管理" aria-busy={loading || active !== null}>
    <div className="integration-heading">
      <h2>已发现 Agent</h2>
      <Button className="integration-refresh" type="button" variant="outline" aria-label="刷新状态" disabled={disabled || loading || active !== null} onClick={() => void run()}>
        <svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M13 6a5.2 5.2 0 1 0 .1 3M13 2.5V6H9.5" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" /></svg>
        刷新
      </Button>
    </div>
    <p className="section-hint">按 Agent 汇总本机发现方式、监听、快速切换与接入状态；只读取本机证据，不修改 Agent 配置，也不上传数据。</p>
    {quickAgents.length > 1 && <div className="quick-order">
      <div className="quick-order-strip" ref={quickStrip} role="group" aria-label="快速切换顺序">
        {quickAgents.map((id, index) => {
          const label = agents.find(([source]) => source === id)?.[1] ?? id;
          return <button
            key={id}
            type="button"
            className="quick-order-chip"
            data-dragging={draggingQuick === id}
            aria-label={`${label} 快速切换，第 ${index + 1} 位，拖动或按左右方向键调整顺序`}
            title="拖动调整顺序"
            onPointerDown={event => beginQuickDrag(event, id)}
            onPointerMove={moveQuickDrag}
            onPointerUp={endQuickDrag}
            onPointerCancel={endQuickDrag}
            onLostPointerCapture={() => {
              if (dragQuick.current?.id !== id) return;
              dragQuick.current = null;
              setDraggingQuick(null);
            }}
            onKeyDown={event => {
              if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
              event.preventDefault();
              reorderQuick(id, index + (event.key === 'ArrowLeft' ? -1 : 1));
            }}
          >
            <svg className="quick-order-grip" viewBox="0 0 8 14" aria-hidden="true">
              <circle cx="2" cy="2" r="1.1" /><circle cx="6" cy="2" r="1.1" />
              <circle cx="2" cy="7" r="1.1" /><circle cx="6" cy="7" r="1.1" />
              <circle cx="2" cy="12" r="1.1" /><circle cx="6" cy="12" r="1.1" />
            </svg>
            <img src={`${import.meta.env.BASE_URL}icons/agents/${id}.png`} alt="" draggable={false} />
            <span>{label}</span>
          </button>;
        })}
      </div>
      <span className="quick-order-hint">拖动排序，对应任务面板右上角的显示顺序</span>
    </div>}
    <div className="settings-group">
    {visibleAgents.map(([source, name]) => {
      const item = sources.find(item => item.source === source);
      const info = discovered?.find(agent => agent.id === source);
      const evidence = info?.evidence?.[0];
      const evidenceTitle = info?.evidence.map(entry => `${evidenceLabels[entry.kind]} · ${entry.detail}`).join('\n');
      const webhook = source === 'codeg';
      const expanded = expandedSource === source;
      const quickCapable = quickAgentIds.includes(source as QuickAgentId);
      const status = loading ? '检查中' : readFailed ? '读取失败' : item?.kind === 'local'
        ? (item.status === 'installed' ? '只读监听' : '暂不可用')
        : item ? labels[item.status] : '状态未知';
      return <Collapsible open={expanded} onOpenChange={open => setExpandedSource(open ? source : null)} className="integration-item" key={source} data-integration={source} data-expanded={expanded}>
        <div className="integration-title">
          <span className="integration-identity">
            <img src={`${import.meta.env.BASE_URL}icons/agents/${source}.png`} alt="" />
            <span className="integration-copy">
              <span className="integration-copy-head">
                <strong>{name}</strong>
                <span className="integration-badge" data-state={readFailed ? 'error' : loading ? 'loading' : item?.status}>{status}</span>
              </span>
              {info && <small title={evidenceTitle}>{evidence ? `${evidenceLabels[evidence.kind]} · ${evidence.detail}` : '本机已发现'}</small>}
            </span>
          </span>
          <span className="agent-features">
            <label className="agent-feature" title="监听这个 Agent 的任务状态">
              <span>监听</span>
              <Switch data-field={`source-${source}`} aria-label={`监听 ${name}`} checked={enabled[source]} onCheckedChange={checked => onEnabledChange(source, checked)} />
            </label>
            {quickCapable && <label className="agent-feature" title="在任务标题旁显示快速打开入口">
              <span>快速切换</span>
              <Switch data-field={`quick-agent-${source}`} aria-label={`${name} 快速切换`} checked={quickAgents.includes(source as QuickAgentId)} onCheckedChange={checked => onQuickAgentChange?.(source as QuickAgentId, checked)} />
            </label>}
          </span>
          <CollapsibleTrigger asChild><Button variant="outline" className="integration-disclosure" type="button" aria-label={`${name} 接入详情`}><span className="integration-chevron" aria-hidden="true" /></Button></CollapsibleTrigger>
        </div>
        <CollapsibleContent className="integration-content">
          {item ? <div className="integration-detail-panel">
            {item.status !== 'installed' && <p className="integration-detail" data-state={item.status}>{item.message}</p>}
            <div className="integration-metadata">
              <div className="integration-event"><span>最近事件</span><span>{item.lastEventAt ? <time dateTime={new Date(item.lastEventAt).toISOString()}>{new Date(item.lastEventAt).toLocaleString('zh-CN', {year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false})}</time> : '尚无事件记录'}</span></div>
              {!!item.locations.length && <div className="integration-locations">
                <span className="integration-metadata-label">{item.kind === 'local' ? '数据位置' : '配置位置'}</span>
                <ul className="integration-location-list">{item.locations.map(location => <li key={location} className="integration-location-row">
                  <code title={location}>{location}</code>
                  <Button type="button" variant="outline" className="integration-open-folder" aria-label={`打开 ${location} 所在文件夹`} title="打开所在文件夹" disabled={disabled || active !== null || openingLocation !== null || readFailed || loading} onClick={() => void openFolder(source, location)}>
                    <svg viewBox="0 0 20 20" fill="none" aria-hidden="true"><path d="M2.5 6.5V5a1.5 1.5 0 0 1 1.5-1.5h4l1.8 2h6.2A1.5 1.5 0 0 1 17.5 7v9A1.5 1.5 0 0 1 16 17.5H4A1.5 1.5 0 0 1 2.5 16V6.5Z" stroke="currentColor" strokeWidth="1.4" strokeLinejoin="round"/><path d="m10.5 13 4-4m-3.2 0h3.2v3.2" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round"/></svg>
                  </Button>
                </li>)}</ul>
              </div>}
            </div>
            <div className="integration-detail-footer">
            <p className="integration-policy">{item.kind === 'local'
              ? '无需安装 Hooks 或修改 Agent 配置；只读本机数据，不上传会话内容。'
              : <>{webhook ? '关闭监听会注销 Webhook。' : '关闭监听会保留 Hooks。'}{item.automatic ? '卸载后不会自动安装。' : '已关闭自动接入。'}</>}</p>
            {item.kind !== 'local' && (
            <div className="integration-actions">
              <Button className="integration-repair" type="button" variant="outline" disabled={disabled || active !== null || loading} onClick={() => void run({source, action: 'install'})}>
                {active === `${source}-install` ? '正在处理…' : webhook ? (item.status === 'installed' ? '重新注册' : '注册 / 重试') : item.status === 'installed' || item.status === 'partial' ? '修复 Hooks' : '安装 Hooks'}
              </Button>
              <AlertDialog open={confirmSource === source} onOpenChange={open => { if (!running.current) setConfirmSource(open ? source : null); }}>
                <AlertDialogTrigger asChild>
                  <Button className="integration-remove" type="button" variant="outline" disabled={disabled || active !== null || loading || (!item.automatic && item.status === 'not_installed')}>{webhook ? '注销' : '卸载'}</Button>
                </AlertDialogTrigger>
                <AlertDialogContent onEscapeKeyDown={event => { event.stopPropagation(); if (running.current) event.preventDefault(); }}>
                  <AlertDialogTitle>{webhook ? `注销 ${name} Webhook？` : `卸载 ${name} Hooks？`}</AlertDialogTitle>
                  <AlertDialogDescription>此应用将停止通过{webhook ? ' Webhook' : ' Hooks'}上报新事件，且不会自动重新接入。之后可在这里重新{webhook ? '注册' : '安装'}。</AlertDialogDescription>
                  <div className="settings-dialog-actions">
                    <AlertDialogCancel disabled={active !== null}>取消</AlertDialogCancel>
                    <AlertDialogAction disabled={disabled || active !== null} onClick={event => {
                      event.preventDefault();
                      if (!running.current) void run({source, action: 'uninstall'}).then(() => setConfirmSource(null));
                    }}>{active === `${source}-uninstall` ? '正在处理…' : webhook ? '确认注销' : '确认卸载'}</AlertDialogAction>
                  </div>
                </AlertDialogContent>
              </AlertDialog>
            </div>
            )}
            </div>
          </div> : <p className="integration-detail">{loading ? '正在检查接入状态…' : '暂时无法获取接入信息，请刷新重试。监听开关仍可使用。'}</p>}
        </CollapsibleContent>
      </Collapsible>;
    })}
    {visibleAgents.length === 0 && <p className="integration-detail">没有发现可与 Perch 对接的本机 Agent。</p>}
    </div>
    <p role="status" className="integration-message">{message}</p>
  </div>;
}
