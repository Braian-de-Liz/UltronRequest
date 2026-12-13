# 05. Memória, agenda, procedimentos e linha do tempo

Código: `crates/ultron-memory` (índice e escrita do vault) e, em `crates/ultron-app/src`,
`memory.rs`, `recall.rs`, `agenda.rs`, `procedures.rs`, `timeline.rs`.

## 1. O vault

Uma pasta de arquivos `.md`. O Ultron **não depende do Obsidian instalado**: lê e indexa
os arquivos; o Obsidian é só a interface humana.

- **Qual pasta**: `ULTRON_VAULT` (ou `vault_root` no config) se definida; senão uma pasta
  própria `memoria/` dentro dos dados do app, criada automaticamente. O status mostra
  "memória própria do Ultron em … (N notas)" ou "N notas indexadas".
- **Abertura** (`memory.rs::open_vault`): abre `vault-index.db` e faz `rebuild()` completo
  dos arquivos, em `spawn_blocking`. Pasta inexistente ou erro vira status "indisponível"
  com o motivo; o app segue sem memória.
- **Escrita**: só em `Ultron/` e `Inbox/` (`VaultWriter`, pastas comparadas sem diferenciar
  maiúsculas). Escrever em qualquer outra pasta, fora do vault, com `..`, caminho absoluto,
  link simbólico para fora ou nome reservado do Windows, é recusado
  (`UserFolderWriteDenied`/`InvalidPath`). Não há sincronização bidirecional: cada pasta
  tem um dono.
- **Reindexação**: depois de cada escrita do app (`remember`, resumos, procedimentos) o
  app chama `VaultIndex::sync_file` para atualizar o índice. **Edições feitas por você
  (no Obsidian) com o app aberto não são vistas até o próximo início**: não existe
  *watcher* (`notify`) em nenhum `Cargo.toml`.

## 2. Índice (`ultron-memory/src/vault.rs`, `markdown.rs`)

Banco SQLite próprio (`vault-index.db`), separado do `ultron.db`:

| Tabela | Conteúdo |
| ------ | -------- |
| `notes` | `path` único, `title`, `project_id`, `note_type`, `content_hash`, `updated_at` |
| `note_headings` | `level`, `text`, `start_line`, `end_line` |
| `note_tags`, `note_aliases` | tags e aliases (com chave normalizada) |
| `note_links` | `raw_target`, `to_note_id` (nulo = link quebrado), `provenance` (`explicit`) |
| `notes_fts` | FTS5 (`title`, `aliases`, `headings`, `body`), tokenizer `unicode61 remove_diacritics 2` |
| `graph_nodes`, `graph_edges` | para o Graphify (ver `09-ESTADO-REAL.md`) |

- **Parser** (`parse_markdown`): frontmatter YAML **mínimo** (só `title`, `project`, `type`,
  `aliases`, `tags`, em lista `- x` ou `[a, b]`); título = frontmatter → primeiro `#` →
  nome do arquivo; headings `#` a `######` (ignora blocos de código); `end_line` de cada
  seção vai até o próximo heading de nível ≤; wikilinks `[[alvo|rótulo#seção]]` guardam só
  o alvo; hash do conteúdo (para `sync_file` pular o que não mudou).
- **Resolução de links**: por caminho, nome do arquivo (sem `.md`), título e alias,
  normalizados (minúsculas, `/`). Recalculada em todo `sync_file` (custo linear no total
  de links).
- `rebuild` pula pastas ocultas (`.algo`) e **ignora em silêncio arquivos ilegíveis**.
- **Busca** (`vault_search`): cada palavra vira um termo entre aspas (operadores do FTS5
  são neutralizados), todas exigidas; ordem `bm25 ASC, path ASC`. Se nada casa, repete com
  **qualquer** das palavras (OR), útil para perguntas em linguagem natural. O trecho
  (`snippet`) destaca com `[ ]`. `SearchHit.heading` é o **primeiro** heading da nota, não
  o da seção que casou.
- **Leitura** (`vault_read`): aceita caminho, título, alias ou nome do arquivo; com
  `heading` devolve só a seção (comparação sem diferenciar maiúsculas); corta em 64 KiB.
- Existem também `vault_outline`, `vault_links`, `vault_list` e `snapshot_state` (teste de
  equivalência incremental × reconstrução). **Só `vault_list` e `vault_links` são usados pelo
  app, e só para montar o grafo da interface**; não são ferramentas dos agentes.

## 3. Contexto de memória no Nativo (`memory.rs::VaultContext`)

A cada turno do Nativo, `context_for` monta texto extra para o prompt de sistema:
1. **Fatos** (`facts_context`): as linhas `- fato` de `Ultron/Memoria/fatos.md`, até 4.000
   caracteres, com o aviso "use sem precisar comentar";
2. as **4 melhores notas** da busca, usando até 8 palavras-chave da mensagem (sem
   stopwords em português e inglês, mínimo 3 letras).

Os agentes externos não recebem esse contexto automaticamente; eles chamam
`vault_search`/`vault_read` e `remember` pelo MCP do Ultron (as `PROVIDER_INSTRUCTIONS`
mandam usar a memória do Ultron, não a do agente).

## 4. Memória automática (`recall.rs`)

- **`remember(fact)`**: normaliza espaços, rejeita vazio ou > 500 caracteres, não duplica
  (compara sem diferenciar maiúsculas), acrescenta `- <fato> <!-- AAAA-MM-DD -->` em
  `Ultron/Memoria/fatos.md` (cria com frontmatter e um aviso de que pode editar ou apagar).
  A tool é L1 (auditada, sem modal).
- **Resumo por inatividade**: cada turno concluído chama `schedule_summary`, que dorme
  `memory_idle_secs` (padrão **600 s**; `0` desliga; `ULTRON_MEMORY_IDLE_SECS`) e só roda
  se nada aconteceu na conversa nesse meio tempo (contador de geração). Grava/reescreve
  `Ultron/Conversas/<AAAA-MM-DD>-<8 primeiros do id>.md` com frontmatter (`type:
  conversation`, `origin`, `session_id`, datas, nº de mensagens) e corpo.
  - Sem usuário **e** assistente na conversa, ou sem fala nova desde o último resumo: nada.
  - Com o motor Nativo ligado, o **modelo** resume (prompt em PT-BR; formato `TÍTULO:` +
    `## Resumo`, `## Sobre o usuário`, `## Pendências`; até 800 tokens; timeout 90 s;
    transcrição limitada a 24.000 caracteres, cada fala a 2.000). Se falhar ou fugir do
    formato, usa um **resumo extraído** das próprias mensagens.
  - Emite `memory.summarized` (aparece em "Hoje").
- Limitação: a memória cobre conversas de qualquer cérebro, mas o resumo bom só existe
  com o Nativo configurado.

## 5. Agenda (`agenda.rs`)

- **Lembrete**: na hora, notificação do sistema (também com o app na bandeja), aviso na
  tela e, com a voz ligada, fala. **Tarefa**: na hora, roda o pedido numa **conversa
  nova** (pelo Nativo ou, sem ele, pelo primeiro agente disponível), com a mesma política
  e aprovações, e avisa o resultado (`agenda.task_done`, `ok` + `reply`).
- Repetição (`Repeat`): `never`, `hourly`, `daily`, `weekdays`, `weekly`, calculada no
  **relógio local** (mantém a hora no horário de verão). Aceita sinônimos em português
  ("todo dia", "dias úteis"…).
- Limites: 200 itens, texto até 2.000 caracteres.
- Persistência: `agenda.json` (escrita privada). Ao abrir, o que venceu com o app fechado
  **dispara uma vez**; o que se repete pula para a próxima ocorrência.
- O laço (`start_agenda`) segura só uma referência fraca ao app, dorme até o próximo
  vencimento ou até uma mudança, e acorda no máximo a cada 30 s (`AGENDA_IDLE_CHECK`).
- Criação: pela conversa (`schedule_reminder` L1, `schedule_task` **L2** com modal) ou
  pelo painel de Configurações (`add_agenda_item`). Cancelamento: `cancel_schedule` ou
  `cancel_agenda_item` (o id curto é o `[abcd1234]` de `list_schedule`).

## 6. Procedimentos (`ultron-app/src/procedures.rs`)

- **Gravar**: `start_recording` (conversa) ou o botão em Configurações → *Gravar
  procedimento*. Enquanto grava, cada ação **bem-sucedida** de qualquer cérebro vira um
  passo (`{tool, input, expected_output}`); leituras e ferramentas de controle ficam de
  fora (`NOT_STEPS`, ver `04-FERRAMENTAS.md` §2). Limites: 200 passos, saída guardada
  truncada em 300 caracteres.
- **Salvar**: `stop_recording(name)` grava `procedures/<slug>.json` nos dados do app **e**
  uma nota legível em `Ultron/Procedimentos/<slug>.md` no vault, com segredos mascarados
  (`redact_json`).
- **Repetir**: `run_procedure(name)` ou "Repetir" na interface (que envia "Repita o
  procedimento «X».") **devolve os passos como instrução ao modelo**, que os executa em
  ordem pelas ferramentas de sempre, com política e aprovações normais, e deve parar se
  algo sair diferente do gravado. **Não é um replay determinístico**: quem executa é o
  modelo.
- O `replay_procedure` determinístico (compara a saída de cada passo com a esperada e aborta
  com `ReplayDivergence`) e `RecordedProcedure::save_to_inbox` existem em
  `ultron-desktop/src/procedures.rs`, mas o app só reaproveita os tipos `ProcedureStep` e
  `RecordedProcedure`. `generalize_procedures` (Core) também não é chamada.

## 7. Linha do tempo "Hoje" (`timeline.rs`)

`UltronApp::timeline(dias_atrás)` lê **todos** os eventos do `Store` e chama
`timeline::build(&events, dia)` (dia local = hoje − N). Gera `TimelineDto` com entradas em
português ("que arquivo editou, que programa abriu"), contadores (conversas, ações,
aprovadas, negadas, pelo prazo) e no máximo 500 entradas. Cobre conversas, ferramentas,
aprovações, agenda e memória. A interface ainda lista as aprovações com prazo vigentes e
oferece "Revogar". Não li o corpo de `timeline::build` (nem o filtro por dia).
