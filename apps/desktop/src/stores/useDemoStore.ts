import { useCallback, useRef, useState } from 'react';

import {
  buildSimulatedResponse,
  computeCallHash,
  DEFAULT_PROVIDERS,
  DEMO_NOTICE,
} from '../services/ultronBridge';
import type {
  ActiveView,
  AuditEvent,
  AutonomyProfile,
  ChatMessage,
  CoreState,
  PendingApproval,
  ProviderId,
  SessionItem,
  VoiceState,
} from '../types/ultron';
import type { UltronStore } from './types';

const INITIAL_SESSION_ID = 'sess-0001';

const INITIAL_SESSIONS: SessionItem[] = [
  {
    id: INITIAL_SESSION_ID,
    title: 'Análise Arquitetural · Ultron Core',
    providerId: 'claude-code',
    state: 'active',
    project: 'UltronRequest',
    createdAt: '23:00',
  },
  {
    id: 'sess-0002',
    title: 'Negociação ACP · Kiro Provider',
    providerId: 'kiro-acp',
    state: 'idle',
    project: 'UltronRequest',
    createdAt: '23:05',
  },
];

const INITIAL_MESSAGES: ChatMessage[] = [
  {
    id: 'msg-welcome',
    sessionId: INITIAL_SESSION_ID,
    role: 'assistant',
    providerId: 'claude-code',
    text: `Olá. ${DEMO_NOTICE}`,
    timestamp: '23:00',
  },
];

const INITIAL_AUDIT: AuditEvent[] = [
  {
    id: 'evt-1',
    timestamp: '23:00:01',
    type: 'session.created',
    providerId: 'demo',
    summary: 'Interface iniciada em modo demonstração: Core não conectado, eventos simulados',
  },
];

let idSeq = 100;
function nextId(prefix: string): string {
  idSeq += 1;
  return `${prefix}-${idSeq}`;
}

function nowTime(): string {
  return new Date().toLocaleTimeString('pt-BR', {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  });
}

export function useDemoStore(): UltronStore {
  const [coreState, setCoreState] = useState<CoreState>('idle');
  const [activeView, setActiveView] = useState<ActiveView>('hud');
  const [companionMode, setCompanionMode] = useState(false);
  const [profile, setProfile] = useState<AutonomyProfile>('assisted');
  const [activeProvider, setActiveProvider] = useState<ProviderId>('claude-code');
  const [sessions, setSessions] = useState<SessionItem[]>(INITIAL_SESSIONS);
  const [activeSessionId, setActiveSessionId] = useState<string>(INITIAL_SESSION_ID);
  const [messages, setMessages] = useState<ChatMessage[]>(INITIAL_MESSAGES);
  const [auditEvents, setAuditEvents] = useState<AuditEvent[]>(INITIAL_AUDIT);
  // Fila de aprovações: uma pendência nunca é sobrescrita por outra.
  const [approvalQueue, setApprovalQueue] = useState<PendingApproval[]>([]);
  const resolvedApprovals = useRef(new Set<string>());
  const pendingApproval = approvalQueue[0] ?? null;
  const [voiceState, setVoiceState] = useState<VoiceState>('idle');

  const pushAudit = useCallback((event: Omit<AuditEvent, 'id' | 'timestamp'>) => {
    setAuditEvents((prev) => [
      {
        ...event,
        id: nextId('evt'),
        timestamp: nowTime(),
      },
      ...prev.slice(0, 49),
    ]);
  }, []);

  const createSession = useCallback(
    (title?: string) => {
      const id = nextId('sess');
      const newSession: SessionItem = {
        id,
        title: title?.trim() || `Sessão Neural #${id.slice(-3)}`,
        providerId: activeProvider,
        state: 'active',
        project: 'UltronRequest',
        createdAt: nowTime().slice(0, 5),
      };
      setSessions((prev) => [newSession, ...prev]);
      setActiveSessionId(id);
      pushAudit({
        type: 'session.created',
        providerId: activeProvider,
        summary: `Nova sessão ${id} criada no provedor ${activeProvider}`,
      });
      return newSession;
    },
    [activeProvider, pushAudit],
  );

  const sendMessage = useCallback(
    (rawText: string): boolean => {
      const text = rawText.trim();
      if (!text) return false;
      // Com aprovação pendente nada novo é enviado: a decisão vem primeiro.
      if (approvalQueue.length > 0) return false;

      const userMsg: ChatMessage = {
        id: nextId('msg'),
        sessionId: activeSessionId,
        role: 'user',
        text,
        timestamp: nowTime().slice(0, 5),
      };
      setMessages((prev) => [...prev, userMsg]);
      setCoreState('thinking');

      pushAudit({
        type: 'agent.tool.started',
        providerId: 'demo',
        summary: `Simulação: mensagem recebida "${text.slice(0, 36)}" (Core não conectado)`,
      });

      const sim = buildSimulatedResponse(text, activeProvider);
      const assistantId = nextId('msg');
      const fullText = sim.chunks.join('');

      setMessages((prev) => [
        ...prev,
        {
          id: assistantId,
          sessionId: activeSessionId,
          role: 'assistant',
          providerId: activeProvider,
          text: fullText,
          timestamp: nowTime().slice(0, 5),
          sources: sim.sources,
        },
      ]);

      if (sim.requiresApproval) {
        const callHash = computeCallHash(
          activeSessionId,
          activeProvider,
          sim.requiresApproval.tool,
          sim.requiresApproval.input,
        );
        const approval: PendingApproval = {
          id: nextId('appr'),
          sessionId: activeSessionId,
          providerId: activeProvider,
          tool: sim.requiresApproval.tool,
          risk: sim.requiresApproval.risk,
          externalEffect: sim.requiresApproval.externalEffect,
          reason: sim.requiresApproval.reason,
          input: sim.requiresApproval.input,
          callHash,
        };
        setApprovalQueue((prev) => [...prev, approval]);
        setCoreState('approval_required');
        pushAudit({
          type: 'policy.decision',
          providerId: 'demo',
          summary: `Simulação: ${approval.tool} pediria aprovação (${callHash.slice(0, 18)}...)`,
          risk: approval.risk,
          decision: 'require_approval',
        });
      } else {
        setCoreState('idle');
        pushAudit({
          type: 'agent.tool.completed',
          providerId: 'demo',
          summary: 'Simulação: resposta de demonstração, nenhuma ferramenta chamada',
        });
      }
      return true;
    },
    [activeProvider, activeSessionId, approvalQueue.length, pushAudit],
  );

  const resolveApproval = useCallback(
    (approved: boolean, approvalId?: string) => {
      const target = approvalQueue[0];
      if (!target) return;
      // Só resolve a aprovação que está na tela, e só uma vez.
      if (approvalId !== undefined && approvalId !== target.id) return;
      if (resolvedApprovals.current.has(target.id)) return;
      resolvedApprovals.current.add(target.id);

      const remaining = approvalQueue.length - 1;
      setApprovalQueue((prev) => prev.filter((a) => a.id !== target.id));
      setCoreState(remaining > 0 ? 'approval_required' : 'idle');

      pushAudit({
        type: 'policy.decision',
        providerId: 'demo',
        summary: approved
          ? `Simulação: ${target.tool} aprovado pelo operador (${target.callHash.slice(0, 16)}...), nada executado`
          : `Simulação: ${target.tool} negado pelo operador`,
        risk: target.risk,
        decision: approved ? 'allow' : 'deny',
      });
      setMessages((prev) => [
        ...prev,
        {
          id: nextId('msg'),
          sessionId: target.sessionId,
          role: 'system',
          text: approved
            ? `✓ Aprovação registrada para ${target.tool} (hash ${target.callHash.slice(0, 20)}...). Modo demonstração: nada foi executado.`
            : `✕ Execução de ${target.tool} negada pelo usuário. Nenhuma ação externa foi realizada.`,
          timestamp: nowTime().slice(0, 5),
        },
      ]);
    },
    [approvalQueue, pushAudit],
  );

  const togglePushToTalk = useCallback(() => {
    // Efeitos fora do updater do setState: no StrictMode ele roda duas vezes
    // e a auditoria ganhava linhas duplicadas.
    if (voiceState === 'idle') {
      setVoiceState('recording');
      setCoreState('recording');
      pushAudit({
        type: 'voice.command',
        providerId: 'ultron-voice',
        summary: 'Push-to-Talk ativado (demonstração: microfone não é usado)',
      });
    } else {
      setVoiceState('idle');
      setCoreState('idle');
      pushAudit({
        type: 'voice.command',
        providerId: 'ultron-voice',
        summary: 'Push-to-Talk encerrado (demonstração: nenhum áudio foi capturado)',
      });
    }
  }, [pushAudit, voiceState]);

  const clearActiveMessages = useCallback(() => {
    setMessages((prev) => prev.filter((m) => m.sessionId !== activeSessionId));
  }, [activeSessionId]);

  const activeMessages = messages.filter((m) => m.sessionId === activeSessionId);

  return {
    mode: 'demo',
    status: null,
    notice: null,
    dismissNotice: () => {},
    busy: false,
    cancelTurn: () => {},
    emergencyStop: () => {},
    graph: null,
    refreshAudit: () => {},
    refreshGraph: () => {},
    speakReplies: false,
    setSpeakReplies: () => {},
    addFolder: async () => false,
    removeFolder: () => {},
    addMcpServer: async () => false,
    removeMcpServer: () => {},
    agenda: [],
    addAgendaItem: async () => false,
    cancelAgendaItem: () => {},
    timeline: null,
    timelineDaysAgo: 0,
    refreshTimeline: () => {},
    grants: [],
    revokeGrants: () => {},
    voiceInstall: null,
    installVoice: () => {},
    piperInstall: null,
    setTtsEngine: () => {},
    wakeWord: false,
    setWakeWord: () => {},
    procedures: null,
    startRecording: () => {},
    stopRecording: async () => false,
    discardRecording: () => {},
    deleteProcedure: () => {},
    repeatProcedure: () => {},
    providers: DEFAULT_PROVIDERS,
    coreState,
    activeView,
    setActiveView,
    companionMode,
    setCompanionMode,
    nativeWindow: false,
    windowAction: () => {},
    autostart: null,
    setAutostart: () => {},
    profile,
    setProfile,
    activeProvider,
    setActiveProvider,
    sessions,
    activeSessionId,
    setActiveSessionId,
    activeMessages,
    auditEvents,
    pendingApproval,
    queuedApprovals: approvalQueue.length,
    voiceState,
    createSession,
    sendMessage,
    clearActiveMessages,
    resolveApproval,
    togglePushToTalk,
    conversationMode: false,
    toggleConversation: () => {},
  };
}
