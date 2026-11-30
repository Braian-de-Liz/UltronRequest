import { useCallback, useState } from 'react';

import {
  buildSimulatedResponse,
  computeCallHash,
  DEFAULT_PROVIDERS,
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
    text: 'ULTRON Neural Core online. 10 fases de engenharia verificadas (Core, PolicyEngine, Memory FTS5, MCP Loopback, Desktop Operator, Voice PT-BR, Kiro ACP e Multi-Agent). Pronto para comandos.',
    timestamp: '23:00',
    sources: [
      { kind: 'sqlite', label: 'Core SQLite WAL' },
      { kind: 'vault', label: 'Vault FTS5' },
    ],
  },
];

const INITIAL_AUDIT: AuditEvent[] = [
  {
    id: 'evt-1',
    timestamp: '23:00:01',
    type: 'session.created',
    providerId: 'core',
    summary: 'Sessão sess-0001 iniciada (local-first, zero rede obrigatória)',
  },
  {
    id: 'evt-2',
    timestamp: '23:00:02',
    type: 'acp.negotiated',
    providerId: 'kiro-acp',
    summary: 'Capacidades ACP negociadas: streaming, session_resume, permission_requests',
  },
  {
    id: 'evt-3',
    timestamp: '23:00:04',
    type: 'policy.decision',
    providerId: 'claude-code',
    summary: 'vault_search("arquitetura") -> Allow',
    risk: 'L0',
    decision: 'allow',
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

export function useUltronStore() {
  const [coreState, setCoreState] = useState<CoreState>('idle');
  const [activeView, setActiveView] = useState<ActiveView>('hud');
  const [companionMode, setCompanionMode] = useState(false);
  const [profile, setProfile] = useState<AutonomyProfile>('assisted');
  const [activeProvider, setActiveProvider] = useState<ProviderId>('claude-code');
  const [sessions, setSessions] = useState<SessionItem[]>(INITIAL_SESSIONS);
  const [activeSessionId, setActiveSessionId] = useState<string>(INITIAL_SESSION_ID);
  const [messages, setMessages] = useState<ChatMessage[]>(INITIAL_MESSAGES);
  const [auditEvents, setAuditEvents] = useState<AuditEvent[]>(INITIAL_AUDIT);
  const [pendingApproval, setPendingApproval] = useState<PendingApproval | null>(null);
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
    (rawText: string) => {
      const text = rawText.trim();
      if (!text) return;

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
        type: 'vault.retrieved',
        providerId: activeProvider,
        summary: `Recuperação contextual FTS5 + SQLite para "${text.slice(0, 36)}"`,
        risk: 'L0',
        decision: 'allow',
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
        setPendingApproval(approval);
        setCoreState('approval_required');
        pushAudit({
          type: 'policy.decision',
          providerId: activeProvider,
          summary: `${approval.tool} -> RequireApproval (${callHash.slice(0, 18)}...)`,
          risk: approval.risk,
          decision: 'require_approval',
        });
      } else {
        setCoreState('idle');
        pushAudit({
          type: 'agent.tool.completed',
          providerId: activeProvider,
          summary: `Turno concluído em ${activeProvider}`,
          risk: 'L1',
          decision: 'allow',
        });
      }
    },
    [activeProvider, activeSessionId, pushAudit],
  );

  const resolveApproval = useCallback(
    (approved: boolean) => {
      if (!pendingApproval) return;
      const target = pendingApproval;
      setPendingApproval(null);

      if (approved) {
        setCoreState('tool_executing');
        pushAudit({
          type: 'policy.decision',
          providerId: target.providerId,
          summary: `APROVADO (${target.callHash.slice(0, 16)}...) -> ${target.tool} executado`,
          risk: target.risk,
          decision: 'allow',
        });
        setMessages((prev) => [
          ...prev,
          {
            id: nextId('msg'),
            sessionId: target.sessionId,
            role: 'system',
            text: `✓ Aprovação concedida para ${target.tool} (hash ${target.callHash.slice(0, 20)}...). Execução concluída e auditada.`,
            timestamp: nowTime().slice(0, 5),
          },
        ]);
        setCoreState('idle');
      } else {
        setCoreState('idle');
        pushAudit({
          type: 'policy.decision',
          providerId: target.providerId,
          summary: `NEGADO pelo operador -> ${target.tool} bloqueado`,
          risk: target.risk,
          decision: 'deny',
        });
        setMessages((prev) => [
          ...prev,
          {
            id: nextId('msg'),
            sessionId: target.sessionId,
            role: 'system',
            text: `✕ Execução de ${target.tool} negada pelo usuário. Nenhuma ação externa foi realizada.`,
            timestamp: nowTime().slice(0, 5),
          },
        ]);
      }
    },
    [pendingApproval, pushAudit],
  );

  const togglePushToTalk = useCallback(() => {
    setVoiceState((prev) => {
      if (prev === 'idle') {
        setCoreState('recording');
        pushAudit({
          type: 'voice.command',
          providerId: 'ultron-voice',
          summary: 'Push-to-Talk ativado (captura local PT-BR, VAD ativo)',
        });
        return 'recording';
      }
      if (prev === 'recording') {
        setCoreState('idle');
        pushAudit({
          type: 'voice.command',
          providerId: 'ultron-voice',
          summary: 'Transcrição concluída e roteada pelo PolicyEngine (L2+ exige clique)',
        });
        return 'idle';
      }
      return 'idle';
    });
  }, [pushAudit]);

  const clearActiveMessages = useCallback(() => {
    setMessages((prev) => prev.filter((m) => m.sessionId !== activeSessionId));
  }, [activeSessionId]);

  const activeMessages = messages.filter((m) => m.sessionId === activeSessionId);

  return {
    providers: DEFAULT_PROVIDERS,
    coreState,
    activeView,
    setActiveView,
    companionMode,
    setCompanionMode,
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
    voiceState,
    createSession,
    sendMessage,
    clearActiveMessages,
    resolveApproval,
    togglePushToTalk,
  };
}
