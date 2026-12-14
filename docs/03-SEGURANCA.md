# 03. Segurança

Código: `crates/ultron-security` (política, aprovações, caminhos, auditoria, hook) e, no
`ultron-app`, `approvals.rs`, `approval_server.rs`, `scope.rs`, `gateway.rs` e
`acp_policy.rs`. A regra de ouro do projeto: **quem autoriza é o `PolicyEngine`
determinístico, nunca o modelo**.

## 1. Níveis e perfis (`config.rs`)

`RiskLevel`: **L0** livre · **L1** permitido com auditoria · **L2** aprovação humana ·
**L3** negado.

`AutonomyProfile`: `Observer`, `Assisted` (padrão do `AppConfig`), `TrustedProject`,
`AutonomousSandbox`. O perfil é trocável em tempo de execução (comando `set_profile`);
vale na hora para o Nativo, o gateway, os agentes ACP e o hook do Claude Code (o app
regrava `claude-policy.json`).

`ToolRule { tool, risk, external_effect }` (`deny_unknown_fields`). A tabela de regras é
a **única** fonte de permissão: sem regra → negado; não existe "padrão permitido";
nenhum campo desliga a auditoria. `PolicyConfig::validate` recusa nome vazio, `"*"`
(curinga total) e duplicatas. A busca da regra (`PolicyConfig::rule`) prefere o nome
exato; senão vale o **curinga de prefixo mais longo** (`mcp__*`).

## 2. Ordem de decisão (`engine.rs::evaluate`)

1. Sem regra aplicável → **Deny** ("sem regra aplicável").
2. Regra L3 → **Deny**.
3. `external_effect` sobe o risco efetivo para no mínimo L2, em qualquer perfil.
4. Perfil `Observer`: só L0 passa; qualquer outro → Deny ("perfil Observer não executa
   ações").
5. L0 e L1 → **Allow**.
6. `AutonomousSandbox` + L2 **sem** efeito externo → **Allow**.
7. Todo o resto de L2 → **RequireApproval**.

Matriz completa (testada em `tests/autonomy_table.rs`, 32 combinações):

| Perfil | L0 | L0+ext | L1 | L1+ext | L2 | L2+ext | L3 |
| ------ | -- | ------ | -- | ------ | -- | ------ | -- |
| Observer | Allow | Deny | Deny | Deny | Deny | Deny | Deny |
| Assisted | Allow | Aprovar | Allow | Aprovar | Aprovar | Aprovar | Deny |
| TrustedProject | Allow | Aprovar | Allow | Aprovar | Aprovar | Aprovar | Deny |
| AutonomousSandbox | Allow | Aprovar | Allow | Aprovar | Allow | Aprovar | Deny |

**`Assisted` e `TrustedProject` têm comportamento idêntico** (mesma linha da tabela).
O perfil existe, mas hoje não muda nada entre os dois.

`decide_with_deadline` ainda faz, antes de devolver: prazo estourado → Deny; consome uma
aprovação válida só quando a regra pede aprovação (uma aprovação **nunca** transforma
Deny em Allow); grava a decisão na auditoria e, **se a gravação falhar, nega**
("auditoria indisponível").

## 3. Aprovações (`approval.rs`, `engine.rs`)

- **Vínculo à chamada**: `PolicyRequest::call_hash()` = SHA-256 do JSON de
  `{session_id, provider_id, project, tool, input}` (chaves ordenadas, estável). O `root`
  não entra no hash. Mudar qualquer parâmetro invalida a aprovação.
- `ApprovalStore`: cada aprovação guarda `{id, session_id, call_hash, granted_at,
  expires_at, used}`. `consume` só aceita a mesma sessão + mesmo hash, não usada, não
  expirada. **Uso único.**
- `grant_pending_approval` só concede se a **última decisão** daquela chamada foi
  `RequireApproval` (conjunto `pending`). Serve a canais que não exibem a chamada
  (voz): nada que não tenha sido pedido ao humano pode ser aprovado por eles.
- Validade da aprovação concedida pelo humano: 5 minutos (fixo no Nativo, no gateway
  e no hook).
- **Tudo em memória**: reiniciar o app esquece aprovações pendentes e concedidas. O
  conjunto `pending` só é limpo quando a aprovação é consumida.

### Aprovação com prazo ("Aprovar por 15 min", `ultron-app/src/approvals.rs`)

`UiApprovalGate`: guarda pedidos pendentes (`oneshot`) e *grants*
`(sessão, ferramenta, chave)` até um prazo (`GRANT_MINUTES = 15`, teto
`MAX_GRANT_MINUTES = 60`). Chamadas seguintes da **mesma ferramenta na mesma conversa, com
a mesma chave** passam sem perguntar (evento `approval.auto_approved`, aparece como "Pelo
prazo" no "Hoje"). Só vale para ferramentas "concedíveis" (`grantable_tools`): regras
**sem** efeito externo, sem curinga, e diferentes de `Bash`. Portanto **nunca** para
`cli_run`, `power`, ferramentas `ext_*`, `mcp__*` e o terminal do Claude. A aba "Hoje"
lista os grants e `revoke_grants` apaga todos.

A chave e o veto vêm do classificador de entradas (seção 3.1): `grant_key` restringe o
prazo (a mesma janela, para tecla destrutiva; o mesmo programa, para `launch_app`) e
`grant_blocked` recusa o prazo para aquela chamada (terminal, Executar, administrador, app
sensível, janela desconhecida, `launch_app` de shell ou interpretador). Um grant existente
também não cobre uma chamada vetada.

### 3.1 Classificador de entradas simuladas (`ultron-app/src/input_policy.rs`)

`type_text` e `press_keys` são **L1** (passam sem aprovação, auditados). Antes de cada
decisão, `InputPolicy` (porta `CallClassifier` do Core, usada pelo motor Nativo e pelo
gateway MCP) resolve a janela-alvo pelo `OsOperator::input_target` (a indicada ou, sem
`window`, a do primeiro plano) e devolve um `CallContext`:

| Situação | Risco | Prazo |
| -------- | ----- | ----- |
| Programa comum | L1 (sem aprovação) | — |
| Janela ou programa não identificado (falha fechada) | L2 | nunca |
| Programa rodando como administrador (ou token ilegível) | L2 | nunca |
| Terminal ou shell (`cmd`, `powershell`, `pwsh`, `WindowsTerminal`, `bash`, `wsl`…) | L2 | nunca |
| Caixa Executar (`explorer`, classe `#32770`, título Executar/Run) | L2 | nunca |
| App sensível (`desktop.sensitive_apps`) | L2 | nunca |
| Tecla destrutiva em `press_keys` (`alt+f4`, `win+r`, `win+x`, `delete`, `shift+delete`, `ctrl+shift+delete`, `ctrl+alt+delete`) | L2 | só na mesma janela |
| Só teclas de mídia/volume | L1 | — |

`PolicyRequest::with_context` leva o risco mínimo (`Escalation`) ao `PolicyEngine`, que
**só eleva** a regra (nunca rebaixa) e não libera a escalada nem no sandbox autônomo. O motivo
do modal é o do classificador. O alvo (`programa — título`, com segredos mascarados) vai
para o `AuditEntry.target` de `type_text`, `press_keys`, `click_element` e `focus_window`, e
para o modal.

Na execução, `AppTools` chama `InputPolicy::confirm`: resolve a janela de novo e recusa
se ela mudou desde a checagem (o foco pode trocar entre decidir e teclar) ou se a chamada
não passou pela checagem e a janela pede aprovação.

**Limites:** o classificador olha o programa, não o conteúdo (uma página de login no
navegador não é "app sensível"). No macOS e no Linux sem `xdotool` não há como identificar a
janela, então digitar e teclar continuam pedindo aprovação.

`resolve(id, approved)` devolve `false` para id inexistente ou já resolvido (nada é
aprovado por engano). Um turno abandonado remove o próprio pedido (`Cleanup`).

## 4. Caminhos e escopo de arquivos (`path.rs`, `ultron-app/src/scope.rs`)

### Normalização (`normalize_in` / `normalize_with`)

Antes de qualquer decisão, todo valor em chaves de caminho
(`path`, `file_path`, `filePath`, `notebook_path`, `directory`, `dir`, `cwd`, `paths`,
`files`, em qualquer profundidade do JSON) é resolvido:

- rejeita vazio, `\0`, UNC (`//…`, depois de tirar `\\?\` e `\\.\`), `C:foo` sem barra
  (`DriveRelative`), `..` que sobe além da raiz, nomes reservados do Windows (`CON`,
  `PRN`, `AUX`, `NUL`, `COM1-9`, `LPT1-9`, com ou sem extensão);
- resolve `.` e `..` lexicalmente; se o caminho existe, `canonicalize` resolve links
  simbólicos e a contenção é **verificada de novo sobre o caminho real**;
- no Windows a comparação ignora maiúsculas (`is_within`).

**Limite**: só as chaves acima são examinadas. Um caminho dentro de `command` (Bash) ou de
outro campo **não** é analisado; o texto do comando do `Bash` não é inspecionado.

### `FileScope` e `ScopeHandle`

`FileScope { roots, blocked }`: o caminho precisa estar dentro de alguma raiz e fora de
todas as `blocked`. `ScopeHandle` (`Arc<RwLock<FileScope>>`) é trocável em tempo de
execução: adicionar uma pasta nas Configurações vale na hora para o Nativo, o gateway,
os agentes ACP e (pelo arquivo `file-scope.json`, relido a cada chamada) o hook.
Escopo vazio = só a pasta de trabalho.

`scope::build_scope`: raízes = **pasta pessoal** + pasta de trabalho (se fora dela) +
pastas extras existentes; pastas dentro de outra raiz não se repetem. Protegidos
(`PROTECTED_IN_HOME`) mais a pasta de dados do Ultron:

- chaves e credenciais: `.ssh`, `.gnupg`, `.aws`, `.azure`, `.kube`, `.docker`,
  `.config/gcloud`, `.config/gh`, `.password-store`, `.local/share/keyrings`, `.netrc`,
  `.git-credentials`, `.npmrc`, `.pypirc`, `.cargo/credentials.toml`,
  `AppData/…/Microsoft/{Credentials,Protect,Crypto,SystemCertificates}`,
  `Library/Keychains`;
- configuração de agentes: `.claude`, `.claude.json`, `.gemini`, `.kiro`, `.codex`;
- navegadores (senhas e cookies): Chrome, Edge, Brave, Firefox, Opera, Vivaldi, Chromium e
  Safari, nos caminhos do Windows, Linux e macOS.

`validate_extra` só aceita pasta absoluta, existente e que não seja (nem fique dentro de)
protegida. Pastas extras ficam em `config.json` (`extra_folders`) e em
`ULTRON_EXTRA_FOLDERS` (esta última **não é persistida**).

## 5. Auditoria e redação (`audit.rs`, `redact.rs`)

- `AuditEntry { at, session_id, provider_id, project, tool, call_hash, decision, reason,
  approval_id? }`. **Não grava o input da ferramenta** (invariante 8).
- `JsonlAudit` escreve uma linha e dá `flush` antes de devolver. Arquivo:
  `policy-audit.jsonl` na pasta de dados (um só para Nativo, hook, gateway e ACP).
- `redact_json` troca por `[redacted]` os valores das chaves `token`, `access_token`,
  `refresh_token`, `secret`, `client_secret`, `password`, `api_key`, `apikey`,
  `authorization`, `credential` (sem diferenciar maiúsculas; `-` vale como `_`).
  `redact_text` remove `Bearer …` e `sk-…`. É melhor esforço.
- A interface lê a auditoria pelo comando `audit_log` (até 1000; padrão 100), combinando
  decisões da política e eventos do Core.

## 6. `ultron-hook` (binário, `bin/ultron-hook.rs`, protocolo 3)

Subcomandos: `version` (imprime `ultron-hook 3`), `pretooluse`, `mcp-proxy`. Argumento
inválido sai com código 2 (que o Claude Code também trata como bloqueio).

`pretooluse --policy <json> --audit <jsonl> --root <dir> [--scope <json>] [--provider]
[--project] [--timeout-ms 500]` (sessão por `--session` ou `ULTRON_SESSION_ID`):

1. lê o stdin (até 1 MiB), recusa evento diferente de `PreToolUse`;
2. relê política e escopo do disco **a cada chamada**; qualquer falha → deny;
3. monta o `PolicyRequest` (erro de caminho → "pasta protegida" ou "caminho fora das
   pastas liberadas"); decide com prazo; prazo estourado depois da auditoria → deny;
4. se `RequireApproval` e há `ULTRON_APPROVAL_URL`/`TOKEN`: `POST` ao app (só loopback),
   espera até 300 s (`ULTRON_APPROVAL_TIMEOUT_SECS`); aprovado → concede e decide de novo
   (a segunda decisão audita o Allow); negado/indisponível/expirado → deny;
5. sem o app, `RequireApproval` vira `ask` no próprio Claude Code.

Saída: `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":
"allow|ask|deny","permissionDecisionReason":…}}`. **Toda falha vira deny.**

`mcp-proxy --url http://127.0.0.1:<porta>/mcp`: ponte stdio → HTTP para agentes ACP sem
MCP por HTTP; token em `ULTRON_MCP_TOKEN`; só loopback; leitura com timeout de 30 min
(espera o humano). Falha de rede vira erro JSON-RPC `-32603`. A política continua no
Ultron; o proxy não decide.

## 7. Invariantes e os testes que os provam

| # | Invariante | Teste |
| - | ---------- | ----- |
| 1 | Sem regra, nega | `without_a_rule_the_decision_is_deny` |
| 2 | Erro, prazo e entrada malformada negam | `internal_error_timeout_and_malformed_input_deny` |
| 3 | Aprovação presa ao hash exato | `approval_is_bound_to_the_exact_call` |
| 4 | Uso único, expira, não cruza sessão | `approval_is_single_use_and_expires`, `approval_does_not_cross_sessions` |
| 5 | Efeito externo exige aprovação em todo perfil | `external_effect_requires_approval_in_every_profile`, `sandbox_allows_only_actions_without_external_effect` |
| 6 | Conteúdo de ferramenta não muda política | `tool_content_never_changes_policy` |
| 7 | Caminho resolvido antes de decidir | `paths_are_resolved_before_the_decision` (+ proptests em `tests/paths.rs`) |
| 8 | Segredo fora de auditoria e `Debug` | `secrets_never_reach_audit_or_debug` |
| 9 | Decisão auditada antes da execução; falha de auditoria nega | `every_decision_is_audited_before_execution` |
| 10 | Auditoria não pode ser desligada por ferramenta | `audit_cannot_be_disabled_by_a_tool` |
| — | Aprovação nunca vira Deny em Allow | `approval_never_turns_a_deny_into_allow` |
| — | Só chamada aguardando aprovação pode ser concedida | `only_calls_awaiting_approval_can_be_granted_as_pending` |
| — | Hook fecha em caso de falha | `tests/hook.rs` (binário real) |
| — | Escopo, links simbólicos e `ScopeHandle` | `tests/scope.rs` |
| — | Voz ambiente nunca confirma L2 | `critical_11_…` em `ultron-voice/tests/voice.rs` |
| — | Descrição maliciosa de MCP externo não muda a política | `malicious_external_tool_description_never_changes_policy` |

Arquivos de teste: `ultron-security/tests/{invariants,autonomy_table,paths,scope,hook}.rs`.
**Sem teste de contrato** (no que li) para `ask_app` (o `POST` do hook ao app) e para o
`mcp-proxy`.

## 8. Pontos fracos conhecidos (resumo; detalhes em `09-ESTADO-REAL.md`)

- `Assisted` ≡ `TrustedProject`.
- `Bash` e outros campos com texto livre não são inspecionados; só as chaves de caminho.
- Aprovações e `pending` só em memória.
- `VoiceProfileStore` (não usado pelo app) usa o `id` como nome de arquivo sem validar.
- No loopback MCP, 404 e 413 respondem **antes** da checagem do token (o `McpServer` não
  é acionado antes da autenticação). No `approval_server` o corpo é lido antes da checagem
  do token.
- Em agentes ACP, a política só enxerga o que o agente **pede** permissão para fazer. Um
  agente configurado para executar ferramentas próprias sem pedir foge da política.
