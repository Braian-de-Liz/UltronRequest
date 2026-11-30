import { useEffect, useRef, useState, type FormEvent } from 'react';
import {
  Activity,
  Clock,
  Cpu,
  Keyboard,
  Maximize2,
  Mic,
  MicOff,
  Minimize2,
  Monitor,
  Network,
  Plus,
  Send,
  Shield,
  Sparkles,
  Terminal,
  Trash2,
} from 'lucide-react';

import { AgentMonitorPanel } from './components/AgentMonitorPanel';
import { ApprovalModal } from './components/ApprovalModal';
import { KnowledgeGraph3D } from './components/KnowledgeGraph3D';
import { NeuralCoreScene } from './components/NeuralCoreScene';
import { useUltronStore } from './stores/useUltronStore';
import type { AutonomyProfile, ProviderId } from './types/ultron';

const QUICK_PROMPTS = [
  'Analisar arquitetura do Ultron Core',
  'Delegar revisão para Kiro ACP',
  'Publicar build de release (Ação L2)',
];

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
  const [clockText, setClockText] = useState(() =>
    new Date().toLocaleTimeString('pt-BR', {
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
    }),
  );
  const composerRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    const timer = window.setInterval(() => {
      setUptimeSec((s) => s + 1);
      setClockText(
        new Date().toLocaleTimeString('pt-BR', {
          hour: '2-digit',
          minute: '2-digit',
          second: '2-digit',
        }),
      );
    }, 1000);
    return () => window.clearInterval(timer);
  }, []);

  const dateText = new Date().toLocaleDateString('pt-BR', {
    day: '2-digit',
    month: 'short',
    year: 'numeric',
  });

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!draft.trim()) return;
    store.sendMessage(draft);
    setDraft('');
  };

  const activeStatusLine =
    store.coreState === 'recording'
      ? 'Capturando comando por voz PT-BR...'
      : store.coreState === 'approval_required'
        ? 'Aguardando aprovação humana L2...'
        : store.coreState === 'thinking'
          ? 'Consultando SQLite + Vault FTS5...'
          : undefined;

  return (
    <div
      className={`cyber-shell ${store.companionMode ? 'cyber-shell--companion' : ''}`}
      data-testid="ultron-app"
    >
      {/* Top C.Y.B.E.R Bar */}
      <header className="cyber-topbar">
        <div className="brand-cluster">
          <h1 className="brand-spaced">U . L . T . R . O . N</h1>
          <span className="online-pill">
            <span className="online-dot" />
            Online
          </span>
        </div>

        <div className="clock-pill" aria-label="Relógio do sistema">
          <Clock size={13} />
          <span>{clockText}</span>
          <span className="clock-sep">|</span>
          <span>{dateText}</span>
        </div>

        <div className="topbar-right">
          <nav className="view-tabs" aria-label="Navegação principal">
            <button
              type="button"
              className={`tab-btn ${store.activeView === 'hud' ? 'tab-btn--active' : ''}`}
              onClick={() => store.setActiveView('hud')}
            >
              <Sparkles size={13} />
              Neural HUD
            </button>
            <button
              type="button"
              className={`tab-btn ${store.activeView === 'graph' ? 'tab-btn--active' : ''}`}
              onClick={() => store.setActiveView('graph')}
            >
              <Network size={13} />
              3D Knowledge Graph
            </button>
            <button
              type="button"
              className={`tab-btn ${store.activeView === 'monitor' ? 'tab-btn--active' : ''}`}
              onClick={() => store.setActiveView('monitor')}
            >
              <Activity size={13} />
              Agent Monitor
            </button>
          </nav>

          <label className="control-pill">
            <Terminal size={12} />
            <span className="sr-only">Provedor ativo</span>
            <select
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
          </label>

          <label className="control-pill control-pill--security">
            <Shield size={12} />
            <span className="sr-only">Perfil de autonomia</span>
            <select
              aria-label="Perfil de autonomia"
              value={store.profile}
              onChange={(e) => store.setProfile(e.target.value as AutonomyProfile)}
            >
              <option value="observer">Observer</option>
              <option value="assisted">Assisted</option>
              <option value="trusted_project">TrustedProject</option>
              <option value="autonomous_sandbox">AutonomousSandbox</option>
            </select>
          </label>

          <button
            type="button"
            className="icon-btn"
            title="Alternar Floating Companion (FR-017)"
            aria-label="Alternar Floating Companion"
            onClick={() => store.setCompanionMode(!store.companionMode)}
          >
            {store.companionMode ? <Maximize2 size={14} /> : <Minimize2 size={14} />}
          </button>
        </div>
      </header>

      {/* Main 3-Column Layout: Left Telemetry | Center 3D Vortex | Right Conversation */}
      <main className="cyber-grid">
        {/* Left Column: System Stats + Sessions + Audit + Uptime */}
        {!store.companionMode && (
          <aside className="left-rail" data-testid="sessions-panel">
            {/* Card 1: Core & System Stats */}
            <section className="glass-card">
              <div className="card-head">
                <span className="card-title">
                  <Cpu size={14} />
                  Core Telemetry
                </span>
                <span className="card-sub">Rust v0.1</span>
              </div>

              <div className="stat-bar-row">
                <div className="stat-bar-label">
                  <span>Policy Engine</span>
                  <strong>Fail-Closed</strong>
                </div>
                <div className="stat-track">
                  <div className="stat-fill stat-fill--cyan" style={{ width: '100%' }} />
                </div>
              </div>

              <div className="stat-bar-row">
                <div className="stat-bar-label">
                  <span>Vault FTS5 Index</span>
                  <strong>Online</strong>
                </div>
                <div className="stat-track">
                  <div className="stat-fill stat-fill--blue" style={{ width: '84%' }} />
                </div>
              </div>

              <div className="mini-tiles">
                <div className="mini-tile">
                  <span>Phases</span>
                  <strong>10/10</strong>
                </div>
                <div className="mini-tile">
                  <span>SQLite</span>
                  <strong>WAL</strong>
                </div>
                <div className="mini-tile">
                  <span>Profile</span>
                  <strong>{store.profile.slice(0, 6)}</strong>
                </div>
              </div>
            </section>

            {/* Card 2: Persistent Sessions */}
            <section className="glass-card glass-card--grow">
              <div className="card-head">
                <span className="card-title">Sessões Persistentes</span>
                <button
                  type="button"
                  className="btn-new-session"
                  onClick={() => store.createSession()}
                >
                  <Plus size={12} />
                  Nova Sessão
                </button>
              </div>

              <ul className="session-list">
                {store.sessions.map((sess) => (
                  <li key={sess.id}>
                    <button
                      type="button"
                      className={`session-item ${
                        sess.id === store.activeSessionId ? 'session-item--active' : ''
                      }`}
                      onClick={() => store.setActiveSessionId(sess.id)}
                    >
                      <div className="session-item-top">
                        <span className="session-title">{sess.title}</span>
                        <span className={`state-dot state-dot--${sess.state}`} />
                      </div>
                      <div className="session-item-meta">
                        <span>{sess.providerId}</span>
                        <span>{sess.createdAt}</span>
                      </div>
                    </button>
                  </li>
                ))}
              </ul>
            </section>

            {/* Card 3: Compact Audit Feed */}
            <div className="left-audit-wrap">
              <AgentMonitorPanel events={store.auditEvents} />
            </div>

            {/* Footer: System Uptime */}
            <div className="uptime-bar">
              <span>Core Uptime</span>
              <strong>{formatUptime(uptimeSec)}</strong>
            </div>
          </aside>
        )}

        {/* Center Stage: Full-Height 3D Energy Vortex OR 3D Knowledge Graph OR Full Monitor */}
        <section className="center-canvas">
          {store.activeView === 'graph' && <KnowledgeGraph3D />}

          {store.activeView === 'monitor' && (
            <AgentMonitorPanel events={store.auditEvents} expanded />
          )}

          {store.activeView === 'hud' && (
            <div className="vortex-arena">
              <NeuralCoreScene
                coreState={store.coreState}
                statusLine={activeStatusLine}
                compact={store.companionMode}
              />

              <div className="vortex-identity">
                <div className="vortex-brand">U.L.T.R.O.N</div>
                <div className="vortex-mode-pill">
                  <span className="mode-dot" />
                  <span>
                    {store.voiceState === 'recording'
                      ? 'Voice mode active · PT-BR'
                      : `${store.activeProvider} · ${store.profile}`}
                  </span>
                </div>
              </div>

              {/* Bottom 3-Button C.Y.B.E.R Action Dock */}
              <div className="vortex-dock">
                <button
                  type="button"
                  className={`dock-btn ${store.activeView !== 'hud' ? 'dock-btn--active' : ''}`}
                  title="Abrir 3D Knowledge Graph"
                  aria-label="Abrir 3D Knowledge Graph"
                  onClick={() => store.setActiveView('graph')}
                >
                  <Monitor size={18} />
                </button>

                <button
                  type="button"
                  className={`dock-btn dock-btn--mic ${
                    store.voiceState === 'recording' ? 'dock-btn--recording' : ''
                  }`}
                  title="Push-to-Talk (PT-BR)"
                  aria-label="Push-to-Talk"
                  onClick={store.togglePushToTalk}
                >
                  {store.voiceState === 'recording' ? <MicOff size={19} /> : <Mic size={19} />}
                </button>

                <button
                  type="button"
                  className="dock-btn"
                  title="Focar comando no chat"
                  aria-label="Focar comando"
                  onClick={() => composerRef.current?.focus()}
                >
                  <Keyboard size={18} />
                </button>
              </div>
            </div>
          )}
        </section>

        {/* Right Column: Full-Height Conversation Panel */}
        <aside className="conversation-panel">
          <div className="conversation-head">
            <h2>Conversation</h2>
            <button
              type="button"
              className="btn-clear"
              onClick={store.clearActiveMessages}
            >
              <Trash2 size={12} />
              Clear
            </button>
          </div>

          <div className="messages-scroll" data-testid="chat-messages">
            {store.activeMessages.map((msg) => (
              <article key={msg.id} className={`msg-bubble msg-bubble--${msg.role}`}>
                <div className="msg-meta">
                  <span>
                    {msg.role === 'user'
                      ? 'Operador'
                      : msg.role === 'system'
                        ? 'PolicyEngine'
                        : `ULTRON · ${msg.providerId ?? 'core'}`}
                  </span>
                  <span>{msg.timestamp}</span>
                </div>
                <p>{msg.text}</p>
                {msg.sources && msg.sources.length > 0 && (
                  <div className="msg-sources">
                    {msg.sources.map((src) => (
                      <span key={src.label} className={`source-tag source-${src.kind}`}>
                        {src.kind.toUpperCase()}: {src.label}
                      </span>
                    ))}
                  </div>
                )}
              </article>
            ))}
          </div>

          <div className="quick-prompts">
            {QUICK_PROMPTS.map((qp) => (
              <button
                key={qp}
                type="button"
                className="quick-chip"
                onClick={() => store.sendMessage(qp)}
              >
                {qp}
              </button>
            ))}
          </div>

          <form className="chat-composer" onSubmit={handleSubmit}>
            <input
              ref={composerRef}
              type="text"
              className="composer-input"
              placeholder="Envie um comando..."
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
            />
            <button type="submit" className="send-btn" aria-label="Enviar mensagem">
              <Send size={15} />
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
