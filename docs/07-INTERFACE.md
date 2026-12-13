# 07. Interface (`apps/desktop`)

React 19 + TypeScript 5.7 + Three.js 0.174 + Vite 6, com Bun (gerenciador e `bun test`),
empacotada pelo Tauri v2 (`src-tauri`). Sem ESLint nem Prettier. A interface **não executa
nada no sistema**: tudo passa pelo Core (comandos de `commands.rs`). Quando não há Core,
entra em **modo demonstração** e diz isso na tela.

## 1. Três modos de conexão (`src/services/backend.ts`)

| Modo | Detecção | Comandos | Eventos |
| ---- | -------- | -------- | ------- |
| **Tauri** | `__TAURI_INTERNALS__` no `window` | `invoke('ultron_invoke', {command, args})` | `listen('ultron://event')` |
| **Ponte HTTP** (dev no navegador) | `?bridge=URL&token=…` na URL (guardado em `sessionStorage`, chave `ultron.bridge`) ou `VITE_ULTRON_BRIDGE_URL`/`_TOKEN` | `POST {base}/invoke/<comando>` com `x-ultron-token` | SSE em `{base}/events?token=…` |
| **Demonstração** | nenhum dos dois | simulação local (`useDemoStore`) | nenhum |

`useUltronStore()` escolhe `useCoreStore` ou `useDemoStore` uma vez por janela.
O resultado de `detectBackend()` fica em cache; `setBackendForTests` permite injetar um.

Ponte (`crates/ultron-app/src/bin/ultron-bridge.rs`): só em `127.0.0.1`; exige token
(`ULTRON_BRIDGE_TOKEN` com ≥ 16 caracteres, ou um UUID aleatório impresso na saída) em
`x-ultron-token` ou `?token=`; só responde à origem do Vite (`--origin`, padrão
`http://localhost:1420`; responde 403 a outra). Argumentos: `--port` (1421), `--data-dir`
(`.ultron-dev`), `--origin`. Parser HTTP manual (sem chunked, sem TLS), corpo até 32 MiB,
SSE com `: ping` a cada 15 s e `ui.resync` quando o assinante atrasa. **Divergência de
porta**: o `vite.config.ts` fixa a porta **1430** (`strictPort`) e o `devUrl` do Tauri também
é 1430, mas o padrão de `--origin` da ponte e o README citam **1420**: para usar a ponte
com o Vite atual, passe `--origin http://localhost:1430`.

### Comandos (`COMMANDS` em `commands.rs`, 31) e os do desktop

Core: `status`, `list_sessions`, `create_session`, `list_messages`, `send_message`,
`cancel_turn`, `pending_approvals`, `resolve_approval` (aceita `grantMinutes`), `set_profile`,
`add_folder`, `remove_folder`, `add_mcp_server`, `remove_mcp_server`, `agenda`,
`add_agenda_item`, `cancel_agenda_item`, `grants`, `revoke_grants`, `timeline`, `procedures`,
`start_recording`, `stop_recording`, `discard_recording`, `delete_procedure`, `audit_log`,
`knowledge_graph`, `transcribe`, `install_voice`, `set_tts_engine`, `speak`, `stop_speaking`.

Só no Tauri (interceptados em `main.rs::ultron_invoke`): `window.companion`,
`window.minimize`, `window.maximize`, `window.close` (só esconde), `autostart.get`,
`autostart.set`.

### Eventos tratados (`useCoreStore.ts`)

`agent.text_delta` (acumula o texto e fala frase a frase), `agent.tool_started`/`_completed`
(liga/desliga "usando ferramentas"), `approval.requested`/`approval.resolved`,
`message.created` (recarrega a conversa), `session.created`/`.updated`, `agenda.reminder`,
`agenda.task_started`/`_done`, `voice.install_*`, `voice.piper_*`, `ui.hotkey`, `ui.resync`.

## 2. Tela única (`App.tsx`)

### Barra superior

Botão Sessões; marca "Ultron" (com selo "Demonstração" fora do modo Core); abas
**Núcleo** (`hud`), **Hoje** (`today`), **Grafo** (`graph`), **Auditoria** (`monitor`);
Configurações; alternar modo compacto (Floating Companion); no Tauri, minimizar,
maximizar e fechar (a janela não tem a barra do Windows: `decorations: false`).

### Popover "Sessões"

Lista as sessões (título, provedor, hora, ponto de estado) e cria nova.

### Popover "Configurações" (na ordem, com a condição de aparecer)

1. Provedor ativo (opções indisponíveis desabilitadas).
2. Perfil de autonomia (`Observer`, `Assisted`, `Trusted Project`, `Autonomous Sandbox`).
3. Status do Core: pasta de trabalho, memória, voz, programas do CLI-Anything e o motivo de
   cada provedor indisponível (`Modo demonstração · nada é executado` se não há Core).
4. **Pastas** (`FoldersPanel`): pastas liberadas; só as extras saem; mostra quantas estão
   protegidas.
5. **Conexões MCP** (`McpServersPanel`): ponto verde se conectado + nº de ferramentas; um
   campo decide entre `url` e `command`; token só para URL; aviso de que entram ao reiniciar.
6. **Procedimentos** (`ProceduresPanel`): gravar, parar e salvar, descartar, repetir, apagar.
7. **Agenda** (`AgendaPanel`): lembretes e tarefas, repetição, cancelar.
8. **Voz**: *Instalar voz (≈150 MB)* (se não há STT e dá para instalar).
9. Atender quando eu disser "Ultron".
10. Ler respostas em voz alta (se há TTS).
11. Voz natural (Piper) (se disponível e não houver `tts_command`).
12. Iniciar com o sistema (só no desktop).

### Área principal

- **Núcleo** (`ParticleModel`, `NeuralCoreScene` de reserva): 102.400 partículas simuladas
  em GPU (`GPUComputationRenderer`, 320²). A forma reflete o estado: ocioso = núcleo,
  pensando = transformer, ouvindo = núcleo mais ativo, executando = circuito, aguardando
  aprovação = cadeado (`ACTIVITY_SHAPE`; formas disponíveis: núcleo, transformer, circuito,
  chip, cadeado; também abre um `.glb`). Sem WebGL 2 usa `NeuralCoreScene` (fitas de
  plasma, 4.000 brasas, anéis). Rótulos de estado: Online, Pensando, Ouvindo, Executando,
  Aprovação (`coreState.ts`). Abaixo: botão **Push-to-Talk** e, no Core, **Conversar**.
- **Hoje** (`TimelinePanel`): conta o dia (conversas, ações, aprovadas, negadas, "pelo
  prazo"), lista cronológica em português, navegação por dia e as aprovações com prazo
  ativas com "Revogar". Rótulos: Conversa, Ação, Aprovação, Pelo prazo, Negado, Agenda,
  Memória, Problema.
- **Grafo** (`KnowledgeGraph3D`): `knowledge_graph` devolve até 400 notas e seus links; o
  `layoutGraph` fica com as **48 mais conectadas**, agrupa por pasta e posiciona por
  repulsão + molas (160 passos, semente fixa: o mesmo vault gera o mesmo desenho). Arrasta
  para girar, rola para dar zoom, inspetor com fonte, grupo, resumo e conexões. Sem vault, mostra
  estado vazio explicando `ULTRON_VAULT`. Os "satélites" ao redor de cada nó são
  decorativos (PRNG de semente fixa), não são notas.
- **Auditoria** (`AgentMonitorPanel`): lista plana das decisões da política e eventos
  (`audit_log`, até 100), com hora, tipo, resumo, provedor e decisão (`allow`, `deny`,
  `require_approval`). Não mostra agentes conectados, tempo de sessão, última atividade nem
  erros.

### Chat (painel lateral)

Mensagens em streaming (mensagem virtual `stream-<sessão>` até a resposta ser gravada),
rótulo "PolicyEngine" nas de sistema, chips de sugestão enquanto não há mensagem do
usuário, aviso (`notice`), barra de progresso da instalação de voz, campo de envio que vira
**Parar** enquanto há turno. "Nova conversa" faz as mensagens se desfazerem em partículas
(`disintegrate`). O campo mostra "Aguardando sua aprovação…" e fica desabilitado com
aprovação pendente.

### Modal de aprovação (`ApprovalModal`)

Mostra: motivo, ferramenta, provedor, "Efeito externo" (o Core **não** envia esse dado: o
modal exibe "—"), parâmetros (JSON), **hash da chamada** e "+N na fila". Botões: **Negar
Execução** (recebe o foco inicial), **Aprovar por 15 min** (só se `grantable`) e **Aprovar
Esta Chamada**. Esc nega; Tab fica preso dentro do modal. Enquanto há aprovação pendente,
`header` e `main` ficam `inert` (nada de digitar, trocar sessão ou agir por trás). O risco
é sempre exibido como `L2`. O hash é só exibido: a vinculação à chamada é feita no Core.

### Floating Companion

Não é uma janela separada: é a **mesma janela** `main` redimensionada. No Rust
(`set_companion`): 420×640, mínimo 360×480, sempre por cima, canto inferior direito do
monitor (margem de 16 px × escala); ao sair, 1380×860, mínimo 960×640, centralizada. No
front, a classe `shell--companion` limita a largura e o `ParticleModel` recebe `compact`.
O atalho global liga o modo e começa a ouvir.

## 3. Estado no front (`src/stores`)

- `types.ts`: interface `UltronStore` (~60 membros) comum ao Core e à demonstração.
- `useCoreStore.ts` (~1.200 linhas): carga inicial (`status`, sessões — cria "Primeira
  conversa" se vazio —, mensagens, aprovações pendentes, agenda, procedimentos), eventos,
  envio, voz, janela, companion. O provedor inicial é o primeiro disponível de
  `claude-code`, `native-engine`, `antigravity-acp`, `kiro-acp`. Proteção de ordem
  (`loadSeq`): só a recarga mais recente de cada sessão vale. `coreState` por prioridade:
  aprovação pendente → gravação/escuta → turno com ferramenta → turno → ocioso.
- `useDemoStore.ts`: dados **fictícios**, declarados como tal (provedores fixos, 8 nós de
  grafo, respostas simuladas, aprovação simulada para palavras como "publicar", "enviar",
  "deploy"; o "hash" `sha256:` de `ultronBridge.ts::computeCallHash` **não é SHA-256**).
- `services/ultronBridge.ts` — apesar do nome, **não é** a ponte HTTP: é o material do modo
  demonstração.
- `services/speech.ts` (`speakable`, `SentenceStream`, `wakeCommand`),
  `services/recorder.ts` (`startRecording`, `VoiceActivity`, `downsample`, `encodeWavBase64`).

## 4. Casca Tauri (`src-tauri/src/main.rs`)

- Plugins: `single-instance` (abrir de novo só traz a janela), `autostart`
  (`LaunchAgent` no macOS; argumento `--minimized` sobe escondido), `global-shortcut`,
  `notification`.
- **Atalho global**: padrão `Super+Alt+U` (Win+Alt+U), configurável (`hotkey` /
  `ULTRON_HOTKEY`; vazio desliga). Pressionar: se a janela está visível e em foco, esconde;
  senão liga o modo flutuante, mostra a janela e emite `ui.hotkey` (a interface começa a
  ouvir). Parse ou registro com falha só registra no stderr; o app segue.
- **Bandeja**: *Abrir o Ultron*, *Conversar (modo flutuante)*, *Iniciar com o sistema*
  (item marcável), *Sair*. Clique esquerdo mostra a janela. Fechar a janela só **esconde**.
- **Notificações do sistema** para `agenda.reminder` e `agenda.task_done`, mesmo com a janela
  escondida.
- `setup`: lê o `AppConfig` de `app_data_dir`; se `voice.piper_dir` não está definido usa um
  caminho ASCII (`safe_data_dir`); sem `project_root`, usa a pasta pessoal; localiza o
  `ultron-hook` (ao lado do executável, nos recursos ou em `target/{debug,release}` do
  workspace); inicia `UltronApp::start`; encaminha cada evento do Core para a janela
  (`ui.resync` em `Lagged`).
- `tauri.conf.json`: janela 1380×860 (mín. 960×640), `decorations: false`, `visible: false`
  até `reveal`, `csp: null`, identificador `dev.ultron.requests`. `beforeDevCommand` compila
  o `ultron-hook` antes de subir o Vite. `capabilities/default.json` só tem `core:default`,
  arrastar e maximizar (funciona porque o front nunca chama os plugins; tudo vai por
  `ultron_invoke`).
- **Instaladores**: `bun run installer:windows` (NSIS por usuário, em PT-BR, e MSI, com
  `ultron-hook.exe` e `ultron-speak.py`) e `bun run installer` (deb, rpm, AppImage), em
  `apps/desktop/src-tauri/target/release/bundle/`.

## 5. Scripts e testes

`dev` (`vite`), `build` (`tsc -b && vite build`), `preview`, `tauri`, `installer`,
`installer:windows`, `test` (`bun test`), `test:watch`. Config de teste: `bunfig.toml`
(`preload` de `src/test/dom.ts` e `setup.ts`, `root = ./src`).

Nove arquivos de teste, todos em jsdom, sem WebGL (o `setup.ts` faz `getContext` devolver
`null`, o que força os fallbacks 3D):

| Arquivo | Cobre |
| ------- | ----- |
| `App.test.tsx` (demo) | HUD, sessões, auditoria, modal L2 com hash, bloqueio da UI durante aprovação (foco preso), Esc nega, grafo, fallback sem WebGL 2, Push-to-Talk |
| `App.core.test.tsx` (Core, `FakeBackend`) | sessões, streaming, modal real, pastas, MCP, agenda, aprovar por prazo + "Hoje", procedimentos, instalação de voz e Piper, auditoria, conversa contínua, recargas fora de ordem |
| `services/ultronBridge.test.ts` | hashes da demo, aprovação de efeito externo, respostas simuladas sem afirmar política |
| `services/speech.test.ts`, `services/recorder.test.ts` | `speakable`, `SentenceStream`, `wakeCommand`, `VoiceActivity` |
| `effects/disintegrate.test.ts`, `effects/particleModel/*.test.ts` | amostragem de partículas, movimento por estado |

**Não cobertos**: `layoutGraph` isolado, gravação real com microfone, `bridgeBackend`, o
`main.rs` do Tauri (sem testes Rust no app), `ParticleModel` com WebGL real, persistência da
palavra de ativação e `autostart`. O fluxo de voz foi testado só nos casos "sem STT".
