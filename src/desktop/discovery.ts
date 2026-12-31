import { desktopCommand, isDesktop } from './host.js';
import type { DiscoveredAgent } from '../types/discovery.js';

/**
 * Reads local installation evidence once. `null` means discovery itself is
 * unavailable (browser preview or native error), not that the machine has no
 * agents; callers keep their legacy list only in that failure case.
 */
export async function discoverAgents(): Promise<DiscoveredAgent[] | null> {
  if (!isDesktop()) return null;
  try {
    const value = await desktopCommand('discover_agents');
    return Array.isArray(value) ? value : null;
  } catch {
    return null;
  }
}
