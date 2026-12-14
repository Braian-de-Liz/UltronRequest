# UltronRequest

Camada pessoal de IA para desktop (Rust + Tauri v2). O planejamento está em
[`Specs-plan.md`](Specs-plan.md) (Plano Diretor) e [`TDD.md`](TDD.md) (estratégia test-first). A documentação do **estado atual** (arquitetura, segurança, ferramentas, configuração e lacunas) está em [`docs/`](docs/README.md).

## Estado atual

Todas as **10 fases de engenharia** do backend (Fases 1 a 10) foram concluídas
com TDD determinístico e offline, e a **interface desktop futurista 3D** em
React + TypeScript + Three.js (`apps/desktop`) está implementada e testada com
`bun:test`.

| Crate / App | Conteúdo |
| ----------- | -------- |
| `ultron-events` | `UltronEvent` com `correlation_id` obrigatório, tipos canônicos (sessão, agente, processo e hooks) e `EventBus` que nunca bloqueia o produtor |
| `ultron-storage` | SQLite em WAL, migrações versionadas com checksum, escritor único, backup (`VACUUM INTO`) |
| `ultron-core` | Portas `Clock`, `Ids`, `ToolRuntime` e `Sleeper`, máquina de estados de sessão, `SessionManager`, `UltronCore`, `ChatService` (Agent Provider Mode), `NativeEngine`, `ProcessObserver`, `HookIngestor`, `MultiAgentCoordinator` (delegação isolada sem herança de permissões e verificação pré-consolidação), `generalize_procedures` (proposta `Proposed`, nunca auto-ativada), `Secret` e logs JSON |
| `ultron-providers` | Contratos `AgentProvider` e `LlmProvider`, `ClaudeCodeProvider` (`stream-json`, hooks, retomada), `AcpProvider` (cliente do Agent Client Protocol v1 para Kiro e Antigravity: negociação de capacidades NFR-012, turno encerrado pelo `stopReason`, retomada por `session/load` sem repetir o histórico e permissões roteadas ao `PolicyEngine`) e decodificadores SSE (Anthropic e OpenAI-compatible) |
| `ultron-security` | Policy Engine determinístico (níveis L0–L3, tabela de decisão completa dos 4 perfis de autonomia, aprovações vinculadas ao hash da chamada, normalização de caminhos, auditoria JSONL) e binário `ultron-hook` (`PreToolUse`, fail-closed) |
| `ultron-memory` | Memory Engine & Knowledge Integration: parser de frontmatter/headings/`[[wikilinks]]`, `VaultIndex` em SQLite FTS5 (`unicode61 remove_diacritics 2`) + grafo de links/backlinks/aliases, `VaultWriter` com propriedade por pasta (`Ultron/` e `Inbox/`), propostas com proveniência, consolidação, importação transacional do `graph.json` do Graphify e `MemoryEngine` com degradação graciosa sem vault |
| `ultron-desktop` | Desktop Operator: escada de ações (`select_rung`), abstração portátil `OsOperator` (`FakeOsOperator` + `SystemOsOperator`), catálogo de tools de sistema (L0–L3 + validação), `LocalBrowserEngine` com sanitização de HTML hostil e bloqueio de efeito externo pelo `PolicyEngine`, e gravação/replay determinístico de procedimentos em `Inbox/` |
| `ultron-voice` | Voice Interface: máquina de estados Push-to-Talk, VAD/STT (`ScriptedStt` + métrica WER em PT-BR), `TtsPlayer` por sentença com barge-in e fallback, `VoiceProfileStore` (sem envio remoto sem aprovação) e pipeline de voz com invariante do Cenário Crítico 11 (áudio ambiente nunca confirma L2+) |
| `ultron-win` | Chamadas nativas do Windows para o operador de sistema (janelas, foco, teclado/mouse por `SendInput`, UI Automation, captura de tela por GDI, processos, Shell/menu Iniciar). Único crate com `unsafe`: cada bloco tem comentário `SAFETY` exigido pelo clippy; a API pública é segura e, fora do Windows, devolve "não suportado" |
| `ultron-mcp` | MCP Server local (stdio e `LoopbackMcpServer` HTTP em loopback com autenticação Bearer obrigatória, escopo por projeto e esquemas `schemars`) e `McpClient` para servidores externos (risco padrão restritivo `L2` + `external_effect`, isolamento de queda e resistência a injeção em descrições) |
| `ultron-testkit` | `ManualClock`, `ManualClockSleeper`, `SequentialIds`, `ScriptedAgent`, `ScriptedLlm`, `FakeTools`, `RecordingAudit`, binários `fake-claude` e `fake-acp` e roteiros de contrato |
| `ultron-app` | Camada de aplicação sem Tauri: `UltronApp` sobe o Core com dados persistentes e registra o que existe na máquina (Claude Code com `ultron-hook`, Kiro e Antigravity por ACP, todos com as ferramentas do Ultron pelo gateway MCP e aprovação pelo modal, motor Nativo com provedor HTTP e ferramentas reais), aprovação pela interface, memória do vault no contexto, operador de sistema, voz (STT/TTS por comando) e a ponte HTTP de desenvolvimento `ultron-bridge` |
| `apps/desktop` | Interface futurista React + TypeScript + **Three.js 3D** (`NeuralCoreScene` reativo ao estado do Core, `KnowledgeGraph3D` interativo para Vault + Graphify, HUD glassmorphic, chat com proveniência, Push-to-Talk, Agent & Policy Audit Monitor, modo Floating Companion e Modal de Aprovação L2+ vinculado ao hash da chamada) |

Fase 2 entregue por completo: processo por turno, mapeamento de eventos do
`stream-json`, morte do processo, timeout, saída enorme, cancelamento sem
processo órfão, retomada após reinício do Core, conversa ponta a ponta com o
`fake-claude` persistida no SQLite, MCP Server local (`project_context` e
`agent_session_status`), hooks `PreToolUse` com `ultron-hook` + Policy Engine
(fail-closed, auditoria e timeout) e teste de camada fina garantindo que o modo
Claude Code nunca invoca `LlmProvider`.

Fase 3 entregue por completo: decodificadores SSE (Anthropic e OpenAI-compatible)
com fixtures gravadas (texto, múltiplas tools, JSON fragmentado, raciocínio
estendido, `max_tokens`, erros 401/429/5xx/truncado/vazio), `NativeEngine` com
loop de ferramentas, limite de iterações, detecção de ciclos, backoff com
`Retry-After` verificado via `ManualClock`, invariante de propriedade "nenhuma
tool executa sem decisão `Allow` auditada do `PolicyEngine`", resistência a
injeção em resultados de tool, cancelamento consistente, equivalência entre
adaptadores Anthropic e OpenAI-compatible e troca de engine (Agent ↔ Native)
na mesma sessão preservando histórico e auditoria.

Migrações SQL ficam em `resources/migrations/`. Uma migração publicada nunca é editada: crie uma nova.

## Rodando de verdade

A interface usa o Core real sempre que há um: no app desktop (Tauri) ou no
navegador pela ponte de desenvolvimento. Sem nenhum dos dois, ela entra em
**modo demonstração** e diz isso na tela.

O frontend usa o [Bun](https://bun.sh) como gerenciador de pacotes
(`bun.lock`) e para os testes (`bun:test`, com jsdom); o Vite continua
servindo e empacotando a interface.

```bash
bun --cwd apps/desktop install                     # dependências da interface (uma vez)

# App desktop (Linux precisa de libwebkit2gtk-4.1-dev); o `tauri dev` já
# recompila o `ultron-hook` (política do Ultron no Claude Code) antes de subir
bun --cwd apps/desktop run tauri dev

# Ou no navegador, com a ponte HTTP (loopback + token + origem do Vite);
# aqui compile o hook antes: cargo build -p ultron-security --bin ultron-hook
ULTRON_BRIDGE_TOKEN=$(openssl rand -hex 16) cargo run -p ultron-app --bin ultron-bridge
bun --cwd apps/desktop run dev
# abra http://localhost:1420/?bridge=http://127.0.0.1:1421&token=<o mesmo token>
```

O que liga cada peça (variáveis de ambiente ou `config.json` na pasta de dados):

| Peça | Como ligar |
| ---- | ---------- |
| Arquivos | O Ultron mexe em **toda a pasta pessoal** e nas pastas extras liberadas nas Configurações (ou em `extra_folders` no `config.json`, ou `ULTRON_EXTRA_FOLDERS` separado como o PATH). Vale na hora, sem reabrir, para o motor Nativo, os agentes ACP e o hook do Claude Code. Pastas de segredos ficam sempre protegidas, mesmo dentro de uma liberada: `.ssh`, credenciais de nuvem e do Windows, perfis de navegador (senhas e cookies), configurações de agentes (`.claude`, `.gemini`...) e os dados do próprio Ultron. Ler é livre; escrever pede aprovação |
| Pasta de trabalho | Onde os agentes começam e de onde partem caminhos relativos: `ULTRON_PROJECT_ROOT`, senão a pasta pessoal. Não importa de onde o app foi aberto (pelo menu Iniciar seria a pasta do programa) |
| Claude Code | `claude` no PATH (ou `ULTRON_CLAUDE_BIN`); roda na pasta de trabalho, como provedor do Ultron: recebe as ferramentas do Ultron por MCP e mantém as próprias (terminal, edição, web, skills, MCPs dele), que o Ultron usa sob a política dele (ver *Agentes externos são provedores do Ultron*). Ao abrir, o app confere a versão do hook (`ultron-hook version`): um hook desatualizado desliga o Claude Code com a instrução para recompilar, em vez de bloquear toda ferramenta |
| Antigravity | `agy` 1.5+ no PATH (ou `ULTRON_AGY_BIN`), logado uma vez com `agy acp --login`; roda `agy acp` na pasta de trabalho. Desliga com `"antigravity": { "enabled": false }` |
| Kiro | `ULTRON_KIRO_BIN` ou `"kiro": { "enabled": true }` com `kiro-cli` no PATH; roda `kiro-cli acp` |
| Motor Nativo | `ANTHROPIC_API_KEY`, ou `ULTRON_NATIVE_API=ollama` + `ULTRON_NATIVE_MODEL` (+ `ULTRON_NATIVE_BASE_URL`) |
| Memória | Funciona sem configurar: sem `ULTRON_VAULT`, o Ultron guarda tudo na pasta `memoria` dos dados do app; com `ULTRON_VAULT`, usa o seu vault Markdown/Obsidian (escrevendo só em `Ultron/` e `Inbox/`). **Automática**: depois de 10 minutos de conversa parada (`memory_idle_secs` no `config.json` ou `ULTRON_MEMORY_IDLE_SECS`; `0` desliga), o resumo da conversa vai para `Ultron/Conversas/<data>-<sessão>.md`, feito pelo motor Nativo quando ele está ligado (senão, um resumo extraído das mensagens). A ferramenta `remember` (L1, de todos os cérebros) guarda fatos e preferências seus em `Ultron/Memoria/fatos.md`, que o Nativo recebe em toda conversa; dá para editar ou apagar a nota à vontade |
| Voz | **Ouvir sem instalar nada à mão**: na primeira vez que você toca em *Conversar* (ou em *Instalar voz* nas Configurações), o Ultron baixa sozinho a transcrição do whisper.cpp, que roda no seu computador (o áudio não sai dele): o modelo (`base`, ≈150 MB; troque com `"voice": { "model": "small" }` ou `ULTRON_WHISPER_SIZE`) do repositório oficial no Hugging Face, conferido pelo SHA-256, e, no Windows, o programa `whisper-cli` da última versão do whisper.cpp no GitHub. Mostra o andamento e liga sem reabrir. No Linux e no macOS o modelo vem sozinho e o programa é o do sistema (`whisper-cli` do pacote whisper.cpp; no macOS `brew install whisper-cpp`). Quem já tem whisper.cpp pode seguir com `whisper-cli` + `ULTRON_WHISPER_MODEL`. **Palavra de ativação**: com *Atender quando eu disser “Ultron”* ligado, o Ultron ouve frases curtas com a conversa desligada e só reage às que começam com o nome dele ("Ultron, abre o Spotify"); a transcrição é local e o que não é chamado é descartado. Precisa do app aberto (pode estar na bandeja). Para falar: `espeak-ng`/`say`/SAPI para falar (no Windows, a voz pt-BR instalada, como a Maria). **Conversa contínua**: o botão *Conversar* deixa o microfone aberto, percebe sozinho quando você termina de falar, responde falando e volta a ouvir; tocar no microfone enquanto o Ultron fala o interrompe. As respostas são faladas frase a frase enquanto chegam, sem ler marcação nem código (dá para desligar nas Configurações). **Voz natural (opcional)**: nas Configurações, *Voz natural (Piper)* troca a voz do sistema por uma voz neural que roda no computador (nenhum texto sai dele). Na primeira escolha o Ultron baixa sozinho (≈85 MB) o programa Piper (Windows x64; nos outros sistemas, `pip install piper-tts`) e a voz `pt_BR-faber-medium` (revisão `v1.0.0` do `rhasspy/piper-voices`, conferida pelo SHA-256), e passa a falar com ela na hora, sem reabrir. Cada frase é sintetizada por um processo que termina logo depois (medido no Windows: ≈0,5 s por frase e pico de ≈140 MB de RAM, liberada em seguida). Se o Piper falhar, a fala sai pela voz do sistema. A escolha fica em `voice.engine` (`system` ou `piper`; `ULTRON_TTS_ENGINE`) e a voz em `voice.piper_voice` (`ULTRON_PIPER_VOICE`); um `tts_command` explícito vence os dois. Sem voz de saída no Core, a interface usa a voz do navegador. Pedidos de aprovação nunca são respondidos por voz: o Ultron avisa e espera o clique. Para falar com a voz clonada do Voice Studio, deixe o Voice Studio aberto e defina `ULTRON_TTS_CMD='["python","<repo>/resources/voice/ultron-speak.py","{text}"]'`; `ULTRON_VOICE_PROFILE` escolhe o perfil (padrão `ultron`) e `ULTRON_VOICE_URL` o endereço (padrão `http://127.0.0.1:3900`). Com o Voice Studio fechado, o script cai na voz do sistema. Num `ULTRON_TTS_CMD` próprio, a frase vem em `{text}` e também na variável `ULTRON_TTS_TEXT` |
| Operar janelas | Linux/X11: `wmctrl`, `xdotool` e acessibilidade (`python3-pyatspi`; `ULTRON_ATSPI_PYTHON` se o Python padrão não tiver); Windows: nativo em Rust pelo crate `ultron-win` (user32, UI Automation, Shell), sem processos auxiliares — todas as janelas, inclusive diálogos; foco; mover e redimensionar janela (`move_window`, foca antes e nunca age sobre o Ultron); fechar janela (`close_window`, como o X da barra de título, sem aprovação e nunca as do próprio Ultron); clique por nome ou por `x,y`; digitação Unicode; teclas e atalhos (`press_keys`: `enter`, `ctrl+s`, `alt+tab`, `win+r`, `alt+f4`, volume e mídia); abre executáveis, programas registrados, atalhos e apps do menu Iniciar/Store; avisa quando a janela é de um programa como administrador, que o Windows não deixa controlar; macOS: System Events. Abrir um programa pelo nome ou um endereço `http(s)://` (`open_app`) não pede aprovação; com argumentos (`launch_app`), caminho ou script, pede. Clicar, digitar e teclar num programa comum não pedem aprovação (ficam na linha do tempo e na auditoria, com o programa e a janela); pedem em terminal, caixa Executar, programa como administrador, apps sensíveis (gerenciadores de senha, login; lista em `desktop.sensitive_apps`), teclas destrutivas (`alt+f4`, `delete`, `win+r`) e quando a janela não é identificada. As mesmas ferramentas (`list_windows`, `focus_window`, `move_window`, `close_window`, `open_app`, `launch_app`, `type_text`, `click_element`, `press_keys`, `screenshot`, `list_processes`) chegam ao Claude Code, ao Antigravity e ao Kiro pelo MCP do Ultron, decididas pelo próprio Ultron |
| Visão de tela | Ferramenta `screenshot` do motor Nativo (L1: o perfil Observador nega): captura a tela inteira ou só uma janela e manda a imagem ao modelo, reduzida para até 1568 px no lado maior e cerca de 1,15 megapixel (PNG). Windows: nativo (GDI, `PrintWindow`), pega a janela mesmo coberta por outras; Linux/X11: `import` (ImageMagick), `maim`, `scrot` ou `gnome-screenshot`; Wayland: `grim`, `gnome-screenshot` ou `spectacle`, só a tela inteira; macOS: `screencapture`, só a tela inteira. Depois de capturar uma janela, `click_element` aceita `"x,y"` nas coordenadas da imagem e o Ultron converte para a janela real. A imagem vale só para a rodada em que foi tirada: o histórico salvo guarda um aviso, não a imagem |
| Controles do sistema | `clipboard_read`/`clipboard_write` (área de transferência, L1), `set_volume` (nível e mudo; Windows nativo pelo Core Audio, Linux `wpctl`/`pactl`, macOS `osascript`), `set_brightness` (Windows pelo WMI, em telas de notebook; Linux `brightnessctl`), `lock_screen` (Win+L), `open_folder` (Explorer, com o arquivo selecionado), `trash_file` (Lixeira, L2) e `power` (desligar, reiniciar, suspender: sempre aprovação, em qualquer perfil). `undo_last_change` desfaz as últimas 20 alterações de arquivo do Ultron (volta o conteúdo, ou apaga o que ele criou) |
| Agenda | Lembretes e tarefas agendadas, pela conversa ("me lembra às 15h de ligar para o banco", "todo dia às 8h resuma meus e-mails") ou pelas Configurações. Ferramentas `schedule_reminder` (L1), `schedule_task` (L2: agendar pede aprovação), `list_schedule` e `cancel_schedule`, para todos os cérebros; o Nativo sempre sabe a hora. Na hora, o lembrete vira notificação do sistema (mesmo com o Ultron na bandeja), aviso na tela e, com a voz ligada, fala; a tarefa roda numa conversa nova (pelo Nativo, ou pelo primeiro agente disponível) com a mesma política e as mesmas aprovações, e no fim avisa o resultado. Repete uma vez, de hora em hora, todo dia, em dias úteis ou toda semana. Fica em `agenda.json` nos dados do app; o que venceu com o app fechado dispara uma vez ao abrir |
| Procedimentos | O Ultron aprende fazendo: *Gravar procedimento* nas Configurações (ou "grave como você faz isso" na conversa, ferramenta `start_recording`), peça o que ele deve fazer e, no fim, *Parar e salvar* com um nome (`stop_recording`). Cada ação que deu certo, de qualquer cérebro (abrir programa, clicar, digitar, escrever arquivo, MCPs externos), vira um passo; consultas (ler, listar, olhar a tela) não entram. Fica em `procedures/` nos dados do app e numa nota legível em `Ultron/Procedimentos/` no vault, com segredos mascarados. *Repetir* (ou "repita o procedimento X", `run_procedure`) entrega os passos ao cérebro, que os executa em ordem pelas ferramentas de sempre, com a mesma política e as mesmas aprovações, e para se algo sair diferente do gravado |
| Programas sem integração | CLIs do [CLI-Anything](https://github.com/HKUDS/CLI-Anything) (`cli-anything-<programa>`) no PATH viram ferramentas do motor Nativo; `ULTRON_CLI_ANYTHING=off` desliga. Rodar comando sempre pede aprovação |

### No dia a dia (app desktop)

- **Aprovar por um tempo**: no modal, *Aprovar por 15 min* libera a mesma
  ferramenta naquela conversa por 15 minutos (as chamadas seguintes passam
  sem perguntar e aparecem como "pelo prazo"). Tecla destrutiva vale só
  para a mesma janela, e `launch_app` só para o mesmo programa. Digitar em
  terminal, administrador ou app sensível, abrir shell ou interpretador,
  rodar CLI, desligar o computador, o terminal do Claude Code e as
  ferramentas dos MCPs externos sempre perguntam, uma por uma. A aba *Hoje* mostra o que está liberado e
  revoga tudo com um clique.
- **Hoje**: a aba *Hoje* conta o que o Ultron fez no dia, em português e na
  ordem: conversas, cada ação (que arquivo editou, que programa abriu),
  aprovações e negativas, lembretes e tarefas da agenda e resumos guardados
  na memória. *Dia anterior* volta no tempo.
- **Bandeja**: fechar a janela só esconde o Ultron na bandeja; o menu do
  ícone abre, conversa no modo flutuante, liga *Iniciar com o sistema* e
  sai. Abrir o app de novo só traz a janela que já existe.
- **Atalho global**: `Win+Alt+U` (troque em `"hotkey"` no `config.json` ou
  `ULTRON_HOTKEY`; vazio desliga) abre o Ultron no modo flutuante, uma
  janela pequena por cima de tudo no canto da tela, e já começa a ouvir.
  Apertar de novo com ele em foco esconde.
- **Iniciar com o sistema**: nas Configurações ou no menu da bandeja; sobe
  escondido na bandeja.
- **Instalador**: `bun --cwd apps/desktop run installer:windows` gera o
  instalador `.exe` (NSIS, sem precisar de administrador) e o `.msi`, com o
  `ultron-hook.exe` e o script de voz junto; no Linux,
  `bun --cwd apps/desktop run installer` (`.deb`, `.rpm`, AppImage).
  Ficam em `apps/desktop/src-tauri/target/release/bundle/`.

Para conferir com um modelo de verdade (fora da suíte normal):

```bash
ANTHROPIC_API_KEY=... cargo test -p ultron-app --test live native -- --ignored --nocapture
cargo build -p ultron-security --bin ultron-hook
cargo test -p ultron-app --test live claude -- --ignored --nocapture   # CLI `claude` logado
```

A chave de API nunca vai para o `config.json`: ele guarda só o nome da
variável (`api_key_env`). O que estiver faltando aparece nas Configurações,
com o motivo, em vez de derrubar o app.

## Agentes externos são provedores do Ultron

O Ultron é o agente; Claude Code, Antigravity e Kiro são o cérebro e uma
fonte de capacidades. Eles pensam e respondem, e **toda ação passa pelo
Ultron**: as ferramentas do Ultron chegam por MCP, e as capacidades próprias
de cada agente (terminal, leitura e edição de arquivos, web, skills, os MCPs
que o usuário configurou nele) continuam ligadas, como o Claude Code usa o
claude-in-chrome, mas cada uso é decidido pela política e pelo modal do
Ultron.

O que cada um recebe, pelo servidor MCP do Ultron: memória (`vault_search`,
`vault_read`, `remember`), agenda (`schedule_reminder`, `schedule_task`,
`list_schedule`, `cancel_schedule`), procedimentos (`start_recording`,
`stop_recording`, `list_procedures`, `run_procedure`), operador do sistema (`list_windows`, `focus_window`,
`launch_app`, `type_text`, `click_element`, `press_keys`, `screenshot`,
`list_processes`), CLIs do CLI-Anything (`cli_list`, `cli_help`,
`cli_run`), arquivos nas pastas liberadas (`read_file`, `list_dir`,
`search_files`, `write_file`) e o contexto do projeto. Recebe também a
identidade do Ultron: usar o MCP do Ultron para a máquina e o desktop, as
capacidades próprias quando forem o melhor caminho, aceitar quando o usuário
negar, e responder em português, curto, porque a resposta pode ser falada.

Quem decide cada chamada a uma ferramenta do Ultron é o Ultron, dentro do
servidor: a política do motor Nativo (perfil de autonomia, níveis L0–L3,
pastas protegidas), a auditoria e o modal de aprovação, ligados à conversa
em andamento. Uma chamada fora de um turno do Ultron é recusada. Cada agente
tem o próprio servidor (porta e token em loopback), então a auditoria mostra
quem pediu.

Capacidades próprias, pela mesma política (o perfil vale para todas: no
Observador só a leitura passa; no sandbox autônomo o terminal roda sem
perguntar, mas efeito externo sempre pede aprovação):

| Nível | Claude Code | ACP (Antigravity, Kiro) |
| ----- | ----------- | ----------------------- |
| L0, livre | `Read`, `Glob`, `Grep`, `LS`, `NotebookRead`, `TodoWrite`, `BashOutput`, `ExitPlanMode` | `read`, `search`, `think` |
| L1, auditado | `Skill`, `Task`, `WebFetch`, `WebSearch`, `KillShell`, `SlashCommand` | `fetch`, `switch_mode` |
| L2, modal | `Bash`, `Edit`, `MultiEdit`, `Write`, `NotebookEdit` | `edit`, `delete`, `move`, `execute`, `other` |
| L2 + efeito externo | outros MCPs do usuário (`mcp__*`: claude-in-chrome, GitHub, Gmail...) | — |

Uma ferramenta sem regra continua negada. A política aceita curinga de
prefixo (`mcp__*`); o nome exato vence o curinga, e não existe curinga
total.

| Agente | Como vira provedor |
| ------ | ------------------ |
| Claude Code | `--mcp-config` soma o MCP do Ultron aos MCPs do próprio usuário; `--append-system-prompt` dá a identidade. O `ultron-hook` (`PreToolUse`, em toda ferramenta) aplica a tabela acima e abre o modal do Ultron; `mcp__ultron__*` passa direto para o gateway, que decide lá dentro, sem perguntar duas vezes |
| Antigravity, Kiro (ACP v1) | `mcpServers` no `session/new`: por HTTP se o agente anuncia `mcpCapabilities.http`, senão por stdio com `ultron-hook mcp-proxy` como ponte. A identidade vai antes da primeira mensagem de cada sessão. Pedidos de permissão para ferramentas próprias seguem a tabela acima, com o modal do Ultron. Pedidos para ferramentas do MCP do Ultron (título `mcp__ultron__…`, `ultron/…` ou `… (ultron MCP Server)`) passam para o Ultron decidir, sem perguntar duas vezes; terminal e edição nunca pulam o modal, mesmo citando o Ultron |

O Ultron responde sempre "permitir uma vez", nunca "permitir sempre". Se um
agente executa ferramentas próprias sem pedir permissão, por configuração
dele, isso foge do Ultron: deixe as permissões do `agy` no modo que pergunta.

A ponte stdio é do `ultron-hook` (contrato 3): depois de atualizar,
recompile com `cargo build -p ultron-security --bin ultron-hook`.

## Conexões MCP do próprio Ultron

Servidores MCP (Gmail, GitHub, Spotify, Notion...) ligados uma vez no
Ultron valem para **todos os cérebros**: o motor Nativo chama direto e o
Claude Code, o Antigravity e o Kiro recebem pelo MCP do Ultron. Adicione
nas Configurações (*Conexões (MCP)*) ou no `config.json`:

```json
"mcp_servers": [
  { "name": "github", "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"],
    "env": { "GITHUB_PERSONAL_ACCESS_TOKEN": "${GITHUB_TOKEN}" } },
  { "name": "spotify", "url": "https://exemplo.com/mcp",
    "headers": { "Authorization": "Bearer ${SPOTIFY_MCP_TOKEN}" },
    "allow": ["search"] }
]
```

- Por `command` (programa local por stdio; `npx` do npm funciona no
  Windows) ou por `url` (HTTP, só `https`, ou `http` em 127.0.0.1).
  Servidores que pedem login por OAuth ainda não são suportados: use um
  token em `headers`.
- `${VARIAVEL}` em `env` e `headers` vem do ambiente, para o token não
  ficar no arquivo.
- As ferramentas viram `ext_<servidor>_<ferramenta>`. Toda ferramenta
  externa pede aprovação em qualquer perfil (efeito externo); só as listadas
  em `allow` rodam sem perguntar (auditadas). A descrição vinda do servidor
  é tratada como dado não confiável e nunca muda a política.
- Conexões novas entram ao reiniciar o Ultron; um servidor que falha
  aparece nas Configurações com o motivo, sem derrubar o resto.

## Programas sem integração (CLI-Anything)

O [CLI-Anything](https://github.com/HKUDS/CLI-Anything) (Apache-2.0) faz o
Claude Code escrever uma linha de comando para um programa que não tem MCP
nem API (GIMP, Blender, Inkscape, LibreOffice, Draw.io, Godot...). O Ultron
usa esses CLIs depois de instalados:

```bash
# No Claude Code (uma vez):
/plugin marketplace add HKUDS/CLI-Anything
/plugin install cli-anything
/cli-anything ./gimp              # gera gimp/agent-harness

# Instala o CLI gerado (Python 3.10+) e confere:
cd gimp/agent-harness && pip install -e .
cli-anything-gimp --help
```

Ao abrir, o Ultron procura `cli-anything-*` no PATH e mostra os programas
encontrados nas Configurações. O motor Nativo ganha três ferramentas:

| Ferramenta | Risco | O que faz |
| ---------- | ----- | --------- |
| `cli_list` | L0 | Lista os programas disponíveis |
| `cli_help` | L1 | Ajuda do CLI ou de um subcomando (`--help`) |
| `cli_run` | L2 + efeito externo | Roda um comando com `--json`, **sem shell**, na pasta de trabalho; tempo limite de 5 min (o grupo de processos inteiro é encerrado) e saída truncada em 64 KB |

`cli_run` pede aprovação em todos os perfis, inclusive no sandbox autônomo:
o comando mexe de verdade no programa e nos arquivos. Teste primeiro numa
cópia. No modo Claude Code, o próprio Claude chama `cli-anything-*` pelo
Bash, e o `ultron-hook` aplica a política a esse comando como a qualquer outro.

Detalhes em [docs/cli-anything.md](docs/cli-anything.md).

## Comandos

```powershell
cargo test --workspace              # suíte padrão Rust: determinística e offline
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check

bun --cwd apps/desktop run test    # suíte da interface 3D (bun:test + jsdom)
bun --cwd apps/desktop run build   # build de produção (tsc + Vite)
bun --cwd apps/desktop run dev     # iniciar a interface futurista em http://localhost:1420
```

Os testes de contrato do Claude Code usam o binário `fake-claude` (crate
`ultron-testkit`), construído pelo próprio teste quando necessário. Para rodar
só esse contrato:

```powershell
cargo test -p ultron-providers --test claude_code
cargo test -p ultron-core --test claude_code
```

## MCP Server

O binário fala JSON-RPC 2.0 sobre stdio e expõe apenas as ferramentas
liberadas em `--allow`; sem a opção, nenhuma ferramenta é exposta.

```powershell
cargo run -p ultron-mcp -- --db .\ultron.sqlite --project amotif `
  --allow project_context,agent_session_status
```

Ferramentas desta entrega:

| Ferramenta | Retorno |
| ---------- | ------- |
| `project_context` | Sessões do Ultron, da mais recente para a mais antiga (até 50) |
| `agent_session_status` | Estado da sessão, quantidade de mensagens e sessões de agentes vinculadas |

O escopo por projeto limita **quais ferramentas** o agente vê e chama. O
isolamento das linhas por projeto (sessões de um projeto não aparecerem em
outro) depende de um campo de projeto nas sessões e entra junto com o Memory
Engine. Transporte em loopback com token e conformidade completa com a
especificação ficam para a Fase 5 (TDD.md).


