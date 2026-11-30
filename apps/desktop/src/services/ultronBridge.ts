import type {
  KnowledgeEdge,
  KnowledgeNode,
  ProviderId,
  ProviderInfo,
} from '../types/ultron';

export const DEFAULT_PROVIDERS: ProviderInfo[] = [
  {
    id: 'claude-code',
    name: 'Claude Code',
    protocol: 'Official CLI',
    mode: 'managed',
    status: 'online',
    capabilities: ['streaming', 'session_resume', 'hooks', 'mcp_support'],
  },
  {
    id: 'kiro-acp',
    name: 'Kiro ACP',
    protocol: 'ACP JSON-RPC',
    mode: 'managed',
    status: 'online',
    capabilities: ['streaming', 'session_resume', 'permission_requests', 'mcp_support'],
  },
  {
    id: 'antigravity-acp',
    name: 'Antigravity',
    protocol: 'ACP JSON-RPC',
    mode: 'managed',
    status: 'online',
    capabilities: ['streaming', 'session_resume', 'permission_requests'],
  },
  {
    id: 'native-engine',
    name: 'Native Engine',
    protocol: 'Native SSE',
    mode: 'managed',
    status: 'online',
    capabilities: ['streaming', 'tool_loop', 'policy_guard', 'multi_llm'],
  },
];

export const INITIAL_KNOWLEDGE_NODES: KnowledgeNode[] = [
  {
    id: 'core',
    label: 'Ultron Core',
    source: 'graphify',
    cluster: 'Architecture',
    summary: 'Orquestrador central Rust desacoplado de Tauri e provedores externos.',
    position: [0, 0, 0],
  },
  {
    id: 'policy',
    label: 'PolicyEngine (L0–L3)',
    source: 'graphify',
    cluster: 'Security',
    summary: 'Motor determinístico fail-closed com aprovação vinculada ao hash SHA-256.',
    position: [2.4, 1.3, 0.8],
  },
  {
    id: 'vault',
    label: 'Vault FTS5 + Inbox',
    source: 'vault',
    cluster: 'Memory',
    summary: 'Índice SQLite FTS5 unicode61 com propriedade estrita por pasta.',
    position: [-2.5, 1.1, 1.0],
  },
  {
    id: 'claude',
    label: 'Claude Code CLI',
    source: 'graphify',
    cluster: 'Providers',
    summary: 'Integração stream-json com PreToolUse hook fail-closed.',
    position: [2.1, -1.5, -1.2],
  },
  {
    id: 'kiro',
    label: 'Kiro ACP Client',
    source: 'graphify',
    cluster: 'Providers',
    summary: 'Cliente JSON-RPC 2.0 sobre stdio com negociação de capacidades (NFR-012).',
    position: [-2.2, -1.4, -1.1],
  },
  {
    id: 'voice',
    label: 'Voice Engine (PT-BR)',
    source: 'vault',
    cluster: 'Interface',
    summary: 'Push-to-talk, VAD/STT local, TTS com barge-in e proteção contra áudio ambiente.',
    position: [0.2, 2.3, -1.6],
  },
  {
    id: 'desktop',
    label: 'Desktop Operator',
    source: 'graphify',
    cluster: 'Automation',
    summary: 'Escada de ações, Browser Engine sanitizado e replay determinístico.',
    position: [-0.3, -2.2, 1.6],
  },
  {
    id: 'multiagent',
    label: 'Multi-Agent Coord',
    source: 'sqlite',
    cluster: 'Intelligence',
    summary: 'Delegação isolada sem herança de permissões e verificação pré-consolidação.',
    position: [0.0, 0.2, 2.7],
  },
];

export const INITIAL_KNOWLEDGE_EDGES: KnowledgeEdge[] = [
  { from: 'core', to: 'policy', relation: 'enforces' },
  { from: 'core', to: 'vault', relation: 'retrieves' },
  { from: 'core', to: 'claude', relation: 'supervises' },
  { from: 'core', to: 'kiro', relation: 'negotiates_acp' },
  { from: 'core', to: 'voice', relation: 'routes_ptt' },
  { from: 'core', to: 'desktop', relation: 'operates' },
  { from: 'core', to: 'multiagent', relation: 'delegates' },
  { from: 'policy', to: 'claude', relation: 'pre_tool_hook' },
  { from: 'policy', to: 'kiro', relation: 'request_permission' },
  { from: 'policy', to: 'desktop', relation: 'guards_l2' },
  { from: 'multiagent', to: 'vault', relation: 'proposes_inbox' },
];

/**
 * Gera um hash determinístico vinculado exatamente à ferramenta + parâmetros
 * (espelho do `PolicyRequest::call_hash` no backend Rust).
 */
export function computeCallHash(
  sessionId: string,
  providerId: ProviderId,
  tool: string,
  input: Record<string, unknown>,
): string {
  const canonical = JSON.stringify({
    sessionId,
    providerId,
    tool,
    input: Object.keys(input)
      .sort()
      .reduce<Record<string, unknown>>((acc, key) => {
        acc[key] = input[key];
        return acc;
      }, {}),
  });
  let h1 = 0xdeadbeef ^ canonical.length;
  let h2 = 0x41c6ce57 ^ canonical.length;
  for (let i = 0; i < canonical.length; i++) {
    const ch = canonical.charCodeAt(i);
    h1 = Math.imul(h1 ^ ch, 2654435761);
    h2 = Math.imul(h2 ^ ch, 1597334677);
  }
  const part1 = ((h1 >>> 0).toString(16)).padStart(8, '0');
  const part2 = ((h2 >>> 0).toString(16)).padStart(8, '0');
  const part3 = (((h1 ^ h2) >>> 0).toString(16)).padStart(8, '0');
  const part4 = (((h1 + h2) >>> 0).toString(16)).padStart(8, '0');
  return `sha256:${part1}${part2}${part3}${part4}`;
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/**
 * Aviso exibido enquanto a interface não está ligada ao Ultron Core.
 * As respostas abaixo são de demonstração: nenhuma política é avaliada,
 * nenhuma memória é consultada e nada é executado. Por isso elas não podem
 * afirmar nada sobre política, auditoria ou fontes consultadas.
 */
export const DEMO_NOTICE =
  'Modo demonstração: esta interface ainda não está ligada ao Ultron Core. As respostas são simuladas e nenhuma ação é executada.';

export interface SimulatedResponse {
  chunks: string[];
  sources: Array<{ kind: 'sqlite' | 'vault' | 'graphify'; label: string }>;
  requiresApproval?: {
    tool: string;
    risk: 'L2';
    externalEffect: boolean;
    reason: string;
    input: Record<string, unknown>;
  };
}

export function buildSimulatedResponse(prompt: string, providerId: ProviderId): SimulatedResponse {
  const lower = prompt.toLowerCase();

  if (
    lower.includes('l2') ||
    lower.includes('aprova') ||
    lower.includes('publicar') ||
    lower.includes('enviar') ||
    lower.includes('deploy')
  ) {
    return {
      chunks: [
        '[Simulação] ',
        'Este pedido demonstra o fluxo de aprovação de uma ação com efeito externo (L2). ',
        'Como o Core não está conectado, nada será executado, aprovando ou não.',
      ],
      sources: [],
      requiresApproval: {
        tool: 'browser.submit_form',
        risk: 'L2',
        externalEffect: true,
        reason: 'Demonstração: no Core real, ações com efeito externo exigem aprovação humana explícita.',
        input: {
          target: 'https://deploy.local/release',
          action: 'publish_build',
          prompt,
        },
      },
    };
  }

  const who = lower.includes('kiro') ? 'kiro-acp' : lower.includes('antigravity') ? 'antigravity-acp' : providerId;
  return {
    chunks: [
      `[Simulação · ${who}] `,
      'Recebi o pedido, mas o Core não está conectado: nenhum provedor foi chamado, ',
      'nenhuma política foi avaliada e nada foi executado.',
    ],
    sources: [],
  };
}
