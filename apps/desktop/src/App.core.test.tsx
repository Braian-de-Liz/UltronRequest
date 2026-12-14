import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it } from 'bun:test';

import App from './App';
import {
  setBackendForTests,
  type AppStatusDto,
  type Backend,
  type MessageDto,
  type UiEventDto,
} from './services/backend';

const SESSION = '0190f000-0000-7000-8000-000000000001';

function status(overrides: Partial<AppStatusDto> = {}): AppStatusDto {
  return {
    project: 'ultron',
    projectRoot: '/home/eu/ultron',
    dataDir: '/home/eu/.local/share/ultron',
    profile: 'assisted',
    providers: [
      { id: 'claude-code', name: 'Claude Code', kind: 'agent', available: true, detail: 'hook', model: null },
      {
        id: 'native-engine',
        name: 'Native Engine',
        kind: 'native',
        available: false,
        detail: 'configure ANTHROPIC_API_KEY',
        model: null,
      },
    ],
    vault: { configured: false, available: false, notes: 0, detail: 'nenhum vault configurado' },
    mcp: null,
    voice: { stt: false, tts: false, detail: 'sem voz: instale whisper.cpp' },
    desktopWindows: false,
    desktopInput: false,
    ...overrides,
  };
}

/** Backend em memória: grava cada comando e deixa o teste emitir eventos. */
class FakeBackend implements Backend {
  readonly transport = 'bridge' as const;
  calls: Array<{ command: string; args: Record<string, unknown> }> = [];
  messages: MessageDto[] = [];
  listener: ((e: UiEventDto) => void) | null = null;
  pendingTurn: ((reply: { reply: string }) => void) | null = null;
  st = status();
  agenda: Array<Record<string, unknown>> = [];
  grants: Array<Record<string, unknown>> = [];
  procs: { recording: number | null; saved: Array<Record<string, unknown>> } = { recording: null, saved: [] };

  async invoke<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
    this.calls.push({ command, args });
    const value = (() => {
      switch (command) {
        case 'status':
          return this.st;
        case 'list_sessions':
          return [
            {
              id: SESSION,
              title: 'Conversa real',
              state: 'active',
              createdAt: '2026-11-30T10:00:00Z',
              updatedAt: '2026-11-30T10:00:00Z',
            },
          ];
        case 'list_messages':
          return this.messages;
        case 'pending_approvals':
          return [];
        case 'send_message':
          return new Promise((resolve) => {
            this.pendingTurn = resolve;
          });
        case 'knowledge_graph':
          return { available: false, nodes: [], edges: [] };
        case 'audit_log':
          return [
            {
              id: 'p1',
              timestamp: '2026-11-30T10:01:00Z',
              kind: 'policy.decision',
              providerId: 'claude-code',
              summary: 'Bash → requer aprovação humana',
              decision: 'require_approval',
            },
          ];
        case 'add_folder': {
          const path = String(args.path);
          if (!path.startsWith('/')) throw new Error(`use o caminho completo da pasta, não '${path}'`);
          const folders = this.st.folders ?? { roots: [], extra: [], protected: 0 };
          this.st = {
            ...this.st,
            folders: { ...folders, roots: [...folders.roots, path], extra: [...folders.extra, path] },
          };
          return this.st;
        }
        case 'add_mcp_server': {
          const servers = this.st.mcpServers ?? [];
          this.st = {
            ...this.st,
            mcpServers: [
              ...servers,
              { name: String(args.name), connected: false, tools: 0, detail: 'conecta ao reiniciar o Ultron', kind: args.url ? 'http' : 'stdio' },
            ],
          };
          return this.st;
        }
        case 'agenda':
          return this.agenda;
        case 'timeline':
          return {
            date: '2026-12-10',
            dateLabel: 'quinta-feira 10/12/2026',
            counts: { conversations: 1, actions: 2, approvals: 1, denied: 0, autoApproved: 1 },
            entries: [
              { time: '09:12', kind: 'conversation', provider: null, text: 'Conversa nova: Backup', sessionId: SESSION },
              { time: '09:13', kind: 'action', provider: 'native-engine', text: 'editou um arquivo: a.txt', sessionId: SESSION },
            ],
          };
        case 'grants':
          return this.grants;
        case 'install_voice':
          this.st = { ...this.st, voice: { ...this.st.voice, installing: true } };
          return this.st;
        case 'set_tts_engine':
          return this.st;
        case 'procedures':
          return this.procs;
        case 'start_recording':
          this.procs = { ...this.procs, recording: 2 };
          return this.procs;
        case 'stop_recording':
          this.procs = {
            recording: null,
            saved: [{ slug: 'fechar-caixa', title: String(args.name), steps: 2, createdAt: '' }],
          };
          return this.procs;
        case 'revoke_grants':
          this.grants = [];
          return [];
        case 'resolve_approval':
          if (args.grantMinutes) {
            this.grants = [{ sessionId: SESSION, providerId: 'native-engine', tool: 'write_file', until: '', untilLabel: '10:30' }];
          }
          return true;
        case 'add_agenda_item': {
          const item = {
            id: `id-${this.agenda.length + 1}`,
            shortId: `id${this.agenda.length + 1}`,
            kind: args.kind,
            text: String(args.text),
            due: '2026-12-11T09:00:00Z',
            dueLabel: 'sexta-feira 11/12/2026 09:00',
            repeat: String(args.repeat),
            repeatLabel: args.repeat === 'daily' ? 'todo dia' : 'uma vez',
            origin: 'interface',
          };
          this.agenda = [...this.agenda, item];
          return item;
        }
        case 'cancel_agenda_item':
          this.agenda = this.agenda.filter((i) => i.id !== args.id);
          return this.agenda;
        case 'remove_mcp_server': {
          this.st = { ...this.st, mcpServers: (this.st.mcpServers ?? []).filter((s) => s.name !== args.name) };
          return this.st;
        }
        case 'remove_folder': {
          const folders = this.st.folders ?? { roots: [], extra: [], protected: 0 };
          const keep = (p: string) => p !== args.path;
          this.st = {
            ...this.st,
            folders: { ...folders, roots: folders.roots.filter(keep), extra: folders.extra.filter(keep) },
          };
          return this.st;
        }
        default:
          return null;
      }
    })();
    return value as T;
  }

  listen(onEvent: (e: UiEventDto) => void) {
    this.listener = onEvent;
    return () => {
      this.listener = null;
    };
  }

  emit(event: UiEventDto) {
    act(() => this.listener?.(event));
  }

  sent() {
    return this.calls.filter((c) => c.command === 'send_message');
  }
}

let backend: FakeBackend;

beforeEach(() => {
  backend = new FakeBackend();
  setBackendForTests(backend);
});

afterEach(() => setBackendForTests(undefined));

describe('Ultron ligado ao Core', () => {
  it('carrega sessões do Core e não se apresenta como demonstração', async () => {
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));
    expect(screen.queryByTestId('demo-badge')).not.toBeInTheDocument();

    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Sessões' }));
    expect(screen.getByText('Conversa real')).toBeInTheDocument();
  });

  it('envia ao provedor real, mostra o texto chegando e a resposta gravada', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.listener).not.toBeNull());
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));

    await user.type(screen.getByPlaceholderText(/Envie um comando/i), 'resuma o projeto{enter}');
    expect(backend.sent()[0].args).toEqual({
      sessionId: SESSION,
      providerId: 'claude-code',
      text: 'resuma o projeto',
    });
    expect(screen.getByText('resuma o projeto')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Parar resposta' })).toBeInTheDocument();
    expect(screen.getByTestId('neural-core-3d')).toHaveAttribute('data-core-state', 'thinking');

    backend.emit({ kind: 'agent.text_delta', sessionId: SESSION, payload: { text: 'É um ' } });
    backend.emit({ kind: 'agent.text_delta', sessionId: SESSION, payload: { text: 'assistente.' } });
    expect(screen.getByText('É um assistente.')).toBeInTheDocument();

    backend.messages = [
      { id: 'u1', sessionId: SESSION, role: 'user', text: 'resuma o projeto', createdAt: '2026-11-30T10:00:00Z', interrupted: false },
      { id: 'a1', sessionId: SESSION, role: 'assistant', text: 'É um assistente.', createdAt: '2026-11-30T10:00:01Z', interrupted: false },
    ];
    backend.emit({ kind: 'message.created', sessionId: SESSION, payload: { role: 'assistant' } });
    await act(async () => backend.pendingTurn?.({ reply: 'É um assistente.' }));
    await waitFor(() =>
      expect(screen.getByTestId('neural-core-3d')).toHaveAttribute('data-core-state', 'idle'),
    );
    expect(screen.getAllByText('É um assistente.')).toHaveLength(1);
  });

  it('o atalho global coloca o Ultron no modo flutuante', async () => {
    render(<App />);
    await waitFor(() => expect(backend.listener).not.toBeNull());
    const shell = document.querySelector('.shell');
    expect(shell).not.toHaveClass('shell--companion');
    act(() => backend.emit({ kind: 'ui.hotkey' }));
    await waitFor(() => expect(document.querySelector('.shell')).toHaveClass('shell--companion'));
    // Fora do app desktop não há o que encolher nem início automático.
    expect(backend.calls.some((c) => c.command === 'window.companion')).toBe(false);
    expect(screen.queryByText(/Iniciar com o sistema/)).not.toBeInTheDocument();
  });

  it('abre o modal com o pedido real de aprovação e devolve a decisão ao Core', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.listener).not.toBeNull());

    backend.emit({
      kind: 'approval.requested',
      sessionId: SESSION,
      payload: {
        approval_id: 'ap-1',
        session_id: SESSION,
        provider_id: 'native-engine',
        tool: 'write_file',
        input: { path: 'notas.md', content: 'oi' },
        call_hash: 'abc123',
        reason: 'requer aprovação humana',
      },
    });
    expect(screen.getByTestId('approval-modal')).toHaveTextContent('write_file');
    expect(screen.getByTestId('approval-call-hash')).toHaveTextContent('abc123');
    expect(screen.getByTestId('neural-core-3d')).toHaveAttribute('data-core-state', 'approval_required');

    await user.click(screen.getByRole('button', { name: 'Aprovar Esta Chamada' }));
    expect(backend.calls.find((c) => c.command === 'resolve_approval')?.args).toEqual({
      approvalId: 'ap-1',
      approved: true,
    });
    expect(screen.queryByTestId('approval-modal')).not.toBeInTheDocument();
  });

  it('não envia a um provedor indisponível e explica o porquê', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));

    await user.click(screen.getByRole('button', { name: 'Configurações' }));
    const select = screen.getByLabelText('Provedor ativo');
    expect(screen.getByRole('option', { name: /Native Engine \(indisponível\)/ })).toBeDisabled();
    expect(screen.getByTestId('core-status')).toHaveTextContent('/home/eu/ultron');
    expect(screen.getByTestId('core-status')).toHaveTextContent('nenhum CLI do CLI-Anything instalado');
    expect(select).toHaveValue('claude-code');
  });

  it('lista os programas que o Core controla pelo CLI-Anything', async () => {
    backend.st = status({ cliTools: ['blender', 'gimp'] });
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));

    await user.click(screen.getByRole('button', { name: 'Configurações' }));
    expect(screen.getByTestId('core-status')).toHaveTextContent('blender, gimp · via CLI-Anything');
  });

  it('libera e tira pastas pelas Configurações; a pessoal não sai', async () => {
    backend.st = status({ folders: { roots: ['/home/eu'], extra: [], protected: 42 } });
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));
    await user.click(screen.getByRole('button', { name: 'Configurações' }));

    const panel = screen.getByTestId('folders-panel');
    expect(panel).toHaveTextContent('/home/eu');
    expect(panel).toHaveTextContent('42 pastas de segredos');
    expect(screen.queryByRole('button', { name: 'Tirar /home/eu' })).toBeNull();

    // Caminho relativo: o Core recusa e o aviso aparece; o texto fica no campo.
    const input = screen.getByRole('textbox', { name: 'Caminho da pasta' });
    await user.type(input, 'Projetos');
    await user.click(screen.getByRole('button', { name: 'Liberar' }));
    await waitFor(() => expect(screen.getByText(/caminho completo/)).toBeInTheDocument());
    expect(input).toHaveValue('Projetos');

    await user.clear(input);
    await user.type(input, '/mnt/dados');
    await user.click(screen.getByRole('button', { name: 'Liberar' }));
    await waitFor(() => expect(screen.getByTestId('folders-panel')).toHaveTextContent('/mnt/dados'));
    expect(input).toHaveValue('');
    expect(backend.calls.find((c) => c.command === 'add_folder' && c.args.path === '/mnt/dados')).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Tirar /mnt/dados' }));
    await waitFor(() => expect(screen.getByTestId('folders-panel')).not.toHaveTextContent('/mnt/dados'));
  });

  it('conecta e remove servidores MCP pelas Configurações', async () => {
    backend.st = status({
      mcpServers: [{ name: 'mail', connected: true, tools: 3, detail: '', kind: 'stdio' }],
    });
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));
    await user.click(screen.getByRole('button', { name: 'Configurações' }));

    const panel = screen.getByTestId('mcp-panel');
    expect(panel).toHaveTextContent('mail · 3 ferramentas');

    await user.type(screen.getByRole('textbox', { name: 'Nome da conexão' }), 'spotify');
    await user.type(
      screen.getByRole('textbox', { name: 'Comando ou endereço do servidor' }),
      'https://mcp.exemplo.com/mcp',
    );
    // Endereço HTTP: aparece o campo do token.
    await user.type(screen.getByLabelText('Token de acesso'), 'tk');
    await user.click(screen.getByRole('button', { name: 'Conectar' }));
    await waitFor(() => expect(screen.getByTestId('mcp-panel')).toHaveTextContent('spotify'));
    expect(
      backend.calls.find((c) => c.command === 'add_mcp_server' && c.args.url === 'https://mcp.exemplo.com/mcp' && c.args.token === 'tk'),
    ).toBeTruthy();

    await user.click(screen.getByRole('button', { name: 'Remover spotify' }));
    await waitFor(() => expect(screen.getByTestId('mcp-panel')).not.toHaveTextContent('spotify'));
  });

  it('agenda lembretes e tarefas e avisa quando o lembrete chega', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'agenda')).toBe(true));
    await user.click(screen.getByRole('button', { name: 'Configurações' }));

    await user.selectOptions(screen.getByRole('combobox', { name: 'Tipo' }), 'task');
    await user.type(screen.getByRole('textbox', { name: 'Pedido da tarefa' }), 'Resuma meus e-mails');
    await user.type(screen.getByLabelText('Quando'), '2026-12-11T09:00');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Repetir' }), 'daily');
    await user.click(screen.getByRole('button', { name: 'Agendar' }));
    await waitFor(() => expect(screen.getByTestId('agenda-panel')).toHaveTextContent('Resuma meus e-mails'));
    expect(screen.getByTestId('agenda-panel')).toHaveTextContent('todo dia');
    const call = backend.calls.find((c) => c.command === 'add_agenda_item');
    expect(call?.args).toMatchObject({ kind: 'task', at: '2026-12-11 09:00', repeat: 'daily' });

    await user.click(screen.getByRole('button', { name: 'Cancelar Resuma meus e-mails' }));
    await waitFor(() =>
      expect(screen.getByTestId('agenda-panel')).not.toHaveTextContent('Resuma meus e-mails'),
    );

    act(() => backend.emit({ kind: 'agenda.reminder', payload: { text: 'tomar água' } }));
    expect(await screen.findByTestId('notice')).toHaveTextContent('Lembrete: tomar água');
  });

  it('aprova por um tempo e mostra o dia na aba Hoje', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));
    act(() =>
      backend.emit({
        kind: 'approval.requested',
        sessionId: SESSION,
        payload: {
          approval_id: 'a1',
          session_id: SESSION,
          provider_id: 'native-engine',
          tool: 'write_file',
          reason: 'escrever',
          input: { path: 'a.txt' },
          call_hash: 'h',
          grantable: true,
        },
      }),
    );
    await user.click(await screen.findByRole('button', { name: 'Aprovar por 15 min' }));
    expect(
      backend.calls.find((c) => c.command === 'resolve_approval' && c.args.grantMinutes === 15),
    ).toBeTruthy();

    // Digitar no terminal: o modal mostra a janela e não oferece prazo.
    act(() =>
      backend.emit({
        kind: 'approval.requested',
        sessionId: SESSION,
        payload: {
          approval_id: 'a2',
          session_id: SESSION,
          tool: 'type_text',
          grantable: false,
          target: 'pwsh — Windows PowerShell',
        },
      }),
    );
    await screen.findByRole('button', { name: 'Aprovar Esta Chamada' });
    expect(screen.getByTestId('approval-target')).toHaveTextContent('pwsh — Windows PowerShell');
    expect(screen.queryByRole('button', { name: 'Aprovar por 15 min' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Negar Execução' }));

    await user.click(screen.getByRole('button', { name: 'Hoje' }));
    expect(await screen.findByText('editou um arquivo: a.txt')).toBeInTheDocument();
    expect(screen.getByTestId('timeline-counts')).toHaveTextContent('1 pelo prazo');
    await waitFor(() => expect(screen.getByTestId('grants')).toHaveTextContent('write_file até 10:30'));
    await user.click(screen.getByRole('button', { name: 'Revogar' }));
    await waitFor(() => expect(screen.queryByTestId('grants')).toBeNull());
  });

  it('grava um procedimento e manda repetir pela conversa', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'procedures')).toBe(true));
    await user.click(screen.getByRole('button', { name: 'Configurações' }));
    await user.click(screen.getByRole('button', { name: /Gravar procedimento/ }));
    expect(await screen.findByTestId('recording')).toHaveTextContent('Gravando · 2 passos');
    await user.type(screen.getByRole('textbox', { name: 'Nome do procedimento' }), 'Fechar caixa');
    await user.click(screen.getByRole('button', { name: 'Parar e salvar' }));
    await waitFor(() => expect(screen.getByTestId('procedures-panel')).toHaveTextContent('Fechar caixa · 2 passos'));

    await user.click(screen.getByRole('button', { name: 'Repetir Fechar caixa' }));
    await waitFor(() =>
      expect(
        backend.calls.find((c) => c.command === 'send_message' && c.args.text === 'Repita o procedimento "Fechar caixa".'),
      ).toBeTruthy(),
    );
  });

  it('sem transcrição, Conversar baixa a voz sozinho e mostra o andamento', async () => {
    backend.st = status({
      voice: { stt: false, tts: false, detail: 'sem voz', canInstall: true, installing: false },
    });
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));
    await user.click(screen.getByRole('button', { name: 'Conversa contínua' }));
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'install_voice')).toBe(true));
    expect(screen.getByTestId('notice')).toHaveTextContent('Baixando a voz');

    act(() =>
      backend.emit({
        kind: 'voice.install_progress',
        payload: { stage: 'model', downloaded: 42, total: 100 },
      }),
    );
    expect(await screen.findByTestId('voice-install')).toHaveTextContent('42%');

    backend.st = status({ voice: { stt: true, tts: false, detail: 'ok', canInstall: false } });
    const before = backend.calls.filter((c) => c.command === 'status').length;
    act(() => backend.emit({ kind: 'voice.install_done', payload: { ok: true, detail: 'voz pronta' } }));
    await waitFor(() => expect(screen.queryByTestId('voice-install')).toBeNull());
    await waitFor(() =>
      expect(backend.calls.filter((c) => c.command === 'status').length).toBeGreaterThan(before),
    );
  });

  it('a voz natural é opcional: baixa na primeira escolha, mostra o andamento e dá para voltar', async () => {
    backend.st = status({
      voice: {
        stt: true,
        tts: true,
        detail: 'ok',
        ttsEngine: 'system',
        piperAvailable: true,
        piperInstalled: false,
      },
    });
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));

    await user.click(screen.getByRole('button', { name: 'Configurações' }));
    const toggle = await screen.findByRole('checkbox', { name: /Voz natural/ });
    expect(toggle).not.toBeChecked();
    await user.click(toggle);
    await waitFor(() =>
      expect(
        backend.calls.find((c) => c.command === 'set_tts_engine' && c.args.engine === 'piper'),
      ).toBeTruthy(),
    );
    expect(screen.getByTestId('notice')).toHaveTextContent('Baixando a voz natural');

    act(() =>
      backend.emit({
        kind: 'voice.piper_progress',
        payload: { stage: 'voice', downloaded: 50, total: 100 },
      }),
    );
    expect(await screen.findByRole('checkbox', { name: /Baixando a voz natural \(50%\)/ })).toBeDisabled();

    backend.st = status({
      voice: {
        stt: true,
        tts: true,
        detail: 'ok',
        ttsEngine: 'piper',
        piperAvailable: true,
        piperInstalled: true,
      },
    });
    act(() => backend.emit({ kind: 'voice.piper_done', payload: { ok: true, detail: 'voz natural pronta' } }));
    const ready = await screen.findByRole('checkbox', { name: 'Voz natural (Piper)' });
    await waitFor(() => expect(ready).toBeChecked());

    await user.click(ready);
    await waitFor(() =>
      expect(
        backend.calls.find((c) => c.command === 'set_tts_engine' && c.args.engine === 'system'),
      ).toBeTruthy(),
    );
  });

  it('com tts_command no config a escolha da voz não aparece', async () => {
    backend.st = status({
      voice: { stt: true, tts: true, detail: 'ok', ttsEngine: 'custom', piperAvailable: true },
    });
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));
    await user.click(screen.getByRole('button', { name: 'Configurações' }));
    expect(await screen.findByRole('checkbox', { name: /Ler respostas/ })).toBeInTheDocument();
    expect(screen.queryByRole('checkbox', { name: /Voz natural/ })).toBeNull();
  });

  it('mostra auditoria real e o estado vazio do grafo sem vault', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));

    await user.click(screen.getByRole('button', { name: 'Auditoria' }));
    expect(await screen.findByText('Bash → requer aprovação humana')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Grafo' }));
    expect(await screen.findByTestId('graph-empty')).toHaveTextContent('ULTRON_VAULT');
  });

  it('fala a resposta frase a frase enquanto ela chega, sem ler marcação', async () => {
    backend.st = status({ voice: { stt: false, tts: true, detail: 'fala ativa' } });
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.listener).not.toBeNull());
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));

    await user.type(screen.getByPlaceholderText(/Envie um comando/i), 'abra o bloco de notas{enter}');
    const spoken = () => backend.calls.filter((c) => c.command === 'speak').map((c) => c.args.text);

    backend.emit({ kind: 'agent.text_delta', sessionId: SESSION, payload: { text: '**Abrindo** o Bloco ' } });
    expect(spoken()).toEqual([]);
    backend.emit({ kind: 'agent.text_delta', sessionId: SESSION, payload: { text: 'de Notas agora. Pron' } });
    // A primeira frase sai antes do turno terminar.
    await waitFor(() => expect(spoken()).toEqual(['Abrindo o Bloco de Notas agora.']));

    backend.emit({ kind: 'agent.text_delta', sessionId: SESSION, payload: { text: 'to' } });
    await act(async () => backend.pendingTurn?.({ reply: '**Abrindo** o Bloco de Notas agora. Pronto' }));
    await waitFor(() => expect(spoken()).toEqual(['Abrindo o Bloco de Notas agora.', 'Pronto']));
  });

  it('conversa contínua sem transcrição configurada avisa e não liga', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));

    await user.click(screen.getByRole('button', { name: 'Conversa contínua' }));
    expect(screen.getByTestId('notice')).toHaveTextContent('whisper.cpp');
    expect(screen.getByRole('button', { name: 'Conversa contínua' })).toHaveAttribute(
      'aria-pressed',
      'false',
    );
  });

  it('Push-to-Talk sem transcrição configurada avisa em vez de fingir que ouviu', async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'status')).toBe(true));
    await waitFor(() => expect(backend.calls.some((c) => c.command === 'list_messages')).toBe(true));

    await user.click(screen.getByRole('button', { name: 'Push-to-Talk' }));
    expect(screen.getByTestId('notice')).toHaveTextContent('whisper.cpp');
    expect(screen.getByTestId('neural-core-3d')).toHaveAttribute('data-core-state', 'idle');
    expect(backend.calls.some((c) => c.command === 'transcribe')).toBe(false);
  });
});

describe('recargas fora de ordem', () => {
  it('uma resposta antiga da lista de mensagens não apaga a mais nova', async () => {
    const slow = new FakeBackend();
    const resolvers: Array<(v: MessageDto[]) => void> = [];
    let intercept = false;
    const base = slow.invoke.bind(slow);
    slow.invoke = (<T,>(command: string, args: Record<string, unknown> = {}) => {
      if (command === 'list_messages' && intercept) {
        slow.calls.push({ command, args });
        return new Promise<T>((resolve) => resolvers.push(resolve as (v: MessageDto[]) => void));
      }
      return base<T>(command, args);
    }) as typeof slow.invoke;
    setBackendForTests(slow);
    render(<App />);
    await waitFor(() => expect(slow.listener).not.toBeNull());
    await waitFor(() => expect(slow.calls.filter((c) => c.command === 'pending_approvals').length).toBe(1));
    intercept = true;

    const old: MessageDto[] = [
      { id: 'u1', sessionId: SESSION, role: 'user', text: 'pergunta', createdAt: '2026-11-30T10:00:00Z', interrupted: false },
    ];
    const fresh: MessageDto[] = [
      ...old,
      { id: 'a1', sessionId: SESSION, role: 'assistant', text: 'resposta nova', createdAt: '2026-11-30T10:00:01Z', interrupted: false },
    ];
    slow.emit({ kind: 'message.created', sessionId: SESSION, payload: { role: 'user' } });
    slow.emit({ kind: 'message.created', sessionId: SESSION, payload: { role: 'assistant' } });
    await waitFor(() => expect(resolvers.length).toBe(2));
    // A recarga mais nova responde primeiro; a antiga chega depois.
    await act(async () => resolvers[1](fresh));
    await act(async () => resolvers[0](old));
    expect(screen.getByText('resposta nova')).toBeInTheDocument();
  });
});
