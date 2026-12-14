/**
 * Conexão da interface com o Ultron Core.
 *
 * - No app desktop (Tauri): `invoke('ultron_invoke')` e o evento `ultron://event`.
 * - No navegador com a ponte de desenvolvimento (`ultron-bridge`):
 *   `POST /invoke/<comando>` e Server-Sent Events em `/events`.
 * - Sem nenhum dos dois, não há backend e a interface fica em modo demonstração.
 *
 * Os dois transportes usam os mesmos comandos e devolvem os mesmos dados.
 */

export interface ProviderDto {
  id: string;
  name: string;
  kind: 'agent' | 'native';
  available: boolean;
  detail: string;
  model: string | null;
}

export interface AppStatusDto {
  project: string;
  projectRoot: string;
  dataDir: string;
  profile: string;
  providers: ProviderDto[];
  vault: { configured: boolean; available: boolean; notes: number; detail: string };
  mcp: string | null;
  voice: {
    stt: boolean;
    tts: boolean;
    detail: string;
    /** O Ultron baixa a transcrição sozinho (ausente em Cores antigos). */
    canInstall?: boolean;
    installing?: boolean;
    /** Voz de saída em uso: do sistema, Piper (natural) ou a do `tts_command` (ausente em Cores antigos). */
    ttsEngine?: 'system' | 'piper' | 'custom';
    /** O Ultron consegue instalar ou usar o Piper neste sistema. */
    piperAvailable?: boolean;
    piperInstalled?: boolean;
    piperInstalling?: boolean;
  };
  desktopWindows: boolean;
  desktopInput: boolean;
  /** Programas com CLI do CLI-Anything no PATH (ausente em Cores antigos). */
  cliTools?: string[];
  /** Pastas onde o Ultron mexe em arquivos (ausente em Cores antigos). */
  folders?: FoldersDto;
  /** Servidores MCP externos ligados ao Ultron (ausente em Cores antigos). */
  mcpServers?: McpServerDto[];
}

export interface GrantDto {
  sessionId: string;
  providerId: string;
  tool: string;
  until: string;
  untilLabel: string;
}

export interface TimelineEntryDto {
  time: string;
  kind: string;
  provider: string | null;
  text: string;
  sessionId: string;
}

export interface TimelineDto {
  date: string;
  dateLabel: string;
  counts: { conversations: number; actions: number; approvals: number; denied: number; autoApproved: number };
  entries: TimelineEntryDto[];
}

export interface ProceduresDto {
  /** Passos gravados até agora; `null` sem gravação. */
  recording: number | null;
  saved: Array<{ slug: string; title: string; steps: number; createdAt: string }>;
}

export interface AgendaItemDto {
  id: string;
  shortId: string;
  kind: 'reminder' | 'task';
  text: string;
  due: string;
  dueLabel: string;
  repeat: string;
  repeatLabel: string;
  origin: string;
}

export interface McpServerDto {
  name: string;
  connected: boolean;
  tools: number;
  detail: string;
  kind: string;
}

export interface FoldersDto {
  /** Todas as liberadas: a pasta pessoal e as extras. */
  roots: string[];
  /** As extras, que dá para tirar. */
  extra: string[];
  /** Pastas protegidas (segredos, dados do Ultron) dentro delas. */
  protected: number;
}

export interface SessionDto {
  id: string;
  title: string;
  state: string;
  createdAt: string;
  updatedAt: string;
}

export interface MessageDto {
  id: string;
  sessionId: string;
  role: 'user' | 'assistant';
  text: string;
  createdAt: string;
  interrupted: boolean;
}

export interface ApprovalDto {
  id: string;
  sessionId: string;
  providerId: string;
  tool: string;
  input: Record<string, unknown>;
  callHash: string;
  reason: string;
  /** Aceita aprovação com prazo (ausente em Cores antigos). */
  grantable?: boolean;
  /** Programa e título da janela-alvo (digitar, teclar). */
  target?: string;
}

export interface AuditDto {
  id: string;
  timestamp: string;
  kind: string;
  providerId: string;
  summary: string;
  decision: string | null;
}

export interface GraphDto {
  available: boolean;
  nodes: Array<{ id: string; label: string; group: string; summary: string }>;
  edges: Array<{ from: string; to: string; relation: string }>;
}

export interface UiEventDto {
  id?: string;
  kind: string;
  sessionId?: string;
  timestamp?: string;
  providerId?: string | null;
  payload?: Record<string, unknown>;
}

export interface Backend {
  readonly transport: 'tauri' | 'bridge';
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  /** Assina os eventos do Core; devolve a função que cancela. */
  listen(onEvent: (event: UiEventDto) => void): () => void;
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function tauriBackend(): Backend {
  return {
    transport: 'tauri',
    async invoke<T>(command: string, args: Record<string, unknown> = {}) {
      const { invoke } = await import('@tauri-apps/api/core');
      return invoke<T>('ultron_invoke', { command, args });
    },
    listen(onEvent) {
      let stop: (() => void) | null = null;
      let cancelled = false;
      void import('@tauri-apps/api/event').then(({ listen }) =>
        listen<UiEventDto>('ultron://event', (e) => onEvent(e.payload)).then((unlisten) => {
          if (cancelled) unlisten();
          else stop = unlisten;
        }),
      );
      return () => {
        cancelled = true;
        stop?.();
      };
    },
  };
}

export function bridgeBackend(baseUrl: string, token: string): Backend {
  const base = baseUrl.replace(/\/$/, '');
  return {
    transport: 'bridge',
    async invoke<T>(command: string, args: Record<string, unknown> = {}) {
      const res = await fetch(`${base}/invoke/${command}`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-ultron-token': token },
        body: JSON.stringify(args),
      });
      const body = (await res.json()) as { ok: boolean; value?: T; error?: string };
      if (!body.ok) throw new Error(body.error ?? `falha em ${command}`);
      return body.value as T;
    },
    listen(onEvent) {
      const source = new EventSource(`${base}/events?token=${encodeURIComponent(token)}`);
      source.onmessage = (msg) => {
        try {
          onEvent(JSON.parse(msg.data) as UiEventDto);
        } catch {
          /* evento malformado: ignora */
        }
      };
      return () => source.close();
    },
  };
}

/** Configuração da ponte: `?bridge=…&token=…` na URL ou variáveis do Vite. */
function bridgeFromEnvironment(): Backend | null {
  if (typeof window === 'undefined') return null;
  const params = new URLSearchParams(window.location.search);
  let url = params.get('bridge');
  let token = params.get('token');
  try {
    if (url && token) {
      sessionStorage.setItem('ultron.bridge', JSON.stringify({ url, token }));
    } else {
      const saved = sessionStorage.getItem('ultron.bridge');
      if (saved) ({ url, token } = JSON.parse(saved) as { url: string; token: string });
    }
  } catch {
    /* sessionStorage indisponível: usa só a URL */
  }
  const env = (import.meta as { env?: Record<string, string | undefined> }).env ?? {};
  url = url ?? env.VITE_ULTRON_BRIDGE_URL ?? null;
  token = token ?? env.VITE_ULTRON_BRIDGE_TOKEN ?? null;
  return url && token ? bridgeBackend(url, token) : null;
}

let cached: Backend | null | undefined;

/** O backend desta janela, ou `null` para o modo demonstração. */
export function detectBackend(): Backend | null {
  if (cached === undefined) {
    cached = isTauriRuntime() ? tauriBackend() : bridgeFromEnvironment();
  }
  return cached;
}

/** Só para testes. */
export function setBackendForTests(backend: Backend | null | undefined): void {
  cached = backend;
}
