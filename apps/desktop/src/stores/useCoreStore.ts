import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type {
  ApprovalDto,
  AppStatusDto,
  AuditDto,
  Backend,
  GraphDto,
  MessageDto,
  SessionDto,
  UiEventDto,
} from '../services/backend';
import { startRecording, type Recording } from '../services/recorder';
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
import type { UltronStore } from './types';

const PROVIDER_PREFERENCE = ['claude-code', 'native-engine', 'antigravity-acp', 'kiro-acp'];

function hhmm(iso: string, withSeconds = false): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  return d.toLocaleTimeString('pt-BR', {
    hour: '2-digit',
    minute: '2-digit',
    ...(withSeconds ? { second: '2-digit' } : {}),
  });
}

function toMessage(m: MessageDto): ChatMessage {
  return {
    id: m.id,
    sessionId: m.sessionId,
    role: m.role,
    text: m.text,
    timestamp: hhmm(m.createdAt),
  };
}

function toApproval(a: ApprovalDto): PendingApproval {
  return {
    id: a.id,
    sessionId: a.sessionId,
    providerId: a.providerId,
    tool: a.tool,
    risk: 'L2',
    reason: a.reason,
    input: a.input ?? {},
    callHash: a.callHash,
  };
}

/** Pedido de aprovação vindo do evento `approval.requested` (snake_case). */
function approvalFromEvent(p: Record<string, unknown>): PendingApproval | null {
  const id = p.approval_id;
  if (typeof id !== 'string') return null;
  return {
    id,
    sessionId: String(p.session_id ?? ''),
    providerId: String(p.provider_id ?? ''),
    tool: String(p.tool ?? ''),
    risk: 'L2',
    reason: String(p.reason ?? ''),
    input: (p.input as Record<string, unknown>) ?? {},
    callHash: String(p.call_hash ?? ''),
  };
}

function toAudit(a: AuditDto): AuditEvent {
  const decision =
    a.decision === 'allow' || a.decision === 'deny' || a.decision === 'require_approval'
      ? a.decision
      : undefined;
  return {
    id: a.id,
    timestamp: hhmm(a.timestamp, true),
    type: a.kind,
    providerId: a.providerId,
    summary: a.summary,
    decision,
  };
}

function toProvider(p: AppStatusDto['providers'][number]): ProviderInfo {
  return {
    id: p.id as ProviderId,
    name: p.available ? p.name : `${p.name} (indisponível)`,
    protocol: p.kind === 'native' ? 'Native SSE' : p.id.endsWith('-acp') ? 'ACP JSON-RPC' : 'Official CLI',
    mode: 'managed',
    status: p.available ? 'online' : 'standby',
    capabilities: [],
  };
}

/** Distribui as notas numa esfera, agrupadas por pasta. */
export function layoutGraph(graph: GraphDto): { nodes: KnowledgeNode[]; edges: KnowledgeEdge[] } {
  const degree = new Map<string, number>();
  for (const e of graph.edges) {
    degree.set(e.from, (degree.get(e.from) ?? 0) + 1);
    degree.set(e.to, (degree.get(e.to) ?? 0) + 1);
  }
  // Muitas notas viram poluição: fica com as mais conectadas.
  const picked = [...graph.nodes]
    .sort((a, b) => (degree.get(b.id) ?? 0) - (degree.get(a.id) ?? 0) || a.id.localeCompare(b.id))
    .slice(0, 48);
  const groups = [...new Set(picked.map((n) => n.group))].sort();
  const golden = Math.PI * (3 - Math.sqrt(5));
  const nodes: KnowledgeNode[] = picked.map((n, i) => {
    const y = 1 - (i / Math.max(1, picked.length - 1)) * 2;
    const r = Math.sqrt(Math.max(0, 1 - y * y));
    const theta = golden * i + groups.indexOf(n.group) * 0.9;
    const radius = 2.4 + (groups.indexOf(n.group) % 3) * 0.35;
    return {
      id: n.id,
      label: n.label,
      source: 'vault',
      cluster: n.group,
      summary: n.summary ? `${n.summary} · ${n.id}` : n.id,
      position: [Math.cos(theta) * r * radius, y * radius * 0.8, Math.sin(theta) * r * radius],
    };
  });
  const ids = new Set(nodes.map((n) => n.id));
  const edges = graph.edges.filter((e) => ids.has(e.from) && ids.has(e.to));
  return { nodes, edges };
}

export function useCoreStore(backend: Backend): UltronStore {
  const [status, setStatus] = useState<AppStatusDto | null>(null);
  const [sessionDtos, setSessionDtos] = useState<SessionDto[]>([]);
  const [activeSessionId, setActiveSessionIdState] = useState('');
  const [messages, setMessages] = useState<Record<string, ChatMessage[]>>({});
  const [streaming, setStreaming] = useState<Record<string, string>>({});
  const [busySessions, setBusySessions] = useState<Record<string, boolean>>({});
  const [toolRunning, setToolRunning] = useState(false);
  const [approvals, setApprovals] = useState<PendingApproval[]>([]);
  const [auditEvents, setAuditEvents] = useState<AuditEvent[]>([]);
  const [graph, setGraph] = useState<UltronStore['graph']>(null);
  const [activeView, setActiveView] = useState<ActiveView>('hud');
  const [companionMode, setCompanionMode] = useState(false);
  const [activeProvider, setActiveProvider] = useState<ProviderId>('claude-code');
  const [profile, setProfileState] = useState<AutonomyProfile>('assisted');
  const [notice, setNotice] = useState<string | null>(null);
  const [voiceState, setVoiceState] = useState<VoiceState>('idle');
  const [speakReplies, setSpeakReplies] = useState(false);
  const recording = useRef<Recording | null>(null);
  const activeRef = useRef(activeSessionId);
  activeRef.current = activeSessionId;

  const fail = useCallback((err: unknown) => {
    setNotice(err instanceof Error ? err.message : String(err));
  }, []);

  // Várias recargas podem estar em voo (eventos + fim do turno); só a mais
  // recente de cada sessão vale, senão uma resposta antiga apaga a nova.
  const loadSeq = useRef<Record<string, number>>({});
  const loadMessages = useCallback(
    async (sessionId: string) => {
      if (!sessionId) return;
      const seq = (loadSeq.current[sessionId] ?? 0) + 1;
      loadSeq.current[sessionId] = seq;
      const list = await backend.invoke<MessageDto[]>('list_messages', { sessionId });
      if (loadSeq.current[sessionId] !== seq) return;
      setMessages((prev) => ({ ...prev, [sessionId]: list.map(toMessage) }));
    },
    [backend],
  );

  const clearStreaming = useCallback((sessionId: string) => {
    setStreaming((prev) => {
      if (!(sessionId in prev)) return prev;
      const next = { ...prev };
      delete next[sessionId];
      return next;
    });
  }, []);

  /** Recarrega a conversa e só então tira o texto provisório, sem piscar. */
  const settle = useCallback(
    async (sessionId: string) => {
      await loadMessages(sessionId).catch(() => {});
      clearStreaming(sessionId);
    },
    [clearStreaming, loadMessages],
  );

  const loadSessions = useCallback(async () => {
    const list = await backend.invoke<SessionDto[]>('list_sessions');
    setSessionDtos(list);
    return list;
  }, [backend]);

  const refreshAudit = useCallback(() => {
    backend
      .invoke<AuditDto[]>('audit_log', { limit: 100 })
      .then((list) => setAuditEvents(list.map(toAudit)))
      .catch(fail);
  }, [backend, fail]);

  const refreshGraph = useCallback(() => {
    backend
      .invoke<GraphDto>('knowledge_graph')
      .then((g) => setGraph(g.available && g.nodes.length > 0 ? layoutGraph(g) : null))
      .catch(fail);
  }, [backend, fail]);

  // Carga inicial.
  useEffect(() => {
    let alive = true;
    (async () => {
      const st = await backend.invoke<AppStatusDto>('status');
      if (!alive) return;
      setStatus(st);
      setProfileState(st.profile as AutonomyProfile);
      const preferred =
        PROVIDER_PREFERENCE.find((id) => st.providers.some((p) => p.id === id && p.available)) ??
        st.providers[0]?.id;
      if (preferred) setActiveProvider(preferred as ProviderId);

      let list = await loadSessions();
      if (list.length === 0) {
        await backend.invoke<SessionDto>('create_session', { title: 'Primeira conversa' });
        list = await loadSessions();
      }
      if (!alive) return;
      setActiveSessionIdState(list[0].id);
      await loadMessages(list[0].id);
      const pending = await backend.invoke<ApprovalDto[]>('pending_approvals');
      if (alive) setApprovals(pending.map(toApproval));
    })().catch(fail);
    return () => {
      alive = false;
    };
  }, [backend, fail, loadMessages, loadSessions]);

  // Eventos do Core.
  useEffect(() => {
    const onEvent = (event: UiEventDto) => {
      const sid = event.sessionId ?? '';
      const payload = event.payload ?? {};
      switch (event.kind) {
        case 'agent.text_delta': {
          const text = typeof payload.text === 'string' ? payload.text : '';
          if (text) setStreaming((prev) => ({ ...prev, [sid]: (prev[sid] ?? '') + text }));
          break;
        }
        case 'agent.tool_started':
          if (sid === activeRef.current) setToolRunning(true);
          break;
        case 'agent.tool_completed':
          if (sid === activeRef.current) setToolRunning(false);
          break;
        case 'approval.requested': {
          const approval = approvalFromEvent(payload);
          if (approval)
            setApprovals((prev) =>
              prev.some((a) => a.id === approval.id) ? prev : [...prev, approval],
            );
          break;
        }
        case 'approval.resolved':
          setApprovals((prev) => prev.filter((a) => a.id !== payload.approval_id));
          break;
        case 'message.created':
          if (payload.role === 'assistant') void settle(sid);
          else void loadMessages(sid).catch(() => {});
          break;
        case 'session.created':
        case 'session.updated':
          void loadSessions().catch(() => {});
          break;
        case 'ui.resync':
          void loadSessions().catch(() => {});
          void loadMessages(activeRef.current).catch(() => {});
          break;
        default:
          break;
      }
    };
    return backend.listen(onEvent);
  }, [backend, loadMessages, loadSessions, settle]);

  const setActiveSessionId = useCallback(
    (id: string) => {
      setActiveSessionIdState(id);
      if (!messages[id]) void loadMessages(id).catch(fail);
    },
    [fail, loadMessages, messages],
  );

  const createSession = useCallback(
    async (title?: string) => {
      try {
        const session = await backend.invoke<SessionDto>('create_session', { title: title ?? '' });
        await loadSessions();
        setActiveSessionIdState(session.id);
        setMessages((prev) => ({ ...prev, [session.id]: [] }));
        return session;
      } catch (err) {
        fail(err);
        return null;
      }
    },
    [backend, fail, loadSessions],
  );

  const busy = Boolean(busySessions[activeSessionId]);

  const sendMessage = useCallback(
    (raw: string): boolean => {
      const text = raw.trim();
      const sessionId = activeRef.current;
      if (!text || !sessionId) return false;
      if (approvals.length > 0 || busySessions[sessionId]) return false;
      const provider = status?.providers.find((p) => p.id === activeProvider);
      if (provider && !provider.available) {
        setNotice(`${provider.name}: ${provider.detail}`);
        return false;
      }
      setNotice(null);
      setBusySessions((prev) => ({ ...prev, [sessionId]: true }));
      // Mostra a pergunta na hora; o Core grava e o evento recarrega.
      setMessages((prev) => ({
        ...prev,
        [sessionId]: [
          ...(prev[sessionId] ?? []),
          {
            id: `pending-${Date.now()}`,
            sessionId,
            role: 'user',
            text,
            timestamp: hhmm(new Date().toISOString()),
          },
        ],
      }));
      backend
        .invoke<{ reply: string }>('send_message', {
          sessionId,
          providerId: activeProvider,
          text,
        })
        .then((turn) => {
          if (speakReplies && turn.reply) {
            void backend.invoke('speak', { text: turn.reply }).catch(() => {});
          }
        })
        .catch(fail)
        .finally(async () => {
          // Primeiro a conversa gravada, depois o fim do turno: a resposta
          // nunca some da tela entre um e outro.
          await settle(sessionId);
          setBusySessions((prev) => ({ ...prev, [sessionId]: false }));
          setToolRunning(false);
        });
      return true;
    },
    [activeProvider, approvals.length, backend, busySessions, fail, settle, speakReplies, status],
  );

  const cancelTurn = useCallback(() => {
    const sessionId = activeRef.current;
    void backend.invoke('cancel_turn', { sessionId, providerId: activeProvider }).catch(fail);
  }, [activeProvider, backend, fail]);

  const resolveApproval = useCallback(
    (approved: boolean, approvalId?: string) => {
      const target = approvalId ?? approvals[0]?.id;
      if (!target) return;
      setApprovals((prev) => prev.filter((a) => a.id !== target));
      void backend.invoke('resolve_approval', { approvalId: target, approved }).catch(fail);
    },
    [approvals, backend, fail],
  );

  const setProfile = useCallback(
    (next: AutonomyProfile) => {
      setProfileState(next);
      backend
        .invoke<AppStatusDto>('set_profile', { profile: next })
        .then(setStatus)
        .catch(fail);
    },
    [backend, fail],
  );

  const addFolder = useCallback(
    (path: string) =>
      backend
        .invoke<AppStatusDto>('add_folder', { path })
        .then((st) => {
          setStatus(st);
          return true;
        })
        .catch((err: unknown) => {
          fail(err);
          return false;
        }),
    [backend, fail],
  );

  const removeFolder = useCallback(
    (path: string) => {
      backend
        .invoke<AppStatusDto>('remove_folder', { path })
        .then(setStatus)
        .catch(fail);
    },
    [backend, fail],
  );

  const togglePushToTalk = useCallback(() => {
    if (voiceState === 'recording') {
      const rec = recording.current;
      recording.current = null;
      setVoiceState('transcribing');
      void (async () => {
        try {
          const wavBase64 = rec ? await rec.stop() : '';
          const { text } = await backend.invoke<{ text: string }>('transcribe', { wavBase64 });
          if (text.trim()) sendMessage(text);
          else setNotice('Não entendi o áudio. Tente de novo, mais perto do microfone.');
        } catch (err) {
          fail(err);
        } finally {
          setVoiceState('idle');
        }
      })();
      return;
    }
    if (voiceState !== 'idle') return;
    if (!status?.voice.stt) {
      setNotice(`Voz indisponível: ${status?.voice.detail ?? 'sem transcrição configurada'}`);
      return;
    }
    void backend.invoke('stop_speaking').catch(() => {});
    startRecording()
      .then((rec) => {
        recording.current = rec;
        setVoiceState('recording');
      })
      .catch((err) => fail(`Microfone indisponível: ${err instanceof Error ? err.message : err}`));
  }, [backend, fail, sendMessage, status, voiceState]);

  const sessions: SessionItem[] = useMemo(
    () =>
      sessionDtos.map((s) => ({
        id: s.id,
        title: s.title,
        providerId: activeProvider,
        state: s.state === 'active' ? 'active' : s.state === 'interrupted' ? 'interrupted' : 'idle',
        project: status?.project ?? '',
        createdAt: hhmm(s.createdAt),
      })),
    [activeProvider, sessionDtos, status?.project],
  );

  const activeMessages = useMemo(() => {
    const list = messages[activeSessionId] ?? [];
    const partial = streaming[activeSessionId];
    return partial
      ? [
          ...list,
          {
            id: `stream-${activeSessionId}`,
            sessionId: activeSessionId,
            role: 'assistant' as const,
            text: partial,
            timestamp: '',
            streaming: true,
          },
        ]
      : list;
  }, [activeSessionId, messages, streaming]);

  const coreState: CoreState =
    approvals.length > 0
      ? 'approval_required'
      : voiceState === 'recording'
        ? 'recording'
        : busy
          ? toolRunning
            ? 'tool_executing'
            : 'thinking'
          : 'idle';

  return {
    mode: 'core',
    status,
    notice,
    dismissNotice: () => setNotice(null),
    busy,
    cancelTurn,
    addFolder,
    removeFolder,
    graph,
    refreshAudit,
    refreshGraph,
    speakReplies,
    setSpeakReplies,
    providers: (status?.providers ?? []).map(toProvider),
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
    pendingApproval: approvals[0] ?? null,
    queuedApprovals: approvals.length,
    voiceState,
    createSession,
    sendMessage,
    clearActiveMessages: () => void createSession(),
    resolveApproval,
    togglePushToTalk,
  };
}
