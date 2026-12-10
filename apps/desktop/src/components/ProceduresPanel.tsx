import { useState, type FormEvent } from 'react';
import { Circle, Play, X } from 'lucide-react';
import type { ProceduresDto } from '../services/backend';

interface ProceduresPanelProps {
  procedures: ProceduresDto;
  onStart: () => void;
  onStop: (name: string) => Promise<boolean>;
  onDiscard: () => void;
  onRepeat: (title: string) => void;
  onDelete: (slug: string) => void;
}

/** Gravar o que o Ultron faz e repetir depois. */
export function ProceduresPanel({
  procedures,
  onStart,
  onStop,
  onDiscard,
  onRepeat,
  onDelete,
}: ProceduresPanelProps) {
  const [name, setName] = useState('');
  const recording = procedures.recording;

  const save = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    if (await onStop(name.trim())) setName('');
  };

  return (
    <section className="folders" aria-label="Procedimentos" data-testid="procedures-panel">
      <span className="eyebrow">Procedimentos</span>
      {procedures.saved.length > 0 && (
        <ul className="folders-list">
          {procedures.saved.map((p) => (
            <li key={p.slug} className="folders-item">
              <button
                type="button"
                className="folders-remove"
                aria-label={`Repetir ${p.title}`}
                title="Repetir"
                onClick={() => onRepeat(p.title)}
              >
                <Play size={12} />
              </button>
              <span>
                {p.title} <span className="mono">· {p.steps} passos</span>
              </span>
              <button
                type="button"
                className="folders-remove"
                aria-label={`Apagar ${p.title}`}
                title="Apagar"
                onClick={() => onDelete(p.slug)}
              >
                <X size={12} />
              </button>
            </li>
          ))}
        </ul>
      )}
      {recording === null ? (
        <button type="button" className="btn btn--ghost" onClick={onStart}>
          <Circle size={10} aria-hidden="true" /> Gravar procedimento
        </button>
      ) : (
        <form className="folders-add folders-add--stack" onSubmit={save}>
          <span className="recording-badge" data-testid="recording">
            ● Gravando · {recording} {recording === 1 ? 'passo' : 'passos'}
          </span>
          <input
            className="folders-input"
            aria-label="Nome do procedimento"
            placeholder="Fechar o caixa do dia"
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
          <button type="submit" className="btn btn--ghost" disabled={!name.trim() || recording === 0}>
            Parar e salvar
          </button>
          <button type="button" className="btn btn--ghost" onClick={onDiscard}>
            Descartar
          </button>
        </form>
      )}
      <p className="popover-note">
        Enquanto grava, cada ação do Ultron (abrir, clicar, digitar, salvar) vira um passo: peça na
        conversa o que ele deve fazer. Repetir passa de novo pelas mesmas aprovações.
      </p>
    </section>
  );
}
