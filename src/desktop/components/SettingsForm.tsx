import * as React from 'react';
import { IntegrationManager } from './IntegrationManager.js';
import { HubAdvancedSettings } from './HubAdvancedSettings.js';
import { avatarIdentity } from '../avatar.js';
import { AvatarPortrait } from './AvatarPortrait.js';
import { TrayIconPreview } from './TrayIconPreview.js';
import { desktopCommand, isDesktop } from '../host.js';
import { agents, loadListening, saveListening } from '../listening.js';
import { defaultPreferences, loadPreferences, savePreferencePatch } from '../preferences.js';
import { discoverAgents } from '../discovery.js';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Switch } from '@/components/ui/switch';
import { errorMessage } from '@/types/commands.js';
import type { QuickAgentId, RailPreferencesState, SourceConfig, SourceId } from '@/types/settings.js';
import type { DiscoveredAgent } from '@/types/discovery.js';

import { createSettingsAutosave, type PreferencePatch, type SaveState } from '../settings-autosave.js';

const animalSlots = Array.from({length: 10}, (_, slot) => ({
  slot,
  name: avatarIdentity('animal', slot).name,
}));

const quickAgentIds: readonly QuickAgentId[] = ['codex', 'workbuddy', 'dsh'];

const trayIconOptions = [
  ['bird', '栖伴'],
  ['cat', '小猫'],
  ['spark', '星芒'],
  ['paw', '爪印'],
] as const;

const settingsTabs = [
  {id: 'appearance', label: '外观', group: '基础', description: '选择伙伴头像、悬浮窗尺寸和菜单栏样式。'},
  {id: 'agents', label: 'Agent', group: '基础', description: '按 Agent 管理监听、快速切换与接入方式。'},
  {id: 'notifications', label: '通知', group: '系统', description: '统一提醒策略、声音和免打扰时段。'},
  {id: 'advanced', label: '高级', group: '系统', description: '配置 DSH 观察、多 CODEX_HOME 和开机启动。'},
] as const;

type SettingsTab = (typeof settingsTabs)[number]['id'];

const allEnabled = () => Object.fromEntries(agents.map(([id]) => [id, true])) as Record<SourceId, boolean>;

const AVATAR_EDGE = 160;
const AVATAR_TYPES = ['image/png', 'image/jpeg', 'image/webp', 'image/gif'];

/** Centre-crop an uploaded picture to a square and shrink it to an inline PNG. */
function avatarFromFile(file: File): Promise<string> {
  if (!AVATAR_TYPES.includes(file.type)) return Promise.reject(Error('请选择 PNG、JPG、WebP 或 GIF 图片'));
  if (file.size > 12 * 1024 * 1024) return Promise.reject(Error('图片过大，请选择 12MB 以内的图片'));
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file);
    const image = new Image();
    image.onload = () => {
      try {
        const edge = Math.min(image.naturalWidth, image.naturalHeight);
        if (!edge) throw Error('无法读取这张图片');
        const canvas = document.createElement('canvas');
        canvas.width = AVATAR_EDGE;
        canvas.height = AVATAR_EDGE;
        const context = canvas.getContext('2d');
        if (!context) throw Error('当前环境无法处理图片');
        context.drawImage(
          image,
          (image.naturalWidth - edge) / 2, (image.naturalHeight - edge) / 2, edge, edge,
          0, 0, AVATAR_EDGE, AVATAR_EDGE,
        );
        const dataUrl = canvas.toDataURL('image/png');
        if (dataUrl.length > 380_000) throw Error('图片压缩后仍然过大，请换一张');
        resolve(dataUrl);
      } catch (error) {
        reject(error);
      } finally {
        URL.revokeObjectURL(url);
      }
    };
    image.onerror = () => { URL.revokeObjectURL(url); reject(Error('无法读取这张图片')); };
    image.src = url;
  });
}

const enabledOf = (sources: Record<SourceId, SourceConfig>) =>
  Object.fromEntries(agents.map(([id]) => [id, sources[id]?.enabled !== false])) as Record<SourceId, boolean>;

type Values = RailPreferencesState & { enabled: Record<SourceId, boolean> };

// Placeholder values stay hidden until the first read has settled.
const initialEnabled = allEnabled();
const initialValues: Values = {...defaultPreferences(), animation: false, autostart: false, autostartSupported: true, autostartManaged: true, enabled: initialEnabled};

interface ToggleRowProps {
  title: string;
  hint: string;
  hintId?: string;
  checked: boolean;
  disabled?: boolean;
  field: string;
  onChange: (checked: boolean) => void;
}

/**
 * The whole row is the label, as it was before the migration, so the gap between
 * the text and the switch stays clickable. A label wrapping a button forwards its
 * activation to it, and a click that lands on the button itself is not forwarded
 * again, so the switch never toggles twice.
 */
function ToggleRow({title, hint, hintId, checked, disabled, field, onChange}: ToggleRowProps) {
  return (
    <Label className="row">
      <span>
        <strong>{title}</strong>
        <small id={hintId}>{hint}</small>
      </span>
      <Switch data-field={field} checked={checked} disabled={disabled} onCheckedChange={onChange} />
    </Label>
  );
}

function SettingsNavIcon({tab}: {tab: SettingsTab}) {
  if (tab === 'appearance') return <svg viewBox="0 0 20 20" aria-hidden="true">
    <path d="M3 5h8m3 0h3M3 10h3m3 0h8M3 15h10m2 0h2" />
    <circle cx="12.5" cy="5" r="1.7" /><circle cx="7.5" cy="10" r="1.7" /><circle cx="14.5" cy="15" r="1.7" />
  </svg>;
  if (tab === 'agents') return <svg viewBox="0 0 20 20" aria-hidden="true">
    <rect x="3" y="3" width="5" height="5" rx="1.2" /><rect x="12" y="3" width="5" height="5" rx="1.2" />
    <rect x="3" y="12" width="5" height="5" rx="1.2" /><path d="M14.5 11v2m0 4v-2m-3.5-1h2m3 0h1" />
    <circle cx="14.5" cy="14" r="1" />
  </svg>;
  if (tab === 'notifications') return <svg viewBox="0 0 20 20" aria-hidden="true">
    <path d="M5 14.5h10l-1.4-1.7V9a3.6 3.6 0 0 0-7.2 0v3.8L5 14.5Z" />
    <path d="M8.3 16.2a1.9 1.9 0 0 0 3.4 0" />
  </svg>;
  return <svg viewBox="0 0 20 20" aria-hidden="true">
    <circle cx="10" cy="10" r="2.5" />
    <path d="M10 2.8v1.5m0 11.4v1.5M2.8 10h1.5m11.4 0h1.5M4.9 4.9l1.1 1.1m8 8 1.1 1.1m0-10.2-1.1 1.1m-8 8-1.1 1.1" />
  </svg>;
}

export function SettingsForm() {
  const [values, setValues] = React.useState<Values>(initialValues);
  const [ready, setReady] = React.useState(false);
  const [failed, setFailed] = React.useState(false);
  const [saveState, setSaveState] = React.useState<SaveState>({busy: false, error: null, pending: false});
  const [integrationRevision, setIntegrationRevision] = React.useState(0);
  const [discovered, setDiscovered] = React.useState<DiscoveredAgent[] | null>(null);
  const [tab, setTab] = React.useState<SettingsTab>('appearance');
  const [autosave] = React.useState(() => createSettingsAutosave({
    preferences: savePreferencePatch, listening: saveListening, changed: setSaveState,
    listeningSaved: () => setIntegrationRevision(revision => revision + 1),
  }));
  const busy = saveState.busy;
  const [status, setStatus] = React.useState('正在读取设置…');
  const [railReset, setRailReset] = React.useState<'idle' | 'busy' | 'done'>('idle');
  const [railResetError, setRailResetError] = React.useState<string | null>(null);
  const [avatarError, setAvatarError] = React.useState('');
  const avatarFile = React.useRef<HTMLInputElement | null>(null);
  // An older configuration read must never settle over a newer retry.
  const readId = React.useRef(0);
  const loading = !ready && !failed;
  const supportedDiscovery = discovered === null ? null : new Set(discovered.filter(agent => agent.supported).map(agent => agent.id));
  const visibleIntegrationSources: SourceId[] | null = supportedDiscovery === null
    ? null
    : Array.from(supportedDiscovery).filter((id): id is SourceId => agents.some(([known]) => known === id));
  const currentTab = settingsTabs.find(item => item.id === tab) || settingsTabs[0];

  React.useLayoutEffect(() => {
    // This bootstrap shell lives outside the React root. Keep it across module
    // startup and data loading, and show it again for an explicit retry.
    const shell = document.getElementById('settings-loading');
    if (shell) shell.hidden = !loading;
  }, [loading]);

  const edit = (patch: PreferencePatch) => {
    setValues(current => ({...current, ...patch}));
    autosave.editPreferences(patch);
  };

  const load = React.useCallback(async () => {
    const id = ++readId.current;
    setFailed(false);
    setStatus('正在读取设置…');
    try {
      const [preferences, sources, detected] = await Promise.all([loadPreferences(), loadListening(), discoverAgents()]);
      if (id !== readId.current) return;
      const enabled = enabledOf(sources);
      setValues({...preferences, enabled});
      setDiscovered(detected);
      setReady(true);
      setFailed(false);
      setStatus('设置保存在本机');
    } catch (error) {
      if (id !== readId.current) return;
      setReady(false);
      setFailed(true);
      setStatus(`读取失败：${errorMessage(error)}`);
    }
  }, []);

  React.useEffect(() => { load().catch(() => {}); }, [load]);

  const resetRailPosition = async () => {
    setRailReset('busy');
    setRailResetError(null);
    try {
      await desktopCommand('rail_reset_position');
      setRailReset('done');
    } catch (error) {
      setRailResetError(errorMessage(error));
      setRailReset('idle');
    }
  };

  const pickAvatar = (file: File | undefined) => {
    if (!file) return;
    setAvatarError('');
    avatarFromFile(file)
      .then(avatarImage => edit({ avatarStyle: 'animal', avatarImage }))
      .catch(error => setAvatarError(error instanceof Error ? error.message : errorMessage(error)));
  };

  React.useEffect(() => {
    if (railReset !== 'done') return;
    const timer = window.setTimeout(() => setRailReset('idle'), 2000);
    return () => window.clearTimeout(timer);
  }, [railReset]);

  React.useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !event.defaultPrevented && !busy && isDesktop()) desktopCommand('close_settings').catch(() => {});
    };
    document.addEventListener('keydown', onKeyDown);
    return () => document.removeEventListener('keydown', onKeyDown);
  }, [busy]);

  const renderTab = (item: (typeof settingsTabs)[number]) => <button
    key={item.id}
    id={`settings-tab-${item.id}`}
    type="button"
    role="tab"
    aria-selected={tab === item.id}
    aria-controls={`settings-panel-${item.id}`}
    tabIndex={tab === item.id ? 0 : -1}
    className="settings-tab"
    onClick={() => setTab(item.id)}
    onKeyDown={event => {
      if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key)) return;
      event.preventDefault();
      const current = settingsTabs.findIndex(candidate => candidate.id === tab);
      const offset = event.key === 'ArrowRight' || event.key === 'ArrowDown' ? 1 : -1;
      const next = settingsTabs[(current + offset + settingsTabs.length) % settingsTabs.length].id;
      setTab(next);
      requestAnimationFrame(() => document.getElementById(`settings-tab-${next}`)?.focus());
    }}
  >
    <SettingsNavIcon tab={item.id} />
    <span>{item.label}</span>
  </button>;

  return (
    <main className="settings-form" hidden={loading}>
      <aside className="settings-sidebar">
        <div className="settings-brand">
          <img src={`${import.meta.env.BASE_URL}icon-transparent.png`} alt="" />
          <strong>Perch 栖伴</strong>
        </div>
        <nav className="settings-tabs" role="tablist" aria-label="设置分类" aria-orientation="vertical">
          <span className="settings-nav-group">基础</span>
          {settingsTabs.filter(item => item.group === '基础').map(renderTab)}
          <span className="settings-nav-group">系统</span>
          {settingsTabs.filter(item => item.group === '系统').map(renderTab)}
        </nav>
        <div className="settings-sidebar-footer">
          <span>版本 0.1.0</span>
          <small>LOCAL · ON DEVICE</small>
        </div>
      </aside>
      <section className="settings-content">
      <header className="settings-content-header">
        <h1>{currentTab.label}</h1>
        <p>{currentTab.description}</p>
      </header>
      <form onSubmit={event => event.preventDefault()}>
        <fieldset
          disabled={!ready}
          role="tabpanel"
          id={`settings-panel-${tab}`}
          aria-labelledby={`settings-tab-${tab}`}
        >
          {tab === 'appearance' && <>
          <section aria-labelledby="appearance">
            <h2 id="appearance">选择小伙伴</h2>
            <p className="section-hint">收起后显示在桌面右下角；左上角数字是执行中任务，右上角数字是已完成任务。</p>
            <div className="companion-grid" role="radiogroup" aria-label="小伙伴头像">
              {animalSlots.map(({slot, name}) => (
                <button
                  key={slot}
                  type="button"
                  role="radio"
                  data-animal-slot={slot}
                  aria-checked={!values.avatarImage && values.avatarSlot === slot}
                  aria-label={name}
                  className="companion-choice"
                  onClick={() => edit({avatarStyle: 'animal', avatarSlot: slot, avatarImage: ''})}
                >
                  <AvatarPortrait style="animal" slot={slot} status="idle" />
                  <strong>{name}</strong>
                </button>
              ))}
            </div>
            <div className="companion-custom-row">
              <input
                ref={avatarFile}
                type="file"
                accept="image/png,image/jpeg,image/webp,image/gif"
                hidden
                onChange={event => { pickAvatar(event.target.files?.[0]); event.target.value = ''; }}
              />
              <button
                type="button"
                className="companion-custom-upload"
                data-custom-avatar={values.avatarImage ? 'set' : 'empty'}
                aria-pressed={Boolean(values.avatarImage)}
                onClick={() => avatarFile.current?.click()}
              >
                {values.avatarImage
                  ? <img className="companion-custom-preview" src={values.avatarImage} alt="" draggable={false} />
                  : <span className="companion-custom-plus" aria-hidden="true">＋</span>}
                <span className="companion-custom-copy">
                  <strong>自定义图片</strong>
                  <small>{values.avatarImage ? '点击更换图片' : 'PNG / JPG / WebP / GIF，图片只保存在本机'}</small>
                </span>
              </button>
              {values.avatarImage && <button
                type="button"
                className="companion-custom-clear"
                onClick={() => edit({avatarImage: ''})}
              >移除</button>}
            </div>
            {avatarError && <p className="companion-custom-error" role="status">{avatarError}</p>}
          </section>
          <section aria-labelledby="display">
            <h2 id="display">显示</h2>
            <div className="settings-group">
            <div className="row">
              <Label htmlFor="rail-size">
                <strong>悬浮窗尺寸</strong>
                <small>调整小伙伴、任务面板和任务行大小</small>
              </Label>
              <Select value={values.size} onValueChange={size => edit({size: size as RailPreferencesState['size']})}>
                <SelectTrigger id="rail-size" data-field="size" aria-label="悬浮窗尺寸"><SelectValue /></SelectTrigger>
                <SelectContent onEscapeKeyDown={event => event.stopPropagation()}>
                  <SelectItem value="small">微型</SelectItem>
                  <SelectItem value="medium">紧凑</SelectItem>
                  <SelectItem value="standard">标准</SelectItem>
                </SelectContent>
              </Select>
            </div>
            {isDesktop() && (
              <div className="row">
                <Label htmlFor="reset-rail-position">
                  <strong>悬浮窗位置</strong>
                  <small role="status" data-error={railResetError ? true : undefined}>
                    {railResetError ? `重置失败：${railResetError}` : '找不到悬浮窗时，把它移回屏幕右下角'}
                  </small>
                </Label>
                <Button
                  id="reset-rail-position"
                  type="button"
                  variant="outline"
                  className="shrink-0 text-[11px]"
                  data-action="reset-rail-position"
                  disabled={railReset === 'busy'}
                  onClick={() => void resetRailPosition()}
                >
                  {railReset === 'busy' ? '正在重置…' : railReset === 'done' ? '已重置' : '重置位置'}
                </Button>
              </div>
            )}
            <div className="row opacity-row">
              <Label htmlFor="window-opacity">
                <strong>悬浮窗透明度</strong>
                <small>100% 完全不透明，55% 更通透；实时作用于整个悬浮窗</small>
              </Label>
              <span className="opacity-control">
                <input
                  id="window-opacity"
                  data-field="window-opacity"
                  type="range"
                  min="55"
                  max="100"
                  step="5"
                  value={values.windowOpacity}
                  aria-label="悬浮窗透明度"
                  onChange={event => edit({windowOpacity: Number(event.target.value)})}
                />
                <output htmlFor="window-opacity">{values.windowOpacity}%</output>
              </span>
            </div>
            </div>
          </section>
          {values.autostartManaged && <section aria-labelledby="menu-bar">
            <h2 id="menu-bar">菜单栏</h2>
            <p className="section-hint">选择状态栏图标；数量在图标右侧分两行紧凑显示，↗ 表示进行中（含等待确认），✓ 表示已完成。</p>
            <div className="tray-icon-grid" role="radiogroup" aria-label="菜单栏图标">
              {trayIconOptions.map(([icon, name]) => <button
                key={icon}
                type="button"
                role="radio"
                data-tray-icon={icon}
                aria-checked={values.trayIcon === icon}
                aria-label={name}
                className="tray-icon-choice"
                onClick={() => edit({trayIcon: icon})}
              >
                <TrayIconPreview icon={icon} />
                <strong>{name}</strong>
              </button>)}
            </div>
            <div className="settings-group">
              <ToggleRow
                field="tray-show-running"
                title="显示进行中数量"
                hint="标记为 ↗，包含执行中与等待确认的任务"
                checked={values.trayShowRunning}
                onChange={trayShowRunning => edit({trayShowRunning})}
              />
              <ToggleRow
                field="tray-show-done"
                title="显示已完成数量"
                hint="标记为 ✓，统计最近 30 分钟内完成的任务"
                checked={values.trayShowDone}
                onChange={trayShowDone => edit({trayShowDone})}
              />
            </div>
          </section>}
          </>}
          {tab === 'agents' && ready && <section aria-label="Agent">
            <IntegrationManager
              disabled={busy || saveState.pending} acquire={autosave.acquire} release={autosave.release} refreshRevision={integrationRevision}
              enabled={values.enabled}
              visibleSources={visibleIntegrationSources}
              discovered={discovered}
              quickAgents={values.quickAgents}
              quickAgentIds={quickAgentIds}
              onQuickAgentChange={(source, checked) => {
                const next = values.quickAgents.filter(id => id !== source);
                if (checked) next.push(source);
                edit({ quickAgents: next });
              }}
              onQuickAgentsReorder={next => edit({ quickAgents: next })}
              onEnabledChange={(source, enabled) => {
                setValues(current => ({...current, enabled: {...current.enabled, [source]: enabled}}));
                autosave.editListening({[source]: enabled});
              }}
            />
          </section>}
          {/* 入口暂未开放（见文件头说明）：如需临时启用，恢复下面一行。
          {ready && <section><CustomIntegrationManager disabled={busy || saveState.pending} acquire={autosave.acquire} release={autosave.release} /></section>}
          */}
          {tab === 'advanced' && <>
          {ready && <HubAdvancedSettings view="advanced" />}
          {values.autostartManaged && <section>
            <h2>启动</h2>
            <div className="settings-group">
            <ToggleRow
              field="autostart"
              title="开机自启"
              hint={values.autostartSupported ? '登录电脑后自动显示悬浮窗' : isDesktop() ? '当前环境不支持开机自启，安装正式版后可开启' : '请在独立桌面应用中设置'}
              hintId="login-hint"
              checked={values.autostart}
              disabled={!values.autostartSupported}
              onChange={autostart => edit({autostart})}
            />
            </div>
          </section>}
          </>}
          {ready && tab === 'notifications' && <HubAdvancedSettings view="notifications" />}
        </fieldset>
      </form>
      <div className="settings-save-feedback" data-error={!!saveState.error}>
        <p role="status" id="save-status">{!ready ? status : saveState.error ? `部分更改可能已生效，请重试：${errorMessage(saveState.error)}` : busy || saveState.pending ? '正在应用…' : '更改实时生效，保存在本机'}</p>
        {!!saveState.error && <Button type="button" variant="outline" data-action="retry-save" onClick={autosave.retry}>重试保存</Button>}
      </div>
      {failed && (
        <Button type="button" variant="outline" data-action="retry" onClick={() => { load().catch(() => {}); }}>重新读取</Button>
      )}
      </section>
    </main>
  );
}
