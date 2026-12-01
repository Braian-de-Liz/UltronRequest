import { useState, type FormEvent } from 'react';
import { X } from 'lucide-react';
import type { FoldersDto } from '../services/backend';

interface FoldersPanelProps {
  folders: FoldersDto;
  onAdd: (path: string) => Promise<boolean>;
  onRemove: (path: string) => void;
}

/**
 * Onde o Ultron mexe em arquivos: a pasta pessoal inteira e as pastas extras.
 * Escrever continua pedindo aprovação; pastas de segredos ficam protegidas.
 */
export function FoldersPanel({ folders, onAdd, onRemove }: FoldersPanelProps) {
  const [draft, setDraft] = useState('');
  const [saving, setSaving] = useState(false);
  const extra = new Set(folders.extra);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const path = draft.trim();
    if (!path || saving) return;
    setSaving(true);
    const ok = await onAdd(path);
    setSaving(false);
    if (ok) setDraft('');
  };

  return (
    <section className="folders" aria-label="Pastas liberadas" data-testid="folders-panel">
      <span className="eyebrow">Pastas liberadas</span>
      <ul className="folders-list">
        {folders.roots.map((root) => {
          const removable = extra.has(root);
          return (
            <li key={root} className="folders-item">
              <span className="mono" title={root}>
                {root}
              </span>
              {removable && (
                <button
                  type="button"
                  className="folders-remove"
                  aria-label={`Tirar ${root}`}
                  title="Tirar"
                  onClick={() => onRemove(root)}
                >
                  <X size={12} />
                </button>
              )}
            </li>
          );
        })}
      </ul>
      <form className="folders-add" onSubmit={submit}>
        <input
          className="folders-input mono"
          aria-label="Caminho da pasta"
          placeholder="D:\Projetos"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
        />
        <button type="submit" className="btn btn--ghost" disabled={!draft.trim() || saving}>
          Liberar
        </button>
      </form>
      <p className="popover-note">
        Ler é livre; escrever pede aprovação. {folders.protected} pastas de segredos (chaves,
        senhas de navegador, dados do Ultron) ficam sempre protegidas.
      </p>
    </section>
  );
}
