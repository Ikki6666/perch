import { agentSessionLink, hasSessionNavigation } from '../monitor/session-link.js';
import type { Session } from '../types/snapshot.js';

export type OpenSessionResult =
  | 'no-link'
  | 'open-failed'
  | 'opened'
  | 'opened-and-closed'
  | 'opened-close-failed'
  | 'opened-close-rejected';

/**
 * Opening a completed task is an acknowledgement: end that exact round only
 * after the target application accepted the navigation. A later round has a
 * different roundId and is therefore never hidden by this action.
 */
export async function openSessionAndDismiss(
  session: Session,
  open: (url: string | null) => unknown,
  close?: (source: string, sessionId: string, roundId: string) => Promise<boolean>,
): Promise<OpenSessionResult> {
  const url = agentSessionLink(session);
  if (!hasSessionNavigation(session)) return 'no-link';
  try {
    await open(url);
  } catch {
    return 'open-failed';
  }
  // The UI presents both successful completion and a cleanly stopped round as
  // "已完成"; acknowledge either terminal card the same way.
  if (!['done', 'aborted'].includes(session.status) || !close) return 'opened';
  try {
    return await close(session.source, session.sessionId, session.roundId)
      ? 'opened-and-closed'
      : 'opened-close-rejected';
  } catch {
    return 'opened-close-failed';
  }
}
