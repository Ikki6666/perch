import * as React from 'react';
import { Button } from '@/components/ui/button';
import { Switch } from '@/components/ui/switch';
import { enableNotifications, hostFetch } from '../host.js';
import type { Settings } from '@/types/settings.js';

async function readSettings(): Promise<Settings> {
  const response = await hostFetch('/api/settings');
  const value = await response.json();
  if (!response.ok) throw Error((value as { error?: string })?.error || '读取设置失败');
  return value as Settings;
}

async function writeSettings(value: Settings): Promise<Settings> {
  const response = await hostFetch('/api/settings', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(value),
  });
  const result = await response.json();
  if (!response.ok) throw Error((result as { error?: string })?.error || '保存设置失败');
  return result as Settings;
}

export function HubAdvancedSettings({view = 'all'}: {view?: 'all' | 'notifications' | 'advanced'}) {
  const [settings, setSettings] = React.useState<Settings | null>(null);
  const [paths, setPaths] = React.useState('');
  const [message, setMessage] = React.useState('');
  const [busy, setBusy] = React.useState(false);

  React.useEffect(() => {
    void readSettings().then(value => {
      setSettings(value);
      setPaths((value.sources.codex.additionalPaths || []).join('\n'));
    }).catch(error => setMessage(String(error)));
  }, []);

  async function save(mutator: (value: Settings) => void) {
    if (busy) return;
    setBusy(true);
    setMessage('');
    try {
      const latest = await readSettings();
      mutator(latest);
      setSettings(await writeSettings(latest));
      setMessage('已保存在本机');
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  if (!settings) {
    const heading = view === 'notifications' ? '通知与免打扰' : view === 'advanced' ? '接入与多目录' : '通知与多目录';
    return <section><h2>{heading}</h2><p className="integration-message">{message || '正在读取…'}</p></section>;
  }

  const notification = settings.notifications;
  const quiet = settings.schedule;
  const dshCommand = 'dsh plugin --profile desktop add "/Applications/Perch.app/Contents/Resources/dsh-plugin"';
  return <>
    {(view === 'all' || view === 'notifications') && <section aria-labelledby="notifications">
      <h2 id="notifications">通知与免打扰</h2>
      <div className="settings-group">
        <label className="row">
          <span><strong>桌面通知</strong><small>统一提醒等待审批、等待回复、完成与失败</small></span>
          <Switch data-field="desktop-notifications" checked={notification.desktop} disabled={busy} onCheckedChange={async checked => {
            if (checked) {
              const permission = await enableNotifications();
              if (permission !== 'granted') {
                setMessage('系统未授予通知权限');
                return;
              }
            }
            await save(value => { value.notifications.desktop = checked; });
          }} />
        </label>
        {(['wait', 'done', 'error'] as const).map(kind => <label className="row" key={kind}>
          <span><strong>{kind === 'wait' ? '等待提醒' : kind === 'done' ? '完成提醒' : '失败提醒'}</strong><small>仅本机状态变化触发，重复事件自动去重</small></span>
          <Switch checked={notification[kind]} disabled={busy} onCheckedChange={checked => void save(value => { value.notifications[kind] = checked; })} />
        </label>)}
        <label className="row">
          <span><strong>通知声音</strong><small>跟随 macOS 系统提示音</small></span>
          <Switch checked={notification.sound} disabled={busy} onCheckedChange={checked => void save(value => { value.notifications.sound = checked; })} />
        </label>
        <label className="row">
          <span><strong>免打扰时段</strong><small>支持跨午夜；时段内只更新窗口，不弹系统通知</small></span>
          <Switch checked={quiet.enabled} disabled={busy} onCheckedChange={checked => void save(value => { value.schedule.enabled = checked; })} />
        </label>
        <div className="row">
          <span><strong>安静时间</strong><small>例如 23:00 到 08:00</small></span>
          <span className="flex items-center gap-2">
            <input className="rounded-md border border-line bg-secondary px-2 py-1 text-[11px]" type="time" value={quiet.start} disabled={busy} onChange={event => setSettings({ ...settings, schedule: { ...quiet, start: event.target.value } })} />
            <span>–</span>
            <input className="rounded-md border border-line bg-secondary px-2 py-1 text-[11px]" type="time" value={quiet.end} disabled={busy} onChange={event => setSettings({ ...settings, schedule: { ...quiet, end: event.target.value } })} />
            <Button type="button" variant="outline" disabled={busy || quiet.start === quiet.end} onClick={() => void save(value => { value.schedule.start = quiet.start; value.schedule.end = quiet.end; })}>保存</Button>
          </span>
        </div>
      </div>
    </section>}
    {(view === 'all' || view === 'advanced') && <>
    <section aria-labelledby="dsh-observer">
      <h2 id="dsh-observer">DSH 精确审批（可选）</h2>
      <div className="settings-group">
        <p className="settings-help">Perch 默认只读 DSH 会话投影，不修改 DSH 配置。需要精确识别审批弹窗时，可自行安装随应用附带的只读观察插件，然后重启 DSH：</p>
        <div className="settings-command">
          <code>{dshCommand}</code>
          <Button type="button" variant="outline" onClick={() => {
            void navigator.clipboard.writeText(dshCommand).then(() => setMessage('DSH 插件安装命令已复制')).catch(() => setMessage('复制失败，请手动选择命令'));
          }}>复制命令</Button>
        </div>
        <p className="settings-help">先在 DSH 菜单「管理 dsh 命令…」中安装 Desktop 命令；若菜单提示被其他版本遮蔽，请用其显示的完整路径替换开头的 <code>dsh</code>。插件只把轮次、审批与提问事件追加到本机私有事件文件，不上传数据，也不会替用户批准操作。</p>
      </div>
    </section>
    <section aria-labelledby="codex-homes">
      <h2 id="codex-homes">Codex 多个 CODEX_HOME</h2>
      <div className="settings-group">
        <label className="row items-start">
          <span><strong>附加数据目录</strong><small>每行一个绝对路径或 ~/ 路径；仅在点击“安装 Hooks”后才会写入对应目录</small></span>
          <textarea className="min-h-20 w-52 rounded-lg border border-line bg-secondary p-2 font-mono text-[10px]" value={paths} disabled={busy} placeholder="~/.codex-profiles/shanghai/codex-home" onChange={event => setPaths(event.target.value)} />
        </label>
        <div className="row">
          <span><strong>保存目录列表</strong><small>不修改 Codex 配置；只更新本应用的监听范围</small></span>
          <Button type="button" variant="outline" disabled={busy} onClick={() => void save(value => {
            value.sources.codex.additionalPaths = paths.split(/\r?\n/).map(item => item.trim()).filter(Boolean);
          })}>保存目录</Button>
        </div>
      </div>
    </section>
    </>}
    <p className="integration-message" role="status">{message}</p>
  </>;
}
