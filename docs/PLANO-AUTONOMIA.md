# Plano: Ultron mais autônomo e sem erros bobos de clique

Status: **Fase 1 implementada e testada por código; falta o teste manual no Windows.** Fases 2,
3 e 4 ainda não começaram. Diagnóstico original feito por leitura do código. Números de linha
podem ter mudado; use o símbolo.

Ordem combinada: Fase 1 → Fase 3 (parada de emergência primeiro) → Fase 2 → Fase 4, com
checkpoint (testes automáticos e teste manual) ao fim de cada fase.

## Andamento

### Fase 1 (feita)

- Itens 1, 2, 4 e 5 implementados como descrito abaixo, com estes ajustes:
  - **Item 1, `press_keys` sem `window`:** em vez de tornar `window` obrigatório (o que
    quebraria teclas de mídia e volume, que não têm janela), a chamada sem `window` é recusada
    quando a janela da frente é do Ultron.
  - **Item 2:** o clique também é aceito quando o ponto cai noutra janela do **mesmo
    processo** do alvo (menu aberto, lista suspensa, diálogo), porque essas são janelas de
    nível superior separadas e ficariam bloqueadas pela regra literal.
  - **Item 3 (opção "a"):** feito em `ultron-win` (`OwnTopmostLowered` em `sys.rs`), sem
    mexer em `main.rs`. Só durante o clique, as janelas do Ultron que estão "sempre no topo"
    descem para o fundo (`HWND_BOTTOM`, assíncrono) e voltam ao topo sem roubar o foco. Com o
    Ultron em modo normal (não flutuante) nada muda na posição dele.
  - **Item 4:** além do parcial único, título **igual** repetido também é ambíguo. Nova
    variante `DesktopError::AmbiguousTarget`.
  - **Item 5:** `NativeConfig::repeatable_tools`, preenchido com `tools::REPEATABLE_TOOLS`
    (`screenshot`, `list_windows`, `list_processes`). `list_elements` entra quando existir.
- Testes novos: `janela_do_proprio_processo_e_recusada_sem_agir`
  (`crates/ultron-win/tests/windows.rs`, janela invisível só de mensagens),
  `ambiguous_window_titles_list_the_candidates` (`native_os.rs`) e o caso de ferramenta
  repetível em `cycle`/`max_iterations` (`crates/ultron-core/tests/native.rs`).
- Falhas que **já existiam** antes desta fase (conferidas no commit `fb7142e` limpo) e
  continuam: `scope::tests::pessoal_e_extras_liberados_segredos_e_dados_protegidos`, 3 testes
  de `crates/ultron-app/tests/app.rs`, 2 de `tests/system.rs` (caminhos com `\\?\` neste
  Windows) e `tests/acp_agents.rs`, que falha ou trava conforme a rodada.

### Teste manual pendente da Fase 1

1. Ultron no modo flutuante por cima do Bloco de Notas: pedir um clique por coordenada no
   Bloco de Notas na área coberta. O clique deve cair no Bloco de Notas, e o Ultron deve
   voltar ao topo.
2. Pedir "digite oi no Ultron" ou "clique em Enviar no Ultron": deve recusar.
3. Duas janelas do Bloco de Notas abertas: "digite oi no Bloco de Notas" deve devolver as duas
   candidatas, e o modelo deve repetir pelo id.
4. Pedir duas capturas de tela no mesmo turno: o turno não deve abortar.

## Objetivo

Ultron operar o PC como um Jarvis: pedir pouca permissão e não errar coisas bobas, como clicar
na própria janela.

## Decisões do usuário

- **Aprovações:** liberar por perigo do conteúdo. Livre em apps comuns; pede só em terminal,
  caixa Executar, janela elevada, gerenciador de senhas ou tecla destrutiva.
- **Visão:** árvore de elementos (UI Automation) primeiro; screenshot como reserva.

## Diagnóstico

### Por que ele erra

1. `click_screen` (`crates/ultron-win/src/sys.rs`) foca a janela-alvo e clica na coordenada,
   mas **nunca confere** se o ponto cai naquela janela (`WindowFromPoint`) nem se está dentro
   do retângulo dela. O Ultron pode ficar sempre no topo (`set_always_on_top` em
   `apps/desktop/src-tauri/src/main.rs`); ele ou qualquer overlay engole o clique.
2. A recusa de janelas do próprio Ultron existe só em `place` e `close`. `click_point`,
   `type_text`, `press_keys`, `click_element` e `focus` não recusam.
3. `find_window` (`crates/ultron-desktop/src/native_os.rs`) devolve o **primeiro** casamento
   parcial de título, sem avisar de ambiguidade. Um título como "Ultron" pode resolver para a
   própria janela.
4. `press_keys` sem `window` manda a tecla para quem estiver em primeiro plano, que pode ser
   o Ultron.
5. O modelo só "vê" por screenshot reduzido (1568 px, monitores colados) e chuta nome ou
   pixel. Não existe ferramenta que liste os elementos da janela. Faltam scroll, duplo clique,
   botão direito, arrastar e verificação do resultado.
6. `NativeEngine` aborta o turno em chamada idêntica repetida (`CycleDetected`), inclusive
   duas `screenshot` ou `list_windows` legítimas (ver `09-ESTADO-REAL.md` §4).

### Por que pede tanta permissão

`type_text` e `press_keys` são L2+ext (`default_tool_rules` em `crates/ultron-app/src/tools.rs`):
aprovação a cada chamada, em qualquer perfil, e fora da aprovação por prazo. `launch_app` é L2.

## Plano, em ordem

### Fase 1: parar os erros bobos (baixo risco)

1. `ensure_not_self(h)` em `ultron-win/src/sys.rs`, reaproveitando a checagem
   `window_pid(h) == GetCurrentProcessId()` de `place` e `close`. Chamar em `click_point`,
   `type_text`, `press_keys`, `click_element` e `focus`. Exigir `window` em `press_keys`.
2. Em `click_screen`, depois de `bring_to_front`, checar que o ponto está em
   `GetWindowRect(h)` e que `GetAncestor(WindowFromPoint(p), GA_ROOT) == h`. Se outra janela
   cobre o ponto, tentar focar uma vez mais; persistindo, devolver `Blocked` com o título de
   quem cobre e **não enviar o clique**.
3. Tirar do topo ou esconder a janela do Ultron enquanto ele age em outra, e restaurar depois
   (comando de `main.rs`).
4. `find_window` estrito: id, título exato, parcial **único**. Vários parciais: erro listando
   os candidatos. Excluir janelas do Ultron da busca para ações de entrada.
5. `CycleDetected` (`ultron-core/src/native.rs`) não conta ferramentas de leitura
   (`screenshot`, `list_windows`, `list_elements`).

### Fase 2: ver a tela direito

6. Nova ferramenta `list_elements`: nome, tipo, habilitado e retângulo dos elementos visíveis
   da janela via UI Automation (limite ~150). Reaproveitar `find_element`/`best_match` e o
   padrão de thread COM de `click_element`. Registrar em `tools.rs` e no gateway MCP.
7. `click_element` com `button` (esquerdo/direito), `double` e `index` para nomes repetidos.
8. Novas ações em `ultron-win`: `scroll`, `drag`, `wait_for` (poll de UI Automation).
9. As ações devolvem o estado resultante (título em primeiro plano e diferença curta de
   elementos), para confirmar sem screenshot.
10. Screenshot por monitor (`monitor`) e opção de numerar os elementos na imagem.
11. Instrução ao modelo: `list_windows` → `focus_window` → `list_elements` → `click_element`
    por nome → verificar. Coordenada só se o elemento não existir na árvore.

### Fase 3: menos permissões

15. **Primeiro:** parada de emergência (atalho global e botão no HUD) que cancela o turno e
    libera mouse e teclado. É pré-requisito do item 12.
12. `type_text` e `press_keys` passam para **L1**, com classificador determinístico que eleva
    para L2+ext quando:
    - a janela é de terminal/shell (`cmd`, `powershell`, `pwsh`, `WindowsTerminal`, `bash`),
      caixa Executar, ou processo elevado;
    - é gerenciador de senhas ou tela de login (lista configurável);
    - a tecla é destrutiva (`alt+f4`, `win+r`, `ctrl+shift+delete`, `delete`).

    Fail-closed: se não identificar o processo da janela, pede aprovação. Lista em
    `config.json` (`desktop.sensitive_apps`), documentada em `08-CONFIGURACAO.md`.
13. `launch_app` com argumentos aceita "Aprovar por 15 min" (`grantable_tools` em `app.rs`).
14. Aprovação por prazo cobre `type_text` e `press_keys` na mesma janela quando o
    classificador não elevou (nunca para terminal).
16. Auditoria registra processo e título do alvo de cada entrada simulada.

### Fase 4: higiene

17. Corrigir as descrições "Pede aprovação" de `write_file`, `trash_file` e
    `undo_last_change`, e o README (porta 1430, estado atual).
18. Chamar `ultron_core::logging::init` no app para diagnosticar falhas de clique.

## Arquivos críticos

- `crates/ultron-win/src/sys.rs`, `lib.rs`, `stub.rs`
- `crates/ultron-desktop/src/native_os.rs`, `os.rs`
- `crates/ultron-app/src/tools.rs`, `app.rs`
- `crates/ultron-security/src/engine.rs` (se o classificador elevar risco por requisição)
- `crates/ultron-core/src/native.rs`
- `apps/desktop/src-tauri/src/main.rs`

## Verificação

- `cargo test --workspace`, com testes novos: guarda de janela própria, `find_window`
  ambíguo, classificador (terminal eleva, Bloco de Notas não), `CycleDetected` ignorando
  leitura, `autonomy_table` atualizada.
- Manual no Windows:
  1. Ultron sobreposto ao Bloco de Notas: clique por nome no Bloco de Notas não atinge o Ultron.
  2. `type_text` no Bloco de Notas sem modal.
  3. `type_text` no PowerShell abre modal.
  4. `list_elements` na Calculadora e clique por nome.
  5. Título ambíguo devolve a lista de candidatos.
- Depois de editar: `codegraph sync -q`; atualizar `04`, `06` e `09` (agente `docs-sync`).

## Riscos e ressalvas

- Mais autonomia aumenta o dano possível de um erro; por isso o classificador falha fechado e
  a parada de emergência vem antes.
- Apps que bloqueiam UI Automation (jogos, alguns Electron) continuam dependendo de
  screenshot. OCR fica fora desta rodada.
- Janelas elevadas continuam inacessíveis (UIPI) a menos que o Ultron rode como administrador.
