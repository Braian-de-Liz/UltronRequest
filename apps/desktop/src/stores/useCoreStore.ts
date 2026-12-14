import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import type {
  AgendaItemDto,
  GrantDto,
  ProceduresDto,
  TimelineDto,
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
import { SentenceStream, wakeCommand } from '../services/speech';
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
import type { UltronStore, VoiceInstall, WindowAction } from './types';

const WAKE_KEY = 'ultron.wakeWord';
import type { NewMcpServer } from '../components/McpServersPanel';
import type { NewAgendaItem } from '../components/AgendaPanel';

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
    grantable: a.grantable === true,
    target: typeof a.target === 'string' ? a.target : undefined,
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
    grantable: p.grantable === true,
    target: typeof p.target === 'string' ? p.target : undefined,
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
  const ids = new Set(picked.map((n) => n.id));
  const edges = graph.edges.filter((e) => ids.has(e.from) && ids.has(e.to));

  // Orgânico, não uma casca de esfera: cada pasta nasce num ponto sorteado e as
  // notas se acomodam por repulsão + molas dos links. Semente fixa: mesmo vault,
  // mesmo desenho a cada abertura.
  const rand = seededRandom(picked.length * 7919 + groups.length);
  const centers = groups.map(() => randomInSphere(rand, 2.6));
  const pos = picked.map((n) => {
    const c = centers[groups.indexOf(n.group)];
    const j = randomInSphere(rand, 1.1);
    return [c[0] + j[0], c[1] + j[1] * 0.8, c[2] + j[2]] as [number, number, number];
  });
  const index = new Map(picked.map((n, i) => [n.id, i]));
  const springs = edges.flatMap((e) => {
    const a = index.get(e.from);
    const b = index.get(e.to);
    return a === undefined || b === undefined || a === b ? [] : [[a, b] as const];
  });
  const groupOf = picked.map((n) => groups.indexOf(n.group));
  const force = pos.map(() => [0, 0, 0]);
  for (let step = 0; step < 160; step++) {
    const cool = 1 - step / 160;
    for (const f of force) f[0] = f[1] = f[2] = 0;
    for (let i = 0; i < pos.length; i++) {
      for (let j = i + 1; j < pos.length; j++) {
        const d = [pos[i][0] - pos[j][0], pos[i][1] - pos[j][1], pos[i][2] - pos[j][2]];
        const dist2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2] + 0.05;
        const push = 0.9 / dist2;
        for (let k = 0; k < 3; k++) {
          force[i][k] += d[k] * push;
          force[j][k] -= d[k] * push;
        }
      }
      const c = centers[groupOf[i]];
      for (let k = 0; k < 3; k++) {
        force[i][k] += (c[k] - pos[i][k]) * 0.05 - pos[i][k] * 0.02;
      }
    }
    for (const [a, b] of springs) {
      const d = [pos[b][0] - pos[a][0], pos[b][1] - pos[a][1], pos[b][2] - pos[a][2]];
      const len = Math.hypot(d[0], d[1], d[2]) || 1;
      const pull = ((len - 1.4) / len) * 0.12;
      for (let k = 0; k < 3; k++) {
        force[a][k] += d[k] * pull;
        force[b][k] -= d[k] * pull;
      }
    }
    for (let i = 0; i < pos.length; i++) {
      for (let k = 0; k < 3; k++) pos[i][k] += Math.max(-0.4, Math.min(0.4, force[i][k])) * cool;
    }
  }
  // Cabe no enquadramento da câmera sem achatar a forma.
  const reach = Math.max(1, ...pos.map((p) => Math.hypot(p[0], p[1], p[2])));
  const fit = Math.min(1.4, 3.6 / reach);

  const nodes: KnowledgeNode[] = picked.map((n, i) => ({
    id: n.id,
    label: n.label,
    source: 'vault',
    cluster: n.group,
    summary: n.summary ? `${n.summary} · ${n.id}` : n.id,
    position: [pos[i][0] * fit, pos[i][1] * fit, pos[i][2] * fit],
  }));
  return { nodes, edges };
}

function seededRandom(seed: number) {
  let a = seed | 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function randomInSphere(rand: () => number, radius: number): [number, number, number] {
  const theta = rand() * Math.PI * 2;
  const phi = Math.acos(2 * rand() - 1);
  const r = radius * Math.cbrt(rand());
  return [r * Math.sin(phi) * Math.cos(theta), r * Math.sin(phi) * Math.sin(theta), r * Math.cos(phi)];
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
  const [companionMode, setCompanionModeState] = useState(false);
  const [autostart, setAutostartState] = useState<boolean | null>(null);
  /** Atalho global: a função é definida depois dos eventos. */
  const hotkeyRef = useRef<() => void>(() => {});
  const [activeProvider, setActiveProvider] = useState<ProviderId>('claude-code');
  const [profile, setProfileState] = useState<AutonomyProfile>('assisted');
  const [notice, setNotice] = useState<string | null>(null);
  const [agenda, setAgenda] = useState<AgendaItemDto[]>([]);
  const [timeline, setTimeline] = useState<TimelineDto | null>(null);
  const [timelineDaysAgo, setTimelineDaysAgo] = useState(0);
  const [grants, setGrants] = useState<GrantDto[]>([]);
  const [procedures, setProcedures] = useState<ProceduresDto | null>(null);
  const recordingRef = useRef(false);
  recordingRef.current = procedures?.recording != null;
  const [voiceState, setVoiceState] = useState<VoiceState>('idle');
  /** Download da voz em andamento (primeira vez). */
  const [voiceInstall, setVoiceInstall] = useState<VoiceInstall | null>(null);
  const [piperInstall, setPiperInstall] = useState<{
    downloaded: number;
    total: number | null;
  } | null>(null);
  /** Depois de baixar a voz, já começa a conversa que o usuário pediu. */
  const talkAfterInstall = useRef(false);
  const startTalkRef = useRef<() => void>(() => {});
  /** Escuta a palavra "Ultron" com a conversa desligada. */
  const [wakeWord, setWakeWordState] = useState<boolean>(() => {
    try {
      return localStorage.getItem(WAKE_KEY) === '1';
    } catch {
      return false;
    }
  });
  const wakeRec = useRef<Recording | null>(null);
  const [speakReplies, setSpeakReplies] = useState(true);
  const [conversationMode, setConversationMode] = useState(false);
  const recording = useRef<Recording | null>(null);
  const activeRef = useRef(activeSessionId);
  activeRef.current = activeSessionId;
  // Valores atuais para os callbacks de áudio, que vivem além de um render.
  const statusRef = useRef(status);
  statusRef.current = status;
  const speakRef = useRef(speakReplies);
  speakRef.current = speakReplies;
  const conversationRef = useRef(conversationMode);
  conversationRef.current = conversationMode;
  const approvalsRef = useRef(0);
  /** Sessão com turno em andamento cuja resposta está sendo falada. */
  const turnRef = useRef<string | null>(null);
  const sentences = useRef(new SentenceStream());
  const streamedSpeech = useRef(false);
  const speechQueue = useRef<string[]>([]);
  const speaking = useRef(false);
  const listenRef = useRef<() => void>(() => {});

  const fail = useCallback((err: unknown) => {
    setNotice(err instanceof Error ? err.message : String(err));
  }, []);

  const refreshStatus = useCallback(async () => {
    const st = await backend.invoke<AppStatusDto>('status');
    statusRef.current = st;
    setStatus(st);
    return st;
  }, [backend]);

  /** Baixa a transcrição em segundo plano (só na primeira vez). */
  const installVoice = useCallback(
    (thenTalk = false) => {
      talkAfterInstall.current = thenTalk;
      setNotice('Baixando a voz (só na primeira vez)… pode continuar usando o Ultron.');
      setVoiceInstall({ stage: 'model', downloaded: 0, total: null });
      backend
        .invoke<AppStatusDto>('install_voice')
        .then((st) => {
          statusRef.current = st;
          setStatus(st);
        })
        .catch((err: unknown) => {
          setVoiceInstall(null);
          fail(err);
        });
    },
    [backend, fail],
  );

  /** Troca a voz de saída. O Piper ainda não instalado é baixado em segundo plano. */
  const setTtsEngine = useCallback(
    (engine: 'system' | 'piper') => {
      if (engine === 'piper' && !statusRef.current?.voice.piperInstalled) {
        setNotice('Baixando a voz natural (só na primeira vez, ≈85 MB)… pode continuar usando o Ultron.');
        setPiperInstall({ downloaded: 0, total: null });
      }
      backend
        .invoke<AppStatusDto>('set_tts_engine', { engine })
        .then((st) => {
          statusRef.current = st;
          setStatus(st);
          if (!st.voice.piperInstalling) setPiperInstall(null);
        })
        .catch((err: unknown) => {
          setPiperInstall(null);
          fail(err);
        });
    },
    [backend, fail],
  );

  /** Sem transcrição: baixa sozinho quando dá; senão explica o que falta. */
  const voiceMissing = useCallback(
    (thenTalk: boolean) => {
      const voice = statusRef.current?.voice;
      if (voice?.installing) {
        setNotice('Ainda baixando a voz… já já dá para falar.');
        talkAfterInstall.current = talkAfterInstall.current || thenTalk;
        return;
      }
      if (voice?.canInstall) {
        installVoice(thenTalk);
        return;
      }
      setNotice(`Voz indisponível: ${voice?.detail ?? 'sem transcrição configurada'}`);
    },
    [installVoice],
  );

  const refreshProcedures = useCallback(async () => {
    const procs = await backend.invoke<ProceduresDto | null>('procedures').catch(() => null);
    if (procs) setProcedures(procs);
  }, [backend]);

  const refreshAgenda = useCallback(async () => {
    const items = await backend.invoke<AgendaItemDto[] | null>('agenda').catch(() => null);
    setAgenda(items ?? []);
  }, [backend]);

  /** Fala pelo Core; sem voz no Core, pela voz do navegador (WebView2/SAPI). */
  const speakOne = useCallback(
    async (text: string) => {
      if (statusRef.current?.voice.tts) {
        await backend.invoke('speak', { text });
        return;
      }
      const synth = typeof window !== 'undefined' ? window.speechSynthesis : undefined;
      if (!synth || typeof SpeechSynthesisUtterance === 'undefined') return;
      await new Promise<void>((resolve) => {
        const u = new SpeechSynthesisUtterance(text);
        u.lang = 'pt-BR';
        const voice = synth.getVoices().find((v) => v.lang.replace('_', '-') === 'pt-BR');
        if (voice) u.voice = voice;
        u.onend = () => resolve();
        u.onerror = () => resolve();
        synth.speak(u);
      });
    },
    [backend],
  );

  /** Conversa contínua: volta a ouvir quando nada mais está acontecendo. */
  const resumeListening = useCallback(() => {
    if (!conversationRef.current || speaking.current || turnRef.current) return;
    if (approvalsRef.current > 0 || recording.current) return;
    listenRef.current();
  }, []);

  const drainSpeech = useCallback(async () => {
    if (speaking.current) return;
    speaking.current = true;
    while (speechQueue.current.length > 0) {
      const next = speechQueue.current.shift() as string;
      setVoiceState((v) => (v === 'idle' ? 'speaking' : v));
      try {
        await speakOne(next);
      } catch {
        speechQueue.current = [];
      }
    }
    speaking.current = false;
    setVoiceState((v) => (v === 'speaking' ? 'idle' : v));
    resumeListening();
  }, [resumeListening, speakOne]);

  const enqueueSpeech = useCallback(
    (parts: string[]) => {
      if (parts.length === 0) return;
      speechQueue.current.push(...parts);
      void drainSpeech();
    },
    [drainSpeech],
  );

  /** Cala na hora: a fila, a frase atual e o que ainda ia chegar do turno. */
  const stopSpeech = useCallback(() => {
    speechQueue.current = [];
    sentences.current.reset();
    streamedSpeech.current = true; // o resto deste turno não é mais falado
    void backend.invoke('stop_speaking').catch(() => {});
    if (typeof window !== 'undefined') window.speechSynthesis?.cancel();
  }, [backend]);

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
      const items = await backend.invoke<AgendaItemDto[] | null>('agenda').catch(() => null);
      if (alive) setAgenda(items ?? []);
      const procs = await backend.invoke<ProceduresDto | null>('procedures').catch(() => null);
      if (alive && procs) setProcedures(procs);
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
          // Fala cada frase assim que ela fecha, sem esperar o turno acabar.
          if (text && speakRef.current && sid === turnRef.current && !streamedSpeech.current) {
            enqueueSpeech(sentences.current.push(text));
          }
          break;
        }
        case 'agent.tool_started':
          if (sid === activeRef.current) setToolRunning(true);
          break;
        case 'agent.tool_completed':
          if (sid === activeRef.current) setToolRunning(false);
          if (recordingRef.current) void refreshProcedures();
          break;
        case 'approval.requested': {
          const approval = approvalFromEvent(payload);
          if (approval) {
            setApprovals((prev) =>
              prev.some((a) => a.id === approval.id) ? prev : [...prev, approval],
            );
            // Aprovação é sempre na tela, nunca por voz (áudio ambiente
            // não confirma ação L2+); na conversa, o Ultron avisa.
            if (conversationRef.current) enqueueSpeech(['Preciso da sua aprovação na tela.']);
          }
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
        case 'agenda.reminder': {
          const text = typeof payload.text === 'string' ? payload.text : '';
          setNotice(`⏰ Lembrete: ${text}`);
          if (speakRef.current) enqueueSpeech([`Lembrete: ${text}`]);
          void refreshAgenda();
          break;
        }
        case 'agenda.task_started':
          void loadSessions().catch(() => {});
          void refreshAgenda();
          break;
        case 'agenda.task_done': {
          const text = typeof payload.text === 'string' ? payload.text : '';
          const reply = typeof payload.reply === 'string' ? payload.reply : '';
          const ok = payload.ok === true;
          setNotice(`${ok ? '✅ Tarefa feita' : '⚠ Tarefa falhou'}: ${text}${reply ? ` — ${reply}` : ''}`);
          void loadSessions().catch(() => {});
          break;
        }
        case 'voice.install_progress':
          setVoiceInstall({
            stage: payload.stage === 'program' ? 'program' : 'model',
            downloaded: typeof payload.downloaded === 'number' ? payload.downloaded : 0,
            total: typeof payload.total === 'number' ? payload.total : null,
          });
          break;
        case 'voice.install_done': {
          setVoiceInstall(null);
          const ok = payload.ok === true;
          const detail = typeof payload.detail === 'string' ? payload.detail : '';
          void refreshStatus()
            .then(() => {
              if (!ok) {
                talkAfterInstall.current = false;
                setNotice(`Não deu para instalar a voz: ${detail}`);
                return;
              }
              setNotice('Voz pronta: pode falar com o Ultron.');
              if (talkAfterInstall.current) {
                talkAfterInstall.current = false;
                startTalkRef.current();
              }
            })
            .catch(() => {});
          break;
        }
        case 'voice.piper_progress':
          setPiperInstall({
            downloaded: typeof payload.downloaded === 'number' ? payload.downloaded : 0,
            total: typeof payload.total === 'number' ? payload.total : null,
          });
          break;
        case 'voice.piper_done': {
          setPiperInstall(null);
          const ok = payload.ok === true;
          const detail = typeof payload.detail === 'string' ? payload.detail : '';
          void refreshStatus()
            .then(() =>
              setNotice(
                ok
                  ? 'Voz natural pronta: o Ultron já fala com ela.'
                  : `Não deu para instalar a voz natural: ${detail}`,
              ),
            )
            .catch(() => {});
          break;
        }
        case 'ui.hotkey':
          // O app desktop já encolheu a janela e a trouxe para a frente.
          hotkeyRef.current();
          break;
        case 'ui.emergency':
          // Atalho global: o app desktop já parou tudo; falta limpar a tela.
          setApprovals([]);
          setNotice('Parada de emergência: o Ultron parou. Mande uma nova mensagem para continuar.');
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
  }, [
    backend,
    enqueueSpeech,
    loadMessages,
    loadSessions,
    refreshAgenda,
    refreshProcedures,
    refreshStatus,
    settle,
  ]);

  useEffect(() => {
    approvalsRef.current = approvals.length;
    if (approvals.length === 0) resumeListening();
  }, [approvals.length, resumeListening]);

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
      // Um turno novo: o microfone da conversa fecha e a fala anterior para.
      if (recording.current) {
        recording.current.cancel();
        recording.current = null;
      }
      setVoiceState((v) => (v === 'listening' || v === 'recording' ? 'idle' : v));
      if (speaking.current) stopSpeech();
      turnRef.current = sessionId;
      sentences.current.reset();
      streamedSpeech.current = false;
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
          if (!speakRef.current || streamedSpeech.current) return;
          // Provedor sem texto em pedaços: fala a resposta inteira agora.
          if (!sentences.current.pending && turn.reply) sentences.current.push(turn.reply);
          enqueueSpeech(sentences.current.flush());
        })
        .catch(fail)
        .finally(async () => {
          // Primeiro a conversa gravada, depois o fim do turno: a resposta
          // nunca some da tela entre um e outro.
          await settle(sessionId);
          setBusySessions((prev) => ({ ...prev, [sessionId]: false }));
          setToolRunning(false);
          if (turnRef.current === sessionId) turnRef.current = null;
          resumeListening();
        });
      return true;
    },
    [
      activeProvider,
      approvals.length,
      backend,
      busySessions,
      enqueueSpeech,
      fail,
      resumeListening,
      settle,
      status,
      stopSpeech,
    ],
  );

  const cancelTurn = useCallback(() => {
    const sessionId = activeRef.current;
    void backend.invoke('cancel_turn', { sessionId, providerId: activeProvider }).catch(fail);
  }, [activeProvider, backend, fail]);

  const emergencyStop = useCallback(() => {
    backend
      .invoke('emergency_stop')
      .then(() => {
        setApprovals([]);
        setNotice('Parada de emergência: o Ultron parou. Mande uma nova mensagem para continuar.');
      })
      .catch(fail);
  }, [backend, fail]);

  const refreshGrants = useCallback(() => {
    backend
      .invoke<GrantDto[] | null>('grants')
      .then((list) => setGrants(list ?? []))
      .catch(() => {});
  }, [backend]);

  const resolveApproval = useCallback(
    (approved: boolean, approvalId?: string, grantMinutes?: number) => {
      const target = approvalId ?? approvals[0]?.id;
      if (!target) return;
      setApprovals((prev) => prev.filter((a) => a.id !== target));
      const args: Record<string, unknown> = { approvalId: target, approved };
      if (approved && grantMinutes) args.grantMinutes = grantMinutes;
      backend
        .invoke('resolve_approval', args)
        .then(() => {
          if (grantMinutes) refreshGrants();
        })
        .catch(fail);
    },
    [approvals, backend, fail, refreshGrants],
  );

  const refreshTimeline = useCallback(
    (daysAgo?: number) => {
      const day = daysAgo ?? timelineDaysAgo;
      setTimelineDaysAgo(day);
      backend
        .invoke<TimelineDto | null>('timeline', { daysAgo: day })
        .then((t) => setTimeline(t))
        .catch(fail);
      refreshGrants();
    },
    [backend, fail, refreshGrants, timelineDaysAgo],
  );

  const revokeGrants = useCallback(() => {
    backend
      .invoke<GrantDto[] | null>('revoke_grants')
      .then((list) => setGrants(list ?? []))
      .catch(fail);
  }, [backend, fail]);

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

  const addMcpServer = useCallback(
    (server: NewMcpServer) =>
      backend
        .invoke<AppStatusDto>('add_mcp_server', { ...server })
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

  const removeMcpServer = useCallback(
    (name: string) => {
      backend
        .invoke<AppStatusDto>('remove_mcp_server', { name })
        .then(setStatus)
        .catch(fail);
    },
    [backend, fail],
  );

  const addAgendaItem = useCallback(
    (item: NewAgendaItem) =>
      backend
        .invoke<AgendaItemDto>('add_agenda_item', { ...item })
        .then(async () => {
          await refreshAgenda();
          return true;
        })
        .catch((err: unknown) => {
          fail(err);
          return false;
        }),
    [backend, fail, refreshAgenda],
  );

  const cancelAgendaItem = useCallback(
    (id: string) => {
      backend
        .invoke<AgendaItemDto[] | null>('cancel_agenda_item', { id })
        .then((items) => setAgenda(items ?? []))
        .catch(fail);
    },
    [backend, fail],
  );

  const procedureCommand = useCallback(
    (command: string, args: Record<string, unknown> = {}) =>
      backend
        .invoke<ProceduresDto>(command, args)
        .then((procs) => {
          setProcedures(procs);
          return true;
        })
        .catch((err: unknown) => {
          fail(err);
          return false;
        }),
    [backend, fail],
  );
  const startProcedureRecording = useCallback(() => {
    void procedureCommand('start_recording');
  }, [procedureCommand]);
  const stopRecording = useCallback(
    (name: string) => procedureCommand('stop_recording', { name }),
    [procedureCommand],
  );
  const discardRecording = useCallback(() => {
    void procedureCommand('discard_recording');
  }, [procedureCommand]);
  const deleteProcedure = useCallback(
    (slug: string) => {
      void procedureCommand('delete_procedure', { slug });
    },
    [procedureCommand],
  );
  const repeatProcedure = useCallback(
    (title: string) => {
      sendMessage(`Repita o procedimento "${title}".`);
    },
    [sendMessage],
  );

  const sendRef = useRef(sendMessage);
  sendRef.current = sendMessage;

  /** Fecha a gravação, transcreve e manda como mensagem. */
  const finishRecording = useCallback(
    (rec: Recording | null) => {
      if (recording.current === rec) recording.current = null;
      setVoiceState('transcribing');
      void (async () => {
        let sent = false;
        try {
          const wavBase64 = rec ? await rec.stop() : '';
          const { text } = await backend.invoke<{ text: string }>('transcribe', { wavBase64 });
          if (text.trim()) sent = sendRef.current(text);
          else if (!conversationRef.current)
            setNotice('Não entendi o áudio. Tente de novo, mais perto do microfone.');
        } catch (err) {
          // Na conversa, ruído que não virou fala só volta a ouvir.
          const message = err instanceof Error ? err.message : String(err);
          if (!conversationRef.current || !/ru[ií]do|sil[eê]ncio|noise/i.test(message)) fail(err);
        } finally {
          setVoiceState((v) => (v === 'transcribing' ? 'idle' : v));
          if (!sent) resumeListening();
        }
      })();
    },
    [backend, fail, resumeListening],
  );

  /** Abre o microfone esperando a fala; encerra sozinho na pausa. */
  const listen = useCallback(() => {
    if (recording.current) return;
    if (!statusRef.current?.voice.stt) {
      conversationRef.current = false;
      setConversationMode(false);
      voiceMissing(true);
      return;
    }
    wakeRec.current?.cancel();
    wakeRec.current = null;
    let rec: Recording | null = null;
    setVoiceState('listening');
    startRecording({
      onSpeechStart: () => {
        if (speaking.current) stopSpeech();
        setVoiceState('recording');
      },
      onUtteranceEnd: () => {
        if (rec && recording.current === rec) finishRecording(rec);
      },
    })
      .then((r) => {
        rec = r;
        if (!conversationRef.current) {
          r.cancel();
          setVoiceState((v) => (v === 'listening' ? 'idle' : v));
          return;
        }
        recording.current = r;
      })
      .catch((err) => {
        conversationRef.current = false;
        setConversationMode(false);
        setVoiceState('idle');
        fail(`Microfone indisponível: ${err instanceof Error ? err.message : err}`);
      });
  }, [fail, finishRecording, stopSpeech, voiceMissing]);
  listenRef.current = listen;

  const toggleConversation = useCallback(() => {
    if (conversationRef.current) {
      conversationRef.current = false;
      setConversationMode(false);
      recording.current?.cancel();
      recording.current = null;
      stopSpeech();
      setVoiceState((v) => (v === 'transcribing' ? v : 'idle'));
      return;
    }
    if (!statusRef.current?.voice.stt) {
      voiceMissing(true);
      return;
    }
    conversationRef.current = true;
    setConversationMode(true);
    setNotice(null);
    resumeListening();
  }, [resumeListening, stopSpeech, voiceMissing]);
  startTalkRef.current = () => {
    if (!conversationRef.current) toggleConversation();
  };

  const setWakeWord = useCallback(
    (on: boolean) => {
      setWakeWordState(on);
      try {
        localStorage.setItem(WAKE_KEY, on ? '1' : '0');
      } catch {
        // sem armazenamento: vale só nesta sessão
      }
      if (on && !statusRef.current?.voice.stt) voiceMissing(false);
    },
    [voiceMissing],
  );

  // Palavra de ativação: com a conversa desligada, ouve frases curtas e só
  // reage quando começam com "Ultron". Tudo transcrito no computador; o que
  // não é chamado é descartado sem ir a lugar nenhum.
  const wakeActive =
    wakeWord &&
    !conversationMode &&
    !busy &&
    voiceState === 'idle' &&
    approvals.length === 0 &&
    !!status?.voice.stt;
  useEffect(() => {
    if (!wakeActive) return;
    let alive = true;
    let retry: ReturnType<typeof setTimeout> | null = null;
    const loop = () => {
      if (!alive) return;
      let rec: Recording | null = null;
      const heard = async () => {
        if (!rec || wakeRec.current !== rec || !alive) return;
        wakeRec.current = null;
        let command: string | null = null;
        try {
          const wavBase64 = await rec.stop();
          const { text } = await backend.invoke<{ text: string }>('transcribe', { wavBase64 });
          command = wakeCommand(text);
        } catch {
          // ruído, silêncio: volta a esperar
        }
        if (!alive) return;
        if (command === null) {
          loop();
          return;
        }
        conversationRef.current = true;
        setConversationMode(true);
        if (command) {
          sendRef.current(command);
        } else {
          enqueueSpeech(['Sim?']);
        }
      };
      startRecording({ onUtteranceEnd: () => void heard(), silenceMs: 700 })
        .then((r) => {
          if (!alive) {
            r.cancel();
            return;
          }
          rec = r;
          wakeRec.current = r;
        })
        .catch(() => {
          // microfone ocupado ou negado: tenta de novo depois
          retry = setTimeout(loop, 10_000);
        });
    };
    loop();
    return () => {
      alive = false;
      if (retry) clearTimeout(retry);
      wakeRec.current?.cancel();
      wakeRec.current = null;
    };
  }, [wakeActive, backend, enqueueSpeech]);

  // Modo flutuante: no app desktop a janela encolhe e fica por cima.
  const setCompanionMode = useCallback(
    (on: boolean) => {
      setCompanionModeState(on);
      if (backend.transport === 'tauri') {
        void backend.invoke('window.companion', { on }).catch(() => {});
      }
    },
    [backend],
  );

  // Botões da barra própria (a janela não tem a barra do Windows).
  const windowAction = useCallback(
    (action: WindowAction) => {
      if (backend.transport !== 'tauri') return;
      void backend.invoke(`window.${action}`).catch(() => {});
    },
    [backend],
  );

  hotkeyRef.current = () => {
    setCompanionModeState(true);
    if (!conversationRef.current && statusRef.current?.voice.stt) toggleConversation();
  };

  useEffect(() => {
    if (backend.transport !== 'tauri') return;
    let alive = true;
    backend
      .invoke<{ enabled: boolean }>('autostart.get')
      .then((r) => alive && setAutostartState(r.enabled))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [backend]);

  const setAutostart = useCallback(
    (on: boolean) => {
      setAutostartState(on);
      backend
        .invoke<{ enabled: boolean }>('autostart.set', { enabled: on })
        .then((r) => setAutostartState(r.enabled))
        .catch((err) => {
          setAutostartState(!on);
          fail(`Iniciar com o sistema: ${err instanceof Error ? err.message : err}`);
        });
    },
    [backend, fail],
  );

  const togglePushToTalk = useCallback(() => {
    // Na conversa, o clique enquanto o Ultron fala só o interrompe: ao calar,
    // o microfone volta a ouvir sozinho.
    if (conversationRef.current && voiceState === 'speaking') {
      stopSpeech();
      return;
    }
    if (voiceState === 'recording' || voiceState === 'listening') {
      finishRecording(recording.current);
      return;
    }
    if (voiceState === 'transcribing') return;
    if (!status?.voice.stt) {
      voiceMissing(false);
      return;
    }
    wakeRec.current?.cancel();
    wakeRec.current = null;
    // Falando: o clique interrompe e já passa a ouvir (barge-in).
    stopSpeech();
    startRecording()
      .then((rec) => {
        recording.current = rec;
        setVoiceState('recording');
      })
      .catch((err) => fail(`Microfone indisponível: ${err instanceof Error ? err.message : err}`));
  }, [fail, finishRecording, status, stopSpeech, voiceMissing, voiceState]);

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
      : voiceState === 'recording' || voiceState === 'listening'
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
    emergencyStop,
    addFolder,
    removeFolder,
    addMcpServer,
    removeMcpServer,
    agenda,
    addAgendaItem,
    cancelAgendaItem,
    timeline,
    timelineDaysAgo,
    refreshTimeline,
    grants,
    revokeGrants,
    voiceInstall,
    installVoice: () => installVoice(false),
    piperInstall,
    setTtsEngine,
    wakeWord,
    setWakeWord,
    procedures,
    startRecording: startProcedureRecording,
    stopRecording,
    discardRecording,
    deleteProcedure,
    repeatProcedure,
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
    nativeWindow: backend.transport === 'tauri',
    windowAction,
    autostart,
    setAutostart,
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
    conversationMode,
    toggleConversation,
  };
}
