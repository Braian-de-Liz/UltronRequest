export type CoreState =
  | 'idle'
  | 'thinking'
  | 'recording'
  | 'tool_executing'
  | 'approval_required';

export type AutonomyProfile =
  | 'observer'
  | 'assisted'
  | 'trusted_project'
  | 'autonomous_sandbox';

export type RiskLevel = 'L0' | 'L1' | 'L2' | 'L3';

export type ProviderId = 'claude-code' | 'kiro-acp' | 'native-engine';

export type VoiceState = 'idle' | 'recording' | 'transcribing';

export type ActiveView = 'hud' | 'graph' | 'monitor';

export interface ProviderInfo {
  id: ProviderId;
  name: string;
  protocol: 'Official CLI' | 'ACP JSON-RPC' | 'Native SSE';
  mode: 'managed' | 'connected' | 'observed';
  status: 'online' | 'degraded' | 'standby';
  capabilities: string[];
}

export interface SessionItem {
  id: string;
  title: string;
  providerId: ProviderId;
  state: 'active' | 'idle' | 'interrupted';
  project: string;
  createdAt: string;
}

export interface ChatMessage {
  id: string;
  sessionId: string;
  role: 'user' | 'assistant' | 'system';
  text: string;
  providerId?: ProviderId;
  timestamp: string;
  streaming?: boolean;
  sources?: Array<{ kind: 'sqlite' | 'vault' | 'graphify'; label: string }>;
}

export interface AuditEvent {
  id: string;
  timestamp: string;
  type:
    | 'session.created'
    | 'agent.tool.started'
    | 'agent.tool.completed'
    | 'policy.decision'
    | 'vault.retrieved'
    | 'acp.negotiated'
    | 'voice.command';
  providerId: string;
  summary: string;
  risk?: RiskLevel;
  decision?: 'allow' | 'deny' | 'require_approval';
}

export interface PendingApproval {
  id: string;
  sessionId: string;
  providerId: ProviderId;
  tool: string;
  risk: RiskLevel;
  externalEffect: boolean;
  reason: string;
  input: Record<string, unknown>;
  callHash: string;
}

export interface KnowledgeNode {
  id: string;
  label: string;
  source: 'vault' | 'graphify' | 'sqlite';
  cluster: string;
  summary: string;
  position: [number, number, number];
}

export interface KnowledgeEdge {
  from: string;
  to: string;
  relation: string;
}
