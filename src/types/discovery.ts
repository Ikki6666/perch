export type AgentEvidenceKind = 'app' | 'cli' | 'data' | 'detected';

export interface AgentEvidence {
  kind: AgentEvidenceKind;
  detail: string;
}

export interface DiscoveredAgent {
  id: string;
  name: string;
  supported: boolean;
  evidence: AgentEvidence[];
}
