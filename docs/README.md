# Documentação do UltronRequest

Base técnica do **estado atual** do app, escrita a partir da leitura do código.
O público é o dono do projeto e agentes de código (Claude Code, Kiro): por isso
os textos citam caminhos, tipos, constantes e o teste que prova cada invariante.

Última análise: 13/12/2026, sobre a árvore de trabalho (commit de referência do
relatório Graphify antigo: `3a9aaf8e`, defasado e não usado como fonte).

## Índice

| Arquivo | Conteúdo |
| ------- | -------- |
| [00-VISAO-GERAL.md](00-VISAO-GERAL.md) | O que o app é, mapa dos crates, fluxo de um turno |
| [01-ARQUITETURA.md](01-ARQUITETURA.md) | Eventos, storage, sessões, Core, dados em disco |
| [02-PROVEDORES.md](02-PROVEDORES.md) | Claude Code, ACP (Kiro/Antigravity), motor Nativo, MCP |
| [03-SEGURANCA.md](03-SEGURANCA.md) | Policy Engine, perfis, aprovações, hook, escopo de arquivos |
| [04-FERRAMENTAS.md](04-FERRAMENTAS.md) | Catálogo das ferramentas, níveis e limites |
| [05-MEMORIA-AGENDA-PROCEDIMENTOS.md](05-MEMORIA-AGENDA-PROCEDIMENTOS.md) | Vault, memória automática, agenda, procedimentos |
| [06-DESKTOP-E-VOZ.md](06-DESKTOP-E-VOZ.md) | Operador do sistema, `ultron-win`, voz |
| [07-INTERFACE.md](07-INTERFACE.md) | React/Three.js, stores, comandos, Tauri |
| [08-CONFIGURACAO.md](08-CONFIGURACAO.md) | `config.json`, variáveis `ULTRON_*`, arquivos de dados |
| [09-ESTADO-REAL.md](09-ESTADO-REAL.md) | O que funciona, o que só existe em teste, o que falta, divergências |
| [10-ROADMAP.md](10-ROADMAP.md) | Rascunho de próximos passos, derivado de `09` |
| [cli-anything.md](cli-anything.md) | Guia do CLI-Anything (já existia) |

Documentos de planejamento anteriores (não descrevem o estado atual, descrevem a
intenção): `../Specs-plan.md` (Plano Diretor) e `../TDD.md` (estratégia de testes).

## Convenções

- **Citações**: `caminho/arquivo.rs` e, quando útil, o símbolo (`fn`, `struct`,
  constante). Evito número de linha porque ele muda a cada edição; o símbolo
  permite achar o trecho com busca.
- **Status** usados em todos os documentos:
  - **Implementado**: o app usa o recurso em produção.
  - **Só contrato/teste**: existe em um crate e em testes, mas `ultron-app` não o
    chama (confirmado por busca em `crates/ultron-app/src`).
  - **Ausente**: previsto no plano e sem código correspondente.
  - **Não verificado**: não li o trecho; está dito onde.
- **Níveis de risco**: L0 livre, L1 permitido com auditoria, L2 aprovação
  humana, L3 negado. Detalhes em `03-SEGURANCA.md`.
- **Cérebro** = o motor que raciocina (Claude Code, Antigravity, Kiro ou motor
  Nativo). O texto também usa "provedor" para o mesmo conceito quando se refere
  ao código (`provider_id`).

## Como esta documentação foi verificada

- Leitura direta dos arquivos citados e buscas por uso (grep) para decidir entre
  "Implementado" e "Só contrato/teste".
- Não rodei o app nem os testes: o que diz "funciona" vem da leitura do código e
  dos nomes e corpos dos testes, não de uma execução.
- Fora de alcance da leitura: shaders e miolo da cena 3D (`apps/desktop/src/effects`,
  partes de `KnowledgeGraph3D.tsx` e `NeuralCoreScene.tsx`), `hud.css`,
  `ultron-app/src/timeline.rs` (corpo) e `ultron-app/src/approval_server.rs`.
