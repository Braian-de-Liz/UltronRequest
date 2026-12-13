# Plano: Ultron sem janela (modo `ultron listen`)

Status: **proposta, nada implementado.** Diagnóstico por leitura do código (não rodei o app).
Depende da Fase 3 de `PLANO-AUTONOMIA.md` (parada de emergência).

## Objetivo

Ligar o Ultron por um comando de terminal, sem abrir interface, e ele passa a ouvir o usuário
de forma contínua, acionado pela palavra "Ultron", e a responder em voz.

## Decisões do usuário

- **Ativação:** escuta contínua com a palavra "Ultron".
- **Aprovações:** não escolhida entre as três opções; foi adotada a recomendada (ver
  "Aprovações sem janela"). Ajustar se preferir outra.

## O que já existe

- `UltronApp` (`crates/ultron-app`) não depende do Tauri. O binário `ultron-bridge`
  (`crates/ultron-app/src/bin/ultron-bridge.rs`) já o sobe sem interface e expõe os comandos
  por HTTP em loopback, com token. Hoje é só para desenvolvimento.
- Transcrição e fala rodam no Rust: `UltronApp::transcribe` e `UltronApp::speak`
  (`app.rs`), com `CommandStt` (whisper-cli) e `CommandTts` (Piper ou voz do sistema).
- O app já vive na bandeja (`build_tray` em `apps/desktop/src-tauri/src/main.rs`).

## Lacunas

1. **Microfone só na interface.** A captura usa `getUserMedia` (`apps/desktop/src/services/recorder.ts`);
   o VAD por energia e a palavra de ativação (`speech.ts::wakeCommand`) também estão em
   TypeScript. Não há `cpal` nem captura de áudio no Rust.
2. **Aprovações dependem do modal.** O app nunca aprova por voz (regra do projeto).
3. **Não há comando de terminal** para ligar, parar e consultar.

## Plano

### Fase A: pré-requisito
- Concluir a Fase 3 de `PLANO-AUTONOMIA.md`, **parada de emergência primeiro**. Sem janela,
  não há onde clicar para interromper.

### Fase B: áudio no Rust
1. Captura de microfone com `cpal` (crate nova em `ultron-voice` ou crate dedicada),
   16 kHz mono, 16-bit, reamostrando como `recorder.ts` faz.
2. VAD por energia com piso de ruído adaptativo, mesmos parâmetros do TypeScript: limiar
   `max(0.012, piso × 3,5)`, fala mínima 180 ms, silêncio de encerramento 900 ms, limite de
   30 s e pré-roll de 4 blocos. Em modo palavra de ativação: silêncio de 700 ms.
3. Palavra de ativação em Rust: a frase transcrita precisa começar com "Ultron" (aceitar as
   variantes de `wakeCommand`: "Ultrom", "Ultrão", "ei/oi/olá Ultron"). O resto é descartado.
4. Barge-in: falar enquanto o Ultron fala interrompe a fala (`UltronApp::speak` já interrompe).
5. Reaproveitar `UltronApp::transcribe` e `UltronApp::speak`; a validação `validate_audio_vad`
   e a instalação automática do whisper e do Piper (`voice_setup`, `piper_setup`) continuam.

### Fase C: binário e comandos
6. Novo binário `ultron` com subcomandos:
   - `ultron listen [--foreground]`: sobe `UltronApp`, abre o microfone e escuta.
   - `ultron status`: informa se está ouvindo, qual cérebro e quantas aprovações pendentes.
   - `ultron stop`: encerra com limpeza (cancela turnos, solta microfone).
   - `ultron say "texto"`: envia uma mensagem de texto ao agente (útil para testar).
7. Controle por porta local em loopback com token (reaproveitar o esquema do
   `ultron-bridge` e `approval_server`). Uma única instância por pasta de dados (arquivo de
   trava), para dois processos não escreverem no mesmo `ultron.db`.
8. Resposta falada de cada turno; resumo curto em texto no terminal.
9. Opção de iniciar com o Windows (tarefa agendada ou entrada de inicialização), desligada
   por padrão.

### Fase D: aprovações sem janela
10. Padrão: **negar ações que exigem aprovação (L2) e avisar em voz** ("Preciso da sua
    aprovação, abra o Ultron" ou equivalente). Coerente com "voz nunca aprova".
11. Quando houver terminal em primeiro plano, perguntar `Aprovar? [s/N]`.
12. Notificação do Windows com botões Aprovar e Negar (a decisão continua vindo do humano e
    presa ao hash da chamada). Se a notificação falhar, cair para o item 10.
13. Aprovação por prazo e revogação continuam como na interface.

### Fase E: segurança do modo sem janela
14. Parada de emergência global ativa também aqui (atalho e `ultron stop`).
15. Indicador de que o microfone está aberto: ícone na bandeja e som curto ao ativar.
16. Auditoria igual à do app (`policy-audit.jsonl`), com a origem "voz" registrada.
17. Ruído ou fala de terceiros: a palavra de ativação é a única entrada aceita; um modo
    opcional de "só depois de eu pedir" fica para depois.

## Arquivos críticos

- `crates/ultron-voice` (captura, VAD, palavra de ativação) ou crate nova
- `crates/ultron-app/src/bin/` (novo binário `ultron`)
- `crates/ultron-app/src/app.rs` (`transcribe`, `speak`, aprovações)
- `crates/ultron-app/src/approvals.rs`, `approval_server.rs`
- `apps/desktop/src/services/recorder.ts`, `speech.ts` (referência para portar)

## Verificação

- Testes automáticos: VAD e palavra de ativação com áudios gravados (WAV) e `ScriptedStt`;
  `ultron status` e `stop` contra uma instância em teste; trava de instância única.
- Manual no Windows: `ultron listen`; dizer "Ultron, abre o Bloco de Notas"; dizer algo sem a
  palavra (deve ignorar); pedir ação que exige aprovação (deve avisar e negar ou notificar);
  `ultron stop`; atalho de parada de emergência no meio de um turno.

## Riscos e ressalvas

- Escuta contínua usa CPU e RAM por causa do whisper a cada frase; medir o consumo e permitir
  um modelo menor (`tiny`/`base`) nesse modo.
- O ruído do ambiente e a TV podem acionar o agente; a palavra de ativação reduz isso, mas
  não elimina.
- Privacidade: o áudio é transcrito localmente, mas o texto vai ao provedor do modelo, como
  hoje.
- Sem janela, o usuário perde o contexto visual; o terminal e a fala precisam dizer o que
  foi feito.
- `cpal` e dispositivos de áudio variam por máquina; prever escolha de microfone por
  configuração.
