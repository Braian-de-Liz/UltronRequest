import { useEffect, useRef, useState, type FormEvent } from 'react';
import {
  ArrowUp,
  AudioLines,
  Maximize2,
  Mic,
  Minus,
  MicOff,
  Minimize2,
  PanelLeft,
  Plus,
  Settings2,
  OctagonX,
  Square,
  Trash2,
  X,
} from 'lucide-react';

import { AgentMonitorPanel } from './components/AgentMonitorPanel';
import { ApprovalModal } from './components/ApprovalModal';
import { FoldersPanel } from './components/FoldersPanel';
import { AgendaPanel } from './components/AgendaPanel';
import { ProceduresPanel } from './components/ProceduresPanel';
import { TimelinePanel } from './components/TimelinePanel';
import { McpServersPanel } from './components/McpServersPanel';
import { KnowledgeGraph3D } from './components/KnowledgeGraph3D';
import { ParticleModel } from './components/ParticleModel';
import { disintegrate } from './effects/disintegrate';
import { DEMO_NOTICE } from './services/ultronBridge';
import { useUltronStore } from './stores/useUltronStore';
import type { ActiveView, AutonomyProfile, ProviderId } from './types/ultron';

const DEMO_PROMPTS = [
  'Analisar arquitetura do Ultron Core',
  'Delegar revisão para Kiro ACP',
  'Publicar build de release (Ação L2)',
];

const CORE_PROMPTS = [
  'Resuma este projeto em poucas linhas',
  'Liste os arquivos da raiz',
  'O que está pendente aqui?',
];

const VIEWS: Array<{ id: ActiveView; label: string }> = [
  { id: 'hud', label: 'Núcleo' },
  { id: 'today', label: 'Hoje' },
  { id: 'graph', label: 'Grafo' },
  { id: 'monitor', label: 'Auditoria' },
];

/** Porcentagem do download da voz, quando o tamanho é conhecido. */
function installPercent(p: { downloaded: number; total: number | null }): number | null {
  if (!p.total) return null;
  return Math.min(100, Math.round((p.downloaded / p.total) * 100));
}

const PROFILE_LABELS: Record<AutonomyProfile, string> = {
  observer: 'Observer',
  assisted: 'Assisted',
  trusted_project: 'Trusted Project',
  autonomous_sandbox: 'Autonomous Sandbox',
};

type Menu = 'sessions' | 'settings' | null;

export function App() {
  const store = useUltronStore();
  const [draft, setDraft] = useState('');
  const [menu, setMenu] = useState<Menu>(null);
  const messagesRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const el = messagesRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [store.activeMessages.length, store.activeMessages.at(-1)?.text.length]);

  // Auditoria e grafo são lidos do Core quando a aba abre.
  const { activeView, refreshAudit, refreshGraph, refreshTimeline } = store;
  useEffect(() => {
    if (activeView === 'monitor') refreshAudit();
    if (activeView === 'graph') refreshGraph();
    if (activeView === 'today') refreshTimeline(0);
  }, [activeView]);

  useEffect(() => {
    if (!menu) return;
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setMenu(null);
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [menu]);

  // A conversa atual se desfaz em partículas antes de sumir da lista.
  const dissolveMessages = () => {
    const el = messagesRef.current;
    if (el) void disintegrate(el.querySelectorAll('.msg'), { clipTo: el });
  };

  const toggleMenu = (m: Exclude<Menu, null>) => setMenu((cur) => (cur === m ? null : m));

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!draft.trim()) return;
    // Se o envio for recusado (aprovação pendente), o rascunho fica no campo.
    if (store.sendMessage(draft)) setDraft('');
  };

  const activeStatusLine =
    store.voiceState === 'transcribing'
      ? 'Transcrevendo…'
      : store.voiceState === 'speaking'
        ? 'Falando… (toque no microfone para interromper)'
      : store.voiceState === 'listening'
        ? 'Pode falar…'
      : store.coreState === 'recording'
        ? 'Ouvindo…'
        : store.coreState === 'approval_required'
          ? 'Aguardando sua aprovação'
          : store.coreState === 'tool_executing'
            ? 'Usando ferramentas…'
            : store.coreState === 'thinking'
              ? 'Trabalhando…'
              : undefined;
  const isCore = store.mode === 'core';
  const quickPrompts = isCore ? CORE_PROMPTS : DEMO_PROMPTS;

  const isRecording = store.voiceState === 'recording' || store.voiceState === 'listening';
  const hasUserMessages = store.activeMessages.some((m) => m.role === 'user');
  // Com aprovação pendente o resto da interface fica inerte: nada de digitar,
  // trocar de sessão ou disparar outra ação por trás do modal.
  const awaitingApproval = store.pendingApproval !== null;

  useEffect(() => {
    if (awaitingApproval) setMenu(null);
  }, [awaitingApproval]);

  return (
    <div
      className={`shell ${store.companionMode ? 'shell--companion' : ''}`}
      data-testid="ultron-app"
    >
      <header
        className={`topbar ${store.nativeWindow ? 'topbar--frameless' : ''}`}
        inert={awaitingApproval}
        data-tauri-drag-region
      >
        <div className="topbar-left" data-tauri-drag-region>
          <button
            type="button"
            className={`icon-btn ${menu === 'sessions' ? 'icon-btn--active' : ''}`}
            aria-label="Sessões"
            aria-expanded={menu === 'sessions'}
            title="Sessões"
            onClick={() => toggleMenu('sessions')}
          >
            <PanelLeft size={16} />
          </button>
          <div className="brand" data-tauri-drag-region>
            <span className="brand-mark" aria-hidden="true" />
            <h1 className="brand-name">Ultron</h1>
            {!isCore && (
              <span className="demo-badge" title={DEMO_NOTICE} data-testid="demo-badge">
                Demonstração
              </span>
            )}
          </div>
        </div>

        <nav className="tabs" aria-label="Navegação principal">
          {VIEWS.map((view) => (
            <button
              key={view.id}
              type="button"
              className={`tab ${store.activeView === view.id ? 'tab--active' : ''}`}
              aria-current={store.activeView === view.id ? 'page' : undefined}
              onClick={() => store.setActiveView(view.id)}
            >
              {view.label}
            </button>
          ))}
        </nav>

        <div className="topbar-right" data-tauri-drag-region>
          <button
            type="button"
            className={`icon-btn ${menu === 'settings' ? 'icon-btn--active' : ''}`}
            aria-label="Configurações"
            aria-expanded={menu === 'settings'}
            title="Configurações"
            onClick={() => toggleMenu('settings')}
          >
            <Settings2 size={16} />
          </button>
          <button
            type="button"
            className="icon-btn"
            title="Alternar modo compacto"
            aria-label="Alternar Floating Companion"
            onClick={() => store.setCompanionMode(!store.companionMode)}
          >
            {store.companionMode ? <Maximize2 size={16} /> : <Minimize2 size={16} />}
          </button>
          {store.nativeWindow && (
            <div className="window-controls" data-testid="window-controls">
              <button
                type="button"
                className="window-btn"
                aria-label="Minimizar"
                title="Minimizar"
                onClick={() => store.windowAction('minimize')}
              >
                <Minus size={14} />
              </button>
              <button
                type="button"
                className="window-btn"
                aria-label="Maximizar"
                title="Maximizar / restaurar"
                onClick={() => store.windowAction('maximize')}
              >
                <Square size={11} />
              </button>
              <button
                type="button"
                className="window-btn window-btn--close"
                aria-label="Fechar"
                title="Fechar (continua na bandeja)"
                onClick={() => store.windowAction('close')}
              >
                <X size={14} />
              </button>
            </div>
          )}
        </div>
      </header>

      {menu && <div className="scrim" onClick={() => setMenu(null)} aria-hidden="true" />}

      {menu === 'sessions' && (
        <div className="popover popover--left" data-testid="sessions-panel">
          <div className="popover-head">
            <span className="eyebrow">Sessões</span>
            <button
              type="button"
              className="ghost-btn"
              aria-label="Nova Sessão"
              title="Nova sessão"
              onClick={() => store.createSession()}
            >
              <Plus size={14} />
            </button>
          </div>
          <ul className="session-list">
            {store.sessions.map((sess) => {
              const active = sess.id === store.activeSessionId;
              return (
                <li key={sess.id}>
                  <button
                    type="button"
                    className={`session ${active ? 'session--active' : ''}`}
                    aria-current={active ? 'true' : undefined}
                    onClick={() => {
                      store.setActiveSessionId(sess.id);
                      setMenu(null);
                    }}
                  >
                    <span className="session-title">{sess.title}</span>
                    <span className="session-meta">
                      <span className={`dot dot--${sess.state}`} />
                      {sess.providerId} · {sess.createdAt}
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {menu === 'settings' && (
        <div className="popover popover--right">
          <label className="field">
            <span className="eyebrow">Provedor</span>
            <select
              className="select"
              aria-label="Provedor ativo"
              value={store.activeProvider}
              onChange={(e) => store.setActiveProvider(e.target.value as ProviderId)}
            >
              {store.providers.map((p) => (
                <option key={p.id} value={p.id} disabled={p.status !== 'online'}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          <label className="field">
            <span className="eyebrow">Autonomia</span>
            <select
              className="select"
              aria-label="Perfil de autonomia"
              value={store.profile}
              onChange={(e) => store.setProfile(e.target.value as AutonomyProfile)}
            >
              {(Object.keys(PROFILE_LABELS) as AutonomyProfile[]).map((p) => (
                <option key={p} value={p}>
                  {PROFILE_LABELS[p]}
                </option>
              ))}
            </select>
          </label>
          {isCore && store.status ? (
            <dl className="status-list" data-testid="core-status">
              <div>
                <dt>Trabalho</dt>
                <dd className="mono" title={store.status.projectRoot}>
                  {store.status.projectRoot}
                </dd>
              </div>
              <div>
                <dt>Memória</dt>
                <dd title={store.status.vault.detail}>{store.status.vault.detail}</dd>
              </div>
              <div>
                <dt>Voz</dt>
                <dd title={store.status.voice.detail}>{store.status.voice.detail}</dd>
              </div>
              <div>
                <dt>Programas</dt>
                <dd>
                  {store.status.cliTools?.length
                    ? `${store.status.cliTools.join(', ')} · via CLI-Anything`
                    : 'nenhum CLI do CLI-Anything instalado'}
                </dd>
              </div>
              {store.status.providers
                .filter((p) => !p.available)
                .map((p) => (
                  <div key={p.id}>
                    <dt>{p.name}</dt>
                    <dd title={p.detail}>{p.detail}</dd>
                  </div>
                ))}
            </dl>
          ) : (
            <p className="popover-note">Modo demonstração · nada é executado</p>
          )}
          {isCore && store.status?.folders && (
            <FoldersPanel
              folders={store.status.folders}
              onAdd={store.addFolder}
              onRemove={store.removeFolder}
            />
          )}
          {isCore && store.status && (
            <McpServersPanel
              servers={store.status.mcpServers ?? []}
              onAdd={store.addMcpServer}
              onRemove={store.removeMcpServer}
            />
          )}
          {isCore && store.procedures && (
            <ProceduresPanel
              procedures={store.procedures}
              onStart={store.startRecording}
              onStop={store.stopRecording}
              onDiscard={store.discardRecording}
              onRepeat={(title) => {
                store.repeatProcedure(title);
                setMenu(null);
              }}
              onDelete={store.deleteProcedure}
            />
          )}
          {isCore && store.status && (
            <AgendaPanel
              items={store.agenda}
              onAdd={store.addAgendaItem}
              onCancel={store.cancelAgendaItem}
            />
          )}
          {isCore && store.status && !store.status.voice.stt && store.status.voice.canInstall && (
            <section className="folders" aria-label="Voz">
              <span className="eyebrow">Voz</span>
              <button
                type="button"
                className="btn btn--ghost"
                disabled={!!store.voiceInstall || store.status.voice.installing}
                onClick={store.installVoice}
              >
                {store.voiceInstall || store.status.voice.installing
                  ? 'Baixando a voz…'
                  : 'Instalar voz (≈150 MB)'}
              </button>
              <p className="popover-note">
                O Ultron baixa a transcrição (whisper.cpp) uma vez e ela roda no seu computador: o
                áudio não sai daqui.
              </p>
            </section>
          )}
          {isCore && store.status && (store.status.voice.stt || store.status.voice.canInstall) && (
            <label className="toggle">
              <input
                type="checkbox"
                checked={store.wakeWord}
                onChange={(e) => store.setWakeWord(e.target.checked)}
              />
              <span>Atender quando eu disser “Ultron”</span>
            </label>
          )}
          {isCore && store.status?.voice.tts && (
            <label className="toggle">
              <input
                type="checkbox"
                checked={store.speakReplies}
                onChange={(e) => store.setSpeakReplies(e.target.checked)}
              />
              <span>Ler respostas em voz alta</span>
            </label>
          )}
          {isCore &&
            store.status?.voice.piperAvailable &&
            store.status.voice.ttsEngine &&
            store.status.voice.ttsEngine !== 'custom' && (
              <label className="toggle">
                <input
                  type="checkbox"
                  checked={store.status.voice.ttsEngine === 'piper'}
                  disabled={!!store.piperInstall || !!store.status.voice.piperInstalling}
                  onChange={(e) => store.setTtsEngine(e.target.checked ? 'piper' : 'system')}
                />
                <span>
                  {store.piperInstall || store.status.voice.piperInstalling
                    ? `Baixando a voz natural${
                        store.piperInstall?.total
                          ? ` (${Math.round((store.piperInstall.downloaded / store.piperInstall.total) * 100)}%)`
                          : ''
                      }…`
                    : store.status.voice.piperInstalled
                      ? 'Voz natural (Piper)'
                      : 'Voz natural (Piper, baixa ≈85 MB)'}
                </span>
              </label>
            )}
          {store.autostart !== null && (
            <label className="toggle">
              <input
                type="checkbox"
                checked={store.autostart}
                onChange={(e) => store.setAutostart(e.target.checked)}
              />
              <span>Iniciar com o sistema (fica na bandeja)</span>
            </label>
          )}
        </div>
      )}

      <main className="layout" inert={awaitingApproval}>
        <section className="stage">
          {store.activeView === 'graph' &&
            (isCore && !store.graph ? (
              <div className="empty-state" data-testid="graph-empty">
                <p className="empty-title">Nenhuma memória para mostrar</p>
                <p>
                  {store.status?.vault.configured
                    ? store.status.vault.detail
                    : 'Aponte um vault de notas em ULTRON_VAULT para ver o grafo da sua memória.'}
                </p>
              </div>
            ) : (
              <KnowledgeGraph3D nodes={store.graph?.nodes} edges={store.graph?.edges} />
            ))}

          {store.activeView === 'monitor' && <AgentMonitorPanel events={store.auditEvents} />}

          {store.activeView === 'today' &&
            (isCore ? (
              <TimelinePanel
                timeline={store.timeline}
                daysAgo={store.timelineDaysAgo}
                onDay={store.refreshTimeline}
                grants={store.grants}
                onRevokeGrants={store.revokeGrants}
              />
            ) : (
              <div className="empty-state">
                <p className="empty-title">Linha do tempo</p>
                <p>Ligue o Ultron ao Core para ver o que ele fez no dia.</p>
              </div>
            ))}

          {store.activeView === 'hud' && (
            <div className="core-view">
              <ParticleModel
                coreState={store.coreState}
                statusLine={activeStatusLine}
                compact={store.companionMode}
              />

              <div className="core-footer">
                <button
                  type="button"
                  className={`mic-btn ${isRecording ? 'mic-btn--on' : ''}`}
                  title="Push-to-Talk (PT-BR)"
                  aria-label="Push-to-Talk"
                  aria-pressed={isRecording}
                  onClick={store.togglePushToTalk}
                >
                  {isRecording ? <MicOff size={20} /> : <Mic size={20} />}
                </button>
                {isCore && (
                  <button
                    type="button"
                    className={`conv-btn ${store.conversationMode ? 'conv-btn--on' : ''}`}
                    title="Conversa contínua: ouve, responde falando e volta a ouvir"
                    aria-label="Conversa contínua"
                    aria-pressed={store.conversationMode}
                    onClick={store.toggleConversation}
                  >
                    <AudioLines size={18} />
                    <span>{store.conversationMode ? 'Conversando' : 'Conversar'}</span>
                  </button>
                )}
              </div>
            </div>
          )}
        </section>

        <aside className="chat">
          <div className="chat-head">
            {isCore ? (
              <button
                type="button"
                className="ghost-btn"
                aria-label="Nova conversa"
                title="Nova conversa"
                onClick={() => {
                  dissolveMessages();
                  void store.createSession();
                }}
              >
                <Plus size={14} />
              </button>
            ) : (
              <button
                type="button"
                className="ghost-btn"
                aria-label="Limpar conversa"
                title="Limpar conversa"
                onClick={() => {
                  dissolveMessages();
                  store.clearActiveMessages();
                }}
              >
                <Trash2 size={14} />
              </button>
            )}
          </div>

          <div
            className="messages"
            data-testid="chat-messages"
            ref={messagesRef}
            aria-live="polite"
          >
            {store.activeMessages.map((msg) => (
              <article
                key={msg.id}
                className={`msg msg--${msg.role} ${msg.streaming ? 'msg--streaming' : ''}`}
              >
                {msg.role === 'system' && <span className="msg-label">PolicyEngine</span>}
                <p>{msg.text}</p>
                {msg.sources && msg.sources.length > 0 && (
                  <div className="msg-sources">
                    {msg.sources.map((src) => (
                      <span key={src.label} className="source">
                        {src.label}
                      </span>
                    ))}
                  </div>
                )}
              </article>
            ))}
          </div>

          {!hasUserMessages && (
            <div className="suggestions">
              {quickPrompts.map((qp) => (
                <button
                  key={qp}
                  type="button"
                  className="chip"
                  onClick={() => store.sendMessage(qp)}
                >
                  {qp}
                </button>
              ))}
            </div>
          )}

          {store.voiceInstall && (
            <div
              className="voice-install"
              role="progressbar"
              aria-label="Baixando a voz"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={installPercent(store.voiceInstall) ?? undefined}
              data-testid="voice-install"
            >
              <span>
                {store.voiceInstall.stage === 'program'
                  ? 'Baixando o programa de voz'
                  : 'Baixando o modelo de voz'}
                {' · '}
                {installPercent(store.voiceInstall) !== null
                  ? `${installPercent(store.voiceInstall)}%`
                  : `${Math.round(store.voiceInstall.downloaded / 1_048_576)} MB`}
              </span>
              <span className="voice-install-bar">
                <span style={{ width: `${installPercent(store.voiceInstall) ?? 5}%` }} />
              </span>
            </div>
          )}

          {store.notice && (
            <div className="notice" role="status" data-testid="notice">
              <span>{store.notice}</span>
              <button
                type="button"
                className="ghost-btn"
                aria-label="Fechar aviso"
                onClick={store.dismissNotice}
              >
                <X size={12} />
              </button>
            </div>
          )}

          <form className="composer" onSubmit={handleSubmit}>
            <input
              type="text"
              className="composer-input"
              placeholder={awaitingApproval ? 'Aguardando sua aprovação…' : 'Envie um comando...'}
              aria-label="Mensagem"
              disabled={awaitingApproval}
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
            />
            <button
              type="button"
              className="send-btn send-btn--emergency"
              aria-label="Parar tudo agora"
              title="Parar tudo agora (Ctrl+Alt+Pause)"
              onClick={store.emergencyStop}
            >
              <OctagonX size={16} />
            </button>
            {store.busy ? (
              <button
                type="button"
                className="send-btn send-btn--stop"
                aria-label="Parar resposta"
                title="Parar"
                onClick={store.cancelTurn}
              >
                <Square size={12} />
              </button>
            ) : (
              <button
                type="submit"
                className="send-btn"
                aria-label="Enviar mensagem"
                disabled={!draft.trim() || awaitingApproval}
              >
                <ArrowUp size={16} />
              </button>
            )}
          </form>
        </aside>
      </main>

      <ApprovalModal
        approval={store.pendingApproval}
        queued={store.queuedApprovals}
        onApprove={(id) => store.resolveApproval(true, id)}
        onApproveFor={(id, minutes) => store.resolveApproval(true, id, minutes)}
        onDeny={(id) => store.resolveApproval(false, id)}
      />
    </div>
  );
}

export default App;
