# 04. Ferramentas

Todas as ferramentas do Ultron vivem em `crates/ultron-app/src/tools.rs` (`AppTools`) e
são oferecidas igualmente a **todos os cérebros**: ao Nativo direto (`ToolRuntime`) e aos
agentes externos pelo MCP do Ultron (`gateway.rs`). Regras de risco:
`default_tool_rules()` (38 regras, uma por ferramenta nativa). Os nomes seguem `[a-z_]`.

Quais ferramentas existem num dado momento depende do que foi ligado
(`tool_definitions`): vault só com memória; janelas, teclado e tela só com o operador de
sistema; agenda, procedimentos e `remember` só se os respectivos módulos subiram;
`cli_*` só se há CLIs do CLI-Anything no PATH; `ext_*` só com MCPs externos conectados.

## 1. Catálogo das ferramentas do Ultron

Legenda de risco: `L0`, `L1`, `L2`; `ext` = `external_effect` (sempre exige aprovação,
em qualquer perfil, exceto Observer que nega).

### Arquivos (respeitam o escopo de `03-SEGURANCA.md` §4)

| Ferramenta | Risco | Parâmetros | Comportamento e limites |
| ---------- | ----- | ---------- | ----------------------- |
| `read_file` | L0 | `path` | Lê texto; até 64 KiB (`MAX_READ_BYTES`) |
| `list_dir` | L0 | `path?` | Lista a pasta (padrão: a raiz); até 500 entradas |
| `search_files` | L0 | `query`, `path?` | Busca texto, devolve `arquivo:linha`; ignora arquivos > 1 MiB; até 50 resultados; pula `.git`, `target`, `node_modules`, `dist`, `.venv`, `__pycache__` |
| `write_file` | **L1** | `path`, `content` | Cria/substitui; guarda cópia para `undo_last_change` |
| `trash_file` | L1 | `path` | Manda para a Lixeira (`trash::delete`), restaurável |
| `undo_last_change` | L1 | — | Desfaz a última alteração de arquivo do Ultron (pilha) |
| `open_folder` | L1 | `path?` | Abre no Explorer (arquivo: abre a pasta com ele selecionado) |
| `find_bookmark` | L1 | `query`, `limit?` (1 a 25, padrão 10) | Procura nos favoritos dos navegadores (Chrome, Edge, Brave, Opera, Vivaldi, Arc) pelo nome, pasta ou link, sem diferenciar acentos; devolve título e URL. Lê só os arquivos `Bookmarks` (`crates/ultron-app/src/bookmarks.rs`): senhas, cookies e chaves do perfil continuam protegidos |

`undo_last_change`: no máximo **20** alterações (`MAX_UNDO`), arquivos até **8 MiB**
(`MAX_UNDO_BYTES`; maiores não guardam cópia e não dá para desfazer), só em memória
(some ao fechar o app). Se o arquivo não existia, desfazer o remove.

### Memória

| Ferramenta | Risco | Parâmetros | Comportamento |
| ---------- | ----- | ---------- | ------------- |
| `vault_search` | L0 | `query`, `limit?` (1 a 25, padrão 8) | FTS5; devolve título, caminho e trecho com `[destaque]` |
| `vault_read` | L0 | `note`, `heading?` | Lê a nota (caminho, título, alias ou nome do arquivo) ou só uma seção; até 64 KiB |
| `remember` | L1 | `fact` | Grava um fato em `Ultron/Memoria/fatos.md` (máx. 500 caracteres por fato) |

### Janelas, teclado e tela (operador de sistema)

| Ferramenta | Risco | Parâmetros | Comportamento |
| ---------- | ----- | ---------- | ------------- |
| `list_processes` | L0 | — | Até 300 processos (`pid nome`) |
| `list_windows` | L0 | — | `id título` das janelas visíveis |
| `focus_window` | L1 | `title` (id ou parte do título) | Traz para a frente; **nunca foca o Ultron** |
| `move_window` | L1 | `title`, `x?`, `y?`, `width?`, `height?`, `state?` (`maximize`/`minimize`/`restore`) | Foca e posiciona; **nunca age no Ultron** |
| `close_window` | L1 | `title` | Como o X da barra de título (`WM_CLOSE`); o programa pode perguntar se salva; **nunca fecha o Ultron** |
| `open_app` | L1 | `app` | Só nome (executável no PATH ou app do menu Iniciar) ou `http(s)://`; caminhos, `.bat`, `.ps1`, `.msi`, `.url` etc. são recusados |
| `launch_app` | **L2** | `app`, `args?` | Com argumentos, caminho ou atalho; sem shell; pede aprovação. Aceita "Aprovar por 15 min" para o **mesmo programa**, nunca para shells e interpretadores (`cmd`, `powershell`, `python`, `wscript`, `mshta`…) |
| `click_element` | L1 | `window`, `element` (nome visível ou `"x,y"`) | Clique por nome (UI Automation) ou coordenada; após `screenshot` da janela, `x,y` são da imagem e o Ultron converte. Se outra janela cobre o ponto, não clica e diz quem cobre; **nunca clica no Ultron** |
| `type_text` | L1* | `window`, `text` | Digita como teclado Unicode; **nunca digita no Ultron** |
| `press_keys` | L1* | `keys`, `window?` | `enter`, `ctrl+s`, `alt+tab`, `win+r`, vários separados por espaço (até 32); sem `window`, recusa se a janela da frente for o Ultron |
| `screenshot` | L1 | `window?` | PNG reduzido para até 1568 px no maior lado e ~1,15 megapixel; a imagem vale só para a rodada |

\* L1 em programa comum; o classificador de entradas eleva para aprovação em terminal, caixa
Executar, programa como administrador, app sensível, tecla destrutiva ou janela não
identificada (`03-SEGURANCA.md`, seção 3.1). Na hora de agir, se a janela mudou desde a
checagem, nada é digitado.

**Como o `window`/`title` é resolvido** (`find_window` em `crates/ultron-desktop/src/native_os.rs`):
id exato; senão título igual (com ou sem o ` [programa]` do fim); senão título que contém o
texto. Se mais de uma janela empata no melhor critério, a ferramenta falha com
`AmbiguousTarget` e lista até 8 candidatas com id, para o modelo repetir pelo id. Nas ações
de entrada (`focus_window`, `click_element`, `type_text`, `press_keys`), as janelas do próprio
processo do Ultron ficam fora da busca (`NativeOsOperator::input_window`).

### Sistema

| Ferramenta | Risco | Parâmetros | Comportamento |
| ---------- | ----- | ---------- | ------------- |
| `clipboard_read` | L1 | — | Texto copiado pelo usuário (pode conter senha, por isso L1) |
| `clipboard_write` | L1 | `text` | Substitui a área de transferência |
| `set_volume` | L1 | `level?` 0-100, `muted?` | Windows: Core Audio; Linux: `wpctl`/`pactl`; macOS: `osascript` |
| `set_brightness` | L1 | `level` 0-100 | Windows: WMI (só telas de notebook); Linux: `brightnessctl` |
| `lock_screen` | L1 | — | Windows `LockWorkStation`; macOS `pmset`; Linux `loginctl`/`xdg-screensaver` |
| `power` | **L2+ext** | `action` (`shutdown`/`restart`/`sleep`) | Sempre aprovação, até no sandbox autônomo |

### Agenda e procedimentos

| Ferramenta | Risco | Parâmetros | Comportamento |
| ---------- | ----- | ---------- | ------------- |
| `schedule_reminder` | L1 | `text`, `in_minutes?` ou `at?`, `repeat?` | Avisa na hora (notificação + fala) |
| `schedule_task` | **L2** | `prompt`, `in_minutes?` ou `at?`, `repeat?` | Roda o pedido numa conversa nova na hora |
| `list_schedule` | L0 | — | Hora atual e itens, com id de 8 caracteres |
| `cancel_schedule` | L1 | `id` | Cancela pelo id |
| `start_recording` / `stop_recording` | L1 | —; `name` | Grava e salva procedimento |
| `list_procedures` | L0 | — | Procedimentos e estado da gravação |
| `run_procedure` | L1 | `name` | Devolve os passos para o modelo executar (cada passo passa pela política) |

`repeat`: `never`, `hourly`, `daily`, `weekdays`, `weekly`. `at`: `AAAA-MM-DD HH:MM` ou
`HH:MM` (hoje, ou amanhã se já passou).

### CLI-Anything (só com `cli-anything-*` no PATH; ver `docs/cli-anything.md`)

| Ferramenta | Risco | Parâmetros | Comportamento |
| ---------- | ----- | ---------- | ------------- |
| `cli_list` | L0 | — | Lista os programas |
| `cli_help` | L1 | `program`, `command?` | `--help` (timeout 20 s) |
| `cli_run` | **L2+ext** | `program`, `args`, `json?` | Sem shell, na pasta do projeto; timeout 300 s; saída até 64 KiB; mata a árvore de processos; **sempre aprovação**, também no sandbox |

### MCPs externos

`ext_<servidor>_<ferramenta>`: **L2+ext**, ou L1 se estiver em `allow` do servidor.

## 2. Observações que valem para o catálogo

- **Descrições divergem das regras**: o texto enviado ao modelo para `write_file`,
  `trash_file` e `undo_last_change` diz "Pede aprovação", mas as três são **L1** (sem
  modal; ficam na auditoria). A regra é o que vale (teste
  `native_turn_writes_the_file_without_asking_and_audits_it`). O perfil Observer nega as três.
- **Chamada fora do escopo**: caminho bloqueado ou fora das pastas liberadas vira um erro
  devolvido ao modelo, sem executar.
- **Gravação de procedimentos**: toda ferramenta que **não** está em `NOT_STEPS`
  (`procedures.rs`) vira passo. Ficam de fora: leituras (`read_file`, `list_dir`,
  `search_files`, `vault_*`, `list_*`, `screenshot`, `clipboard_read`, `cli_list`,
  `cli_help`) e as de controle (`remember`, `undo_last_change`, gravação, `run_procedure`).
- **Observação de efeitos**: cada chamada bem-sucedida passa por `observe`
  (`tools.rs::call_text`), que alimenta a gravação de procedimentos.

## 3. Regras das capacidades próprias dos agentes

### Claude Code (`claude_tool_rules`, `app.rs`)

| Nível | Ferramentas |
| ----- | ----------- |
| L0 | `Read`, `Glob`, `Grep`, `LS`, `NotebookRead`, `TodoWrite`, `BashOutput`, `ExitPlanMode` |
| L1 | `Skill`, `Task`, `WebFetch`, `WebSearch`, `KillShell`, `KillBash`, `SlashCommand` |
| L2 | `Edit`, `MultiEdit`, `Write`, `NotebookEdit`, `Bash` |
| L2 + ext | `mcp__*` (MCPs do próprio usuário: GitHub, Gmail…) |
| L1 | Claude in Chrome livre: `tabs_context_mcp`, `tabs_create_mcp`, `tabs_close_mcp`, `navigate`, `read_page`, `get_page_text`, `find`, `computer`, `form_input`, `browser_batch`, `shortcuts_list`, `shortcuts_execute`, `read_console_messages`, `read_network_requests`, `list_connected_browsers`, `select_browser`, `switch_browser`, `resize_window`, `gif_creator` (prefixo `mcp__claude-in-chrome__`) |
| L1 | Claude in Chrome, também livres (controle completo do navegador): `javascript_tool`, `file_upload`, `upload_image` |
| L0 | `mcp__ultron__*` (o gateway do Ultron decide lá dentro; evita perguntar duas vezes) |

O nome exato vence o curinga; o prefixo mais longo vence entre curingas. Ferramenta sem
regra continua negada.

### ACP: Antigravity e Kiro (`acp_tool_rules`, `acp_policy.rs`)

As ferramentas do Ultron chegam pelo MCP e o gateway decide; o ACP não pergunta de novo. O Antigravity as envia como tipo `execute` com título `MCP Tool <nome>`: só vale se `<nome>` for exatamente uma ferramenta do Ultron (`is_ultron_mcp_title`); qualquer outro `execute` continua L2.

| Nível | Tipos (`acp_<kind>`) |
| ----- | -------------------- |
| L0 | `read`, `search`, `think` |
| L1 | `switch_mode`, `fetch` |
| L2 | `edit`, `delete`, `move`, `execute`, `other` |

### Browser local (`ultron-desktop/src/browser.rs`) — **não usado pelo app**

`browser_tool_rules`: `browser.read` L0; `browser.click`, `browser.fill` L1;
`browser.send`, `.publish`, `.purchase`, `.delete` L2+ext. Ver `09-ESTADO-REAL.md`.

### Catálogo `system_tool_rules` (`ultron-desktop/src/os.rs`) — **não usado pelo app**

`fs.read` L0, `fs.write` L2, `fs.delete` L2+ext, `proc.list` L0, `proc.kill` L3+ext,
`win.list` L0, `win.focus` L1, `app.launch` L2, com `validate_system_tool_call`. É um
contrato com nomes diferentes dos nomes reais das ferramentas do app.
