import { useEffect, useRef, useState, type FormEvent } from 'react';
import {
  ArrowUp,
  Maximize2,
  Mic,
  MicOff,
  Minimize2,
  Plus,
  Trash2,
} from 'lucide-react';

import { AgentMonitorPanel } from './components/AgentMonitorPanel';
import { ApprovalModal } from './components/ApprovalModal';
import { KnowledgeGraph3D } from './components/KnowledgeGraph3D';
import { NeuralCoreScene } from './components/NeuralCoreScene';
import { useUltronStore } from './stores/useUltronStore';
import type { ActiveView, AutonomyProfile, ProviderId } from './types/ultron';

const QUICK_PROMPTS = [
  'Analisar arquitetura do Ultron Core',
  'Delegar revisão para Kiro ACP',
  'Publicar build de release (Ação L2)',
];

const VIEWS: Array<{ id: ActiveView; label: string }> = [
  { id: 'hud', label: 'Núcleo' },
  { id: 'graph', label: 'Grafo' },
  { id: 'monitor', label: 'Auditoria' },
];

const PROFILE_LABELS: Record<AutonomyProfile, string> = {
  observer: 'Observer',
  assisted: 'Assisted',
  trusted_project: 'Trusted Project',
  autonomous_sandbox: 'Autonomous Sandbox',
};

function formatUptime(seconds: number): string {
  const h = String(Math.floor(seconds / 3600)).padStart(2, '0');
  const m = String(Math.floor((seconds % 3600) / 60)).padStart(2, '0');
  const s = String(seconds % 60).padStart(2, '0');
  return `${h}:${m}:${s}`;
}

export function App() {
  const store = useUltronStore();
  const [draft, setDraft] = useState('');
  const [uptimeSec, setUptimeSec] = useState(0);
  const composerRef = useRef<HTMLInputElement | null>(null);
  const messagesRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const timer = window.setInterval(() => setUptimeSec((s) => s + 1), 1000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    const el = messagesRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [store.activeMessages.length]);

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!draft.trim()) return;
    store.sendMessage(draft);
    setDraft('');
  };

  const activeStatusLine =
    store.coreState === 'recording'
      ? 'Ouvindo comando de voz…'
      : store.coreState === 'approval_required'
        ? 'Aguardando sua aprovação'
        : store.coreState === 'thinking'
          ? 'Consultando memória local…'
          : undefined;

  const isRecording = store.voiceState === 'recording';

  return (
    <div
      className={`shell ${store.companionMode ? 'shell--companion' : ''}`}
      data-testid="ultron-app"
    >
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark" aria-hidden="true" />
          <h1 className="brand-name">Ultron</h1>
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

        <div className="topbar-right">
          <select
            className="select"
            aria-label="Provedor ativo"
            value={store.activeProvider}
            onChange={(e) => store.setActiveProvider(e.target.value as ProviderId)}
          >
            {store.providers.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>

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

          <button
            type="button"
            className="icon-btn"
            title="Alternar modo compacto"
            aria-label="Alternar Floating Companion"
            onClick={() => store.setCompanionMode(!store.companionMode)}
          >
            {store.companionMode ? <Maximize2 size={15} /> : <Minimize2 size={15} />}
          </button>
        </div>
      </header>

      <main className="layout">
        {!store.companionMode && (
          <aside className="sidebar" data-testid="sessions-panel">
            <div className="section-head">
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
                      onClick={() => store.setActiveSessionId(sess.id)}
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

            <dl className="sidebar-foot">
              <div>
                <dt>Policy</dt>
                <dd>Fail-closed</dd>
              </div>
              <div>
                <dt>Storage</dt>
                <dd>SQLite WAL</dd>
              </div>
              <div>
                <dt>Uptime</dt>
                <dd className="mono">{formatUptime(uptimeSec)}</dd>
              </div>
            </dl>
          </aside>
        )}

        <section className="stage">
          {store.activeView === 'graph' && <KnowledgeGraph3D />}

          {store.activeView === 'monitor' && (
            <AgentMonitorPanel events={store.auditEvents} />
          )}

          {store.activeView === 'hud' && (
            <div className="core-view">
              <NeuralCoreScene
                coreState={store.coreState}
                statusLine={activeStatusLine}
                compact={store.companionMode}
              />

              <div className="core-footer">
                <p className="core-caption">
                  {isRecording
                    ? 'Modo voz · PT-BR'
                    : `${store.activeProvider} · ${PROFILE_LABELS[store.profile]}`}
                </p>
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
              </div>
            </div>
          )}
        </section>

        <aside className="chat">
          <div className="section-head">
            <span className="eyebrow">Conversa</span>
            <button
              type="button"
              className="ghost-btn"
              aria-label="Limpar conversa"
              title="Limpar conversa"
              onClick={store.clearActiveMessages}
            >
              <Trash2 size={14} />
            </button>
          </div>

          <div className="messages" data-testid="chat-messages" ref={messagesRef}>
            {store.activeMessages.map((msg) => (
              <article key={msg.id} className={`msg msg--${msg.role}`}>
                {msg.role !== 'user' && (
                  <div className="msg-meta">
                    <span>{msg.role === 'system' ? 'PolicyEngine' : 'Ultron'}</span>
                    <span>{msg.timestamp}</span>
                  </div>
                )}
                <p>{msg.text}</p>
                {msg.sources && msg.sources.length > 0 && (
                  <div className="msg-sources">
                    {msg.sources.map((src) => (
                      <span key={src.label} className="source">
                        {src.kind} · {src.label}
                      </span>
                    ))}
                  </div>
                )}
              </article>
            ))}
          </div>

          <div className="suggestions">
            {QUICK_PROMPTS.map((qp) => (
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

          <form className="composer" onSubmit={handleSubmit}>
            <input
              ref={composerRef}
              type="text"
              className="composer-input"
              placeholder="Envie um comando..."
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
            />
            <button
              type="submit"
              className="send-btn"
              aria-label="Enviar mensagem"
              disabled={!draft.trim()}
            >
              <ArrowUp size={16} />
            </button>
          </form>
        </aside>
      </main>

      <ApprovalModal
        approval={store.pendingApproval}
        onApprove={() => store.resolveApproval(true)}
        onDeny={() => store.resolveApproval(false)}
      />
    </div>
  );
}

export default App;
