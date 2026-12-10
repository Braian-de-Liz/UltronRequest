import { useState, type FormEvent } from 'react';
import { X } from 'lucide-react';
import type { McpServerDto } from '../services/backend';

export interface NewMcpServer {
  name: string;
  /** Programa local (stdio), com os argumentos: `npx -y @pacote/servidor`. */
  command?: string;
  /** Endereço HTTP(S) do servidor. */
  url?: string;
  /** Token enviado como `Authorization: Bearer`. */
  token?: string;
}

interface McpServersPanelProps {
  servers: McpServerDto[];
  onAdd: (server: NewMcpServer) => Promise<boolean>;
  onRemove: (name: string) => void;
}

/**
 * Servidores MCP externos ligados ao próprio Ultron (Gmail, GitHub,
 * Spotify...): valem para todos os cérebros, sempre pela política do Ultron.
 */
export function McpServersPanel({ servers, onAdd, onRemove }: McpServersPanelProps) {
  const [name, setName] = useState('');
  const [target, setTarget] = useState('');
  const [token, setToken] = useState('');
  const [saving, setSaving] = useState(false);
  const isUrl = /^https?:\/\//i.test(target.trim());

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim() || !target.trim() || saving) return;
    setSaving(true);
    const ok = await onAdd({
      name: name.trim(),
      ...(isUrl ? { url: target.trim() } : { command: target.trim() }),
      ...(isUrl && token.trim() ? { token: token.trim() } : {}),
    });
    setSaving(false);
    if (ok) {
      setName('');
      setTarget('');
      setToken('');
    }
  };

  return (
    <section className="folders" aria-label="Conexões MCP" data-testid="mcp-panel">
      <span className="eyebrow">Conexões (MCP)</span>
      {servers.length > 0 && (
        <ul className="folders-list">
          {servers.map((s) => (
            <li key={s.name} className="folders-item">
              <span
                className={`mcp-dot ${s.connected ? 'mcp-dot--on' : ''}`}
                aria-hidden="true"
              />
              <span className="mono" title={s.detail || s.name}>
                {s.name}
                {s.connected ? ` · ${s.tools} ferramentas` : s.detail ? ` · ${s.detail}` : ''}
              </span>
              <button
                type="button"
                className="folders-remove"
                aria-label={`Remover ${s.name}`}
                title="Remover"
                onClick={() => onRemove(s.name)}
              >
                <X size={12} />
              </button>
            </li>
          ))}
        </ul>
      )}
      <form className="folders-add folders-add--stack" onSubmit={submit}>
        <input
          className="folders-input mono"
          aria-label="Nome da conexão"
          placeholder="github"
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <input
          className="folders-input mono"
          aria-label="Comando ou endereço do servidor"
          placeholder="npx -y @modelcontextprotocol/server-github  ou  https://..."
          value={target}
          onChange={(e) => setTarget(e.target.value)}
        />
        {isUrl && (
          <input
            className="folders-input mono"
            type="password"
            aria-label="Token de acesso"
            placeholder="Token (opcional)"
            value={token}
            onChange={(e) => setToken(e.target.value)}
          />
        )}
        <button
          type="submit"
          className="btn btn--ghost"
          disabled={!name.trim() || !target.trim() || saving}
        >
          Conectar
        </button>
      </form>
      <p className="popover-note">
        As ferramentas valem para todos os cérebros. Tudo que elas fazem pede sua aprovação; conexões
        novas entram ao reiniciar o Ultron.
      </p>
    </section>
  );
}
