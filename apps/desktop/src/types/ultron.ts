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

export type ProviderId = 'claude-code' | 'kiro-acp' | 'antigravity-acp' | 'native-engine';

/**
 * - `listening`: conversa contínua, microfone aberto esperando a fala
 * - `recording`: captando a fala (Push-to-Talk ou depois de detectada)
 * - `speaking`: o Ultron está falando a resposta
 */
export type VoiceState = 'idle' | 'listening' | 'recording' | 'transcribing' | 'speaking';

export type ActiveView = 'hud' | 'today' | 'graph' | 'monitor';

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
  type: string;
  providerId: string;
  summary: string;
  risk?: RiskLevel;
  decision?: 'allow' | 'deny' | 'require_approval';
}

export interface PendingApproval {
  id: string;
  sessionId: string;
  providerId: string;
  tool: string;
  risk: RiskLevel;
  /** Indefinido quando o Core não informa. */
  externalEffect?: boolean;
  reason: string;
  input: Record<string, unknown>;
  callHash: string;
  /** Aceita "aprovar por um tempo" (ação sem efeito externo). */
  grantable?: boolean;
  /** Programa e título da janela onde a ação cairia. */
  target?: string;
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
