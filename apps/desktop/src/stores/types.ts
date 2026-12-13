import type { NewAgendaItem } from '../components/AgendaPanel';
import type { NewMcpServer } from '../components/McpServersPanel';
import type {
  AgendaItemDto,
  AppStatusDto,
  GrantDto,
  ProceduresDto,
  TimelineDto,
} from '../services/backend';
import type {
  ActiveView,
  AuditEvent,
  AutonomyProfile,
  ChatMessage,
  CoreState,
  KnowledgeEdge,
  KnowledgeNode,
  PendingApproval,
  ProviderId,
  ProviderInfo,
  SessionItem,
  VoiceState,
} from '../types/ultron';

/** Download da voz em andamento. */
export interface VoiceInstall {
  stage: 'model' | 'program';
  downloaded: number;
  total: number | null;
}

/** O que a interface usa, venha do Core real ou do modo demonstração. */
export interface UltronStore {
  mode: 'demo' | 'core';
  /** Estado do Core (provedores, vault, voz); `null` no modo demonstração. */
  status: AppStatusDto | null;
  /** Aviso para o usuário (provedor indisponível, erro de turno…). */
  notice: string | null;
  dismissNotice: () => void;
  /** Há um turno em andamento na sessão ativa. */
  busy: boolean;
  cancelTurn: () => void;
  /** Parada de emergência: cancela tudo, nega aprovações e bloqueia o Ultron até a próxima mensagem. */
  emergencyStop: () => void;
  /** Grafo do vault; `null` quando não há (ou no modo demonstração). */
  graph: { nodes: KnowledgeNode[]; edges: KnowledgeEdge[] } | null;
  refreshAudit: () => void;
  refreshGraph: () => void;
  speakReplies: boolean;
  setSpeakReplies: (on: boolean) => void;
  /** Libera uma pasta para arquivos; `false` se o Core recusou. */
  addFolder: (path: string) => Promise<boolean>;
  removeFolder: (path: string) => void;
  /** Grava uma conexão MCP; `false` se o Core recusou. */
  addMcpServer: (server: NewMcpServer) => Promise<boolean>;
  removeMcpServer: (name: string) => void;
  /** Lembretes e tarefas agendadas. */
  agenda: AgendaItemDto[];
  addAgendaItem: (item: NewAgendaItem) => Promise<boolean>;
  cancelAgendaItem: (id: string) => void;
  /** Linha do tempo de um dia; `null` antes de carregar ou no modo demonstração. */
  timeline: TimelineDto | null;
  timelineDaysAgo: number;
  refreshTimeline: (daysAgo?: number) => void;
  /** Aprovações com prazo em vigor. */
  grants: GrantDto[];
  revokeGrants: () => void;
  /** Download da voz (primeira vez); `null` fora dele. */
  voiceInstall: VoiceInstall | null;
  installVoice: () => void;
  /** Download da voz natural (Piper); `null` fora dele. */
  piperInstall: { downloaded: number; total: number | null } | null;
  /** Troca a voz de saída; o Piper é baixado na primeira escolha. */
  setTtsEngine: (engine: 'system' | 'piper') => void;
  /** Escuta a palavra "Ultron" com a conversa desligada. */
  wakeWord: boolean;
  setWakeWord: (on: boolean) => void;
  /** Gravação e procedimentos salvos; `null` no modo demonstração. */
  procedures: ProceduresDto | null;
  startRecording: () => void;
  stopRecording: (name: string) => Promise<boolean>;
  discardRecording: () => void;
  deleteProcedure: (slug: string) => void;
  repeatProcedure: (title: string) => void;

  providers: ProviderInfo[];
  coreState: CoreState;
  activeView: ActiveView;
  setActiveView: (view: ActiveView) => void;
  companionMode: boolean;
  setCompanionMode: (on: boolean) => void;
  /** Janela sem a barra nativa: a interface desenha os próprios botões. */
  nativeWindow: boolean;
  windowAction: (action: WindowAction) => void;
  /** Iniciar com o sistema; `null` fora do app desktop. */
  autostart: boolean | null;
  setAutostart: (on: boolean) => void;
  profile: AutonomyProfile;
  setProfile: (profile: AutonomyProfile) => void;
  activeProvider: ProviderId;
  setActiveProvider: (id: ProviderId) => void;
  sessions: SessionItem[];
  activeSessionId: string;
  setActiveSessionId: (id: string) => void;
  activeMessages: ChatMessage[];
  auditEvents: AuditEvent[];
  pendingApproval: PendingApproval | null;
  queuedApprovals: number;
  voiceState: VoiceState;
  createSession: (title?: string) => unknown;
  /** `false` quando o envio é recusado (ex.: aprovação pendente). */
  sendMessage: (text: string) => boolean;
  clearActiveMessages: () => void;
  /** `grantMinutes`: aprova a mesma ferramenta nesta conversa por um tempo. */
  resolveApproval: (approved: boolean, approvalId?: string, grantMinutes?: number) => void;
  togglePushToTalk: () => void;
  /** Conversa contínua: ouve, responde falando e volta a ouvir sozinho. */
  conversationMode: boolean;
  toggleConversation: () => void;
}

export type WindowAction = 'minimize' | 'maximize' | 'close';
