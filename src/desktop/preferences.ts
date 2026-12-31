import { desktopCommand, isDesktop, onRailPreferences } from './host.js';
import type { QuickAgentId, RailPreferences, RailPreferencesState } from '../types/settings.js';
import type { TrayIconId } from '../types/settings.js';

const key = 'astra.desktop.preferences.v1';

const quickAgentIds: QuickAgentId[] = ['codex', 'workbuddy', 'dsh'];
const trayIconIds: TrayIconId[] = ['bird', 'cat', 'spark', 'paw'];

export const defaultPreferences = (): RailPreferences => ({
  avatarStyle: 'animal',
  avatarSlot: 0,
  avatarImage: '',
  visibleCount: 8,
  animation: true,
  size: 'small',
  quickAgents: [...quickAgentIds],
  trayIcon: 'bird',
  trayShowRunning: true,
  trayShowDone: true,
  windowOpacity: 100,
});

/**
 * Runtime guard for values arriving from storage, the native command or a form.
 * Callers hold typed data, but JS callers and persisted JSON do not, so the
 * checks stay.
 */
export function validatePreferences(value: RailPreferences): RailPreferences {
  const size = value.size ?? 'small'; // Existing saved settings predate the size option.
  const quickAgents = value.quickAgents ?? [...quickAgentIds];
  const avatarSlot = value.avatarSlot ?? 0;
  const avatarImage = typeof value.avatarImage === 'string' ? value.avatarImage : '';
  const trayIcon = (value.trayIcon as string | undefined) === 'agent-hub' ? 'bird' : value.trayIcon ?? 'bird';
  const trayShowRunning = value.trayShowRunning ?? true;
  const trayShowDone = value.trayShowDone ?? true;
  const windowOpacity = value.windowOpacity ?? 100;
  if (!['animal', 'bot'].includes(value.avatarStyle) || !Number.isInteger(avatarSlot) || avatarSlot < 0 || avatarSlot > 9 || avatarImage.length > 400_000 || avatarImage !== '' && !/^data:image\/(png|jpeg|webp|gif);base64,[A-Za-z0-9+/=]+$/.test(avatarImage) || !Number.isInteger(value.visibleCount) || value.visibleCount < 3 || value.visibleCount > 16 || typeof value.animation !== 'boolean' || !['small', 'medium', 'standard'].includes(size) || !Array.isArray(quickAgents) || quickAgents.length > 3 || new Set(quickAgents).size !== quickAgents.length || quickAgents.some(id => !quickAgentIds.includes(id)) || !trayIconIds.includes(trayIcon) || typeof trayShowRunning !== 'boolean' || typeof trayShowDone !== 'boolean' || !Number.isInteger(windowOpacity) || windowOpacity < 55 || windowOpacity > 100) throw Error('悬浮窗设置无效');
  return { avatarStyle: value.avatarStyle, avatarSlot, avatarImage, visibleCount: value.visibleCount, animation: value.animation, size, quickAgents: [...quickAgents], trayIcon, trayShowRunning, trayShowDone, windowOpacity };
}

const browserFallback = (preferences: RailPreferences): RailPreferencesState => ({ ...preferences, autostart: false, autostartSupported: false, autostartManaged: true });

export async function loadPreferences(): Promise<RailPreferencesState> {
  if (isDesktop()) return desktopCommand('rail_settings_get');
  const stored: unknown = JSON.parse(localStorage.getItem(key) || 'null');
  return browserFallback(validatePreferences((stored || defaultPreferences()) as RailPreferences));
}

export async function savePreferences(value: RailPreferences & {autostart: boolean}): Promise<RailPreferencesState> {
  const preferences = validatePreferences(value);
  if (isDesktop()) return desktopCommand('rail_settings_set', { preferences, autostart: value.autostart });
  localStorage.setItem(key, JSON.stringify(preferences));
  return browserFallback(preferences);
}

/** Merge only edited fields into a fresh read from the shared settings host. */
export async function savePreferencePatch(patch: Partial<RailPreferences & {autostart: boolean}>): Promise<RailPreferencesState> {
  return savePreferences({...await loadPreferences(), ...patch});
}

export function watchPreferences(callback: (state: RailPreferencesState) => void) {
  const release = onRailPreferences(callback);
  const storage = (event: StorageEvent) => { if (event.key === key) loadPreferences().then(callback).catch(() => {}); };
  window.addEventListener('storage', storage);

  return () => { release(); window.removeEventListener('storage', storage); };
}
