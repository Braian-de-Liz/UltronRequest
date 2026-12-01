# CLI-Anything no Ultron

O Ultron **não gera** CLIs. Ele usa os executáveis que o
[CLI-Anything](https://github.com/HKUDS/CLI-Anything) (Apache-2.0) já criou e
instalou no PATH, e os oferece ao agente como ferramentas, com a mesma
política de aprovação das demais.

Código: `crates/ultron-app/src/cli_anything.rs` (descoberta e execução) e
`crates/ultron-app/src/tools.rs` (ferramentas e regras).

## 1. Gerar o CLI (fora do Ultron)

O CLI-Anything é um plugin do Claude Code. Ele lê o código de um programa
que não tem API nem MCP (GIMP, Blender, Inkscape, LibreOffice, Draw.io,
Godot...) e escreve uma linha de comando para ele, em Python:

```bash
# No Claude Code (uma vez):
/plugin marketplace add HKUDS/CLI-Anything
/plugin install cli-anything
/cli-anything ./gimp                        # gera gimp/agent-harness

# Instala o CLI gerado (Python 3.10+) e confere:
cd gimp/agent-harness && pip install -e .
cli-anything-gimp --help
```

No fim existe um executável `cli-anything-gimp` no PATH. É tudo de que o
Ultron precisa.

## 2. Descoberta ao abrir

Ao iniciar, o Core percorre as pastas do PATH procurando
`cli-anything-*` (`cli_anything::discover`, chamado em `app.rs`):

- no Windows também aceita `.exe`, `.cmd` e `.bat`;
- o arquivo precisa ser executável (bit `x` no Unix);
- o nome do programa só pode ter letras minúsculas, dígitos, `-` e `_`
  (até 64 caracteres), porque entra na mensagem ao modelo e nas regras da
  política: `cli-anything-../x` ou nomes com espaço são ignorados;
- se o mesmo nome aparece em duas pastas, vale a primeira, como no shell;
- `ULTRON_CLI_ANYTHING=off` (ou `0`, `false`, `no`) desliga a descoberta.

Os programas encontrados aparecem nas Configurações do app
(`gimp, blender · via CLI-Anything`) e no campo `cliTools` do status.

## 3. Ferramentas do motor Nativo

As ferramentas só são oferecidas ao modelo se houver pelo menos um CLI.
O campo `program` é um `enum` com os nomes encontrados, então o modelo não
consegue chamar um programa que não foi descoberto.

| Ferramenta | Risco | O que faz |
| ---------- | ----- | --------- |
| `cli_list` | L0 | Lista os programas disponíveis |
| `cli_help` | L1 | Roda `cli-anything-<programa> [subcomando...] --help` |
| `cli_run` | L2 + efeito externo | Roda um comando de verdade; pede aprovação em todos os perfis, inclusive no sandbox autônomo |

Fluxo típico para "põe uma camada Fundo na imagem":

1. `cli_list` → `gimp`
2. `cli_help {"program": "gimp", "command": ["layer"]}` → o modelo lê as opções
3. `cli_run {"program": "gimp", "args": ["layer", "add", "-n", "Fundo"]}`
   → o app pede aprovação
4. Aprovado, o Ultron executa `cli-anything-gimp --json layer add -n Fundo`
   e devolve a saída ao modelo.

`cli_run` com `args` vazio é recusado: o modo interativo (REPL) dos CLIs não
é usado pelo agente. `"json": false` desliga o `--json` automático.

## 4. Execução (`cli_anything::run`)

- **Sem shell:** argumentos vão em lista direto ao processo; `;`, `|` e
  `$(...)` não têm efeito especial.
- **Argumentos conferidos:** no máximo 64, cada um com até 4 KB, sem byte
  nulo.
- **`--json` primeiro** (padrão), para uma resposta que o modelo lê melhor.
- **Pasta do projeto** como diretório de trabalho; stdin fechado, para o
  processo não ficar esperando entrada.
- **Tempo limite:** 5 min para `cli_run` (render, exportação) e 20 s para
  `cli_help`. Ao estourar, no Linux e no macOS o grupo de processos inteiro
  é encerrado, então um GIMP ou Blender aberto pelo CLI não fica órfão; no
  Windows só o processo direto é encerrado.
- **Saída:** stdout e stderr lidos em threads (o pipe cheio não trava o
  processo), cada um cortado em 64 KB sem quebrar caracteres UTF-8; o
  stderr vem depois de uma linha `[stderr]`.
- **Resultado:** código de saída diferente de 0 volta ao modelo como erro,
  junto com a saída; sem saída nenhuma vira `(sem saída)`.

## 5. No modo Claude Code

Lá essas três ferramentas não são usadas: o próprio Claude chama
`cli-anything-*` pelo Bash, e o `ultron-hook` aplica a política a esse
comando como a qualquer outro.

## Limitações

- O CLI precisa já estar instalado (Python 3.10+); o Ultron não gera nem
  instala CLIs.
- A qualidade das ações depende do CLI que o CLI-Anything gerou para o
  programa. Teste primeiro numa cópia dos arquivos.
- Os testes automáticos (`crates/ultron-app/tests/cli_anything.rs`) usam
  executáveis falsos; a integração não foi testada aqui com um CLI real
  gerado pelo CLI-Anything.
