# 10. Roadmap (rascunho para você ajustar)

**Status: proposta.** Nada aqui foi decidido. Cada item nasce de uma lacuna comprovada em
`09-ESTADO-REAL.md` (a coluna "Origem" aponta a seção) e do `Specs-plan.md`. Reordene, corte
ou reescreva à vontade; o que você quer de verdade para o futuro tem prioridade sobre esta
lista.

## Ordem sugerida e razão

1. **R1 (Segurança e robustez)** primeiro: itens pequenos e baratos que fecham riscos reais.
2. **R2 (Fechar o que já está pronto no código)** antes de construir coisa nova: parte do
   trabalho já existe e só falta ligar ao app.
3. **R3 e R4** dependem de R2 (supervisão e orquestração usam módulos que já existem).
4. **R5 a R8** são capacidades novas e independentes entre si.

## R1. Segurança e robustez

| Item | Origem | Observação |
| ---- | ------ | ---------- |
| Diferenciar `Assisted` de `TrustedProject` (ou remover um) | 09 §4 Segurança | Hoje são idênticos |
| Inspecionar o `command` do `Bash` (e outros campos livres) na política | 09 §4 | Hoje só chaves de caminho |
| Prender a aprovação "por prazo" a parâmetros, ou deixar explícito na interface o que ela cobre | 09 §4 | Hoje vale por ferramenta + conversa |
| Persistir aprovações pendentes/auditoria (SQLite) e expirar o `pending` | 09 §4 | Hoje em memória |
| Checar o token antes de 404/413 no loopback e no servidor de aprovação | 09 §4 | Detalhe de ordem |
| Validar o `id` em `VoiceProfileStore` antes de usá-lo | 09 §4 | Só se for ligado ao app |
| Chave de API no Credential Manager | 09 §5 | `Specs-plan.md` §10.5 |
| Definir CSP no Tauri | 09 §4 | `csp: null` |
| **Iniciar o logging JSON do Core** | 09 §2 NFR-004 | `logging::init` nunca é chamado |
| Corrigir as descrições "Pede aprovação" de `write_file`, `trash_file`, `undo_last_change` | 09 §5 | Ou subir as regras para L2: decisão sua |

## R2. Ligar ao app o que já existe e está testado

| Item | Origem |
| ---- | ------ |
| Expor `vault_links`, `vault_outline` e `vault_list` como ferramentas dos agentes | 09 FR-010 |
| Fluxo `Inbox/` (`propose_to_inbox`, `consolidate_to_ultron`) para conhecimento proposto | 09 FR-014 |
| Importar o `graph.json` do Graphify e mostrá-lo no grafo | 09 §3 |
| Usar `Store::backup_to` (backup periódico ou comando) | 09 NFR-010 |
| Substituir o replay "pelo modelo" por `replay_procedure` onde fizer sentido | 09 FR-019 |
| Watcher do vault (`notify`) para edições feitas no Obsidian | 09 FR-014 |

## R3. Supervisão e orquestração

| Item | Origem |
| ---- | ------ |
| Plano/tarefa visível (tabelas `tasks`, `projects`) e Orquestrador | 09 FR-007; `Specs-plan.md` §8 |
| Ligar `ProcessObserver` e `HookIngestor` (modo Observed/Supervisor) | 09 §3, FR-012 |
| Ligar `MultiAgentCoordinator` com isolamento de política real | 09 FR-018 |
| Monitor de agentes de verdade (agentes, sessões, tempo, erros, aprovações) | 09 FR-013; `Specs-plan.md` §11.3 |

## R4. Interface

| Item | Origem |
| ---- | ------ |
| Preencher proveniência (`sources`) e mostrar qual cérebro respondeu | 09 §4 Interface |
| Telas que faltam (Overview, Projects, Desktop, Providers) | 09 §4 Interface |
| Floating Companion como janela própria, com captura e aprovação rápida | 09 FR-017 |
| Mostrar o risco real e o efeito externo no modal de aprovação | 09 §4 Interface |
| Transcrição revisável e parcial antes do envio | 09 §4 Interface |

## R5. Desktop

Scroll; captura por monitor; OCR/visão própria; navegador real (CDP) no lugar do
`LocalBrowserEngine`; paridade Linux e macOS; confinamento real para o perfil
"Autonomous Sandbox" (09 FR-016, FR-020, NFR-007).

## R6. Provedores

OpenAI, Google e Ollama dedicados; OpenCode; seleção de modelo por tarefa; registro de uso e
custo; validar o Kiro contra o `kiro-cli` real (09 FR-002, FR-015).

## R7. Voz

Perfis de voz e Voice Studio integrados ao app; VAD melhor; wake word contínua com menos
custo; instalação automática fora do Windows (09 FR-022).

## R8. Plataforma

OAuth no MCP externo; Streamable HTTP completo; atualização automática; CI com E2E e
mutação (`TDD.md` §8).
