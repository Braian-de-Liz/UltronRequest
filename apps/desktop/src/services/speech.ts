/**
 * Fala fluida: o texto da resposta vira frases faladas enquanto ainda chega,
 * sem esperar o turno acabar, e sem ler marcação (asteriscos, código, links).
 */

/** Texto do modelo → texto bom de ouvir. */
export function speakable(text: string): string {
  return (
    text
      // Blocos de código não se leem em voz alta.
      .replace(/```[\s\S]*?(```|$)/g, ' (o código está na tela) ')
      .replace(/`([^`]*)`/g, '$1')
      // [texto](link) → texto; links soltos somem.
      .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
      .replace(/https?:\/\/\S+/g, '')
      // Cabeçalhos, ênfase, citações, marcadores de lista e tabelas.
      .replace(/^\s{0,3}#{1,6}\s+/gm, '')
      .replace(/(\*\*|__|\*|_|~~)(?=\S)([^*_~]*?\S)\1/g, '$2')
      .replace(/^\s*>\s?/gm, '')
      .replace(/^\s*[-*+]\s+/gm, '')
      .replace(/^\s*\|?[-:\s|]+\|?\s*$/gm, '')
      .replace(/\|/g, ', ')
      .replace(/[ \t]+/g, ' ')
      .replace(/\s*\n\s*/g, '\n')
      .trim()
  );
}

const MIN_SENTENCE = 12;

/**
 * Recebe o texto aos pedaços e devolve as frases completas assim que fecham.
 * Um bloco de código aberto segura a fala até fechar.
 */
export class SentenceStream {
  private buffer = '';

  /** Acrescenta texto; devolve as frases prontas para falar. */
  push(delta: string): string[] {
    this.buffer += delta;
    const out: string[] = [];
    for (;;) {
      // Código ainda aberto: só o que vem antes dele pode ser falado.
      const fences = this.buffer.match(/```/g)?.length ?? 0;
      const open = fences % 2 === 1 ? this.buffer.lastIndexOf('```') : this.buffer.length;
      const cut = findBoundary(this.buffer.slice(0, open));
      if (cut < 0) break;
      const sentence = speakable(this.buffer.slice(0, cut));
      this.buffer = this.buffer.slice(cut);
      if (sentence) out.push(sentence);
    }
    return out;
  }

  /** Fim do turno: o que sobrou vira a última frase. */
  flush(): string[] {
    const rest = speakable(this.buffer);
    this.buffer = '';
    return rest ? [rest] : [];
  }

  /** Algo já foi recebido desde o último `reset`. */
  get pending(): boolean {
    return this.buffer.length > 0;
  }

  reset(): void {
    this.buffer = '';
  }
}

/** Fim da primeira frase com tamanho bom de falar, ou -1. */
function findBoundary(text: string): number {
  const re = /([.!?…:;]+)(\s+)|\n{1,}/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) {
    const end = m.index + m[0].length;
    const before = text.slice(0, m.index).trim();
    // Pausa dentro de um bloco de código não encerra frase.
    if ((before.match(/```/g)?.length ?? 0) % 2 === 1) continue;
    // "Dr." "1." e frases curtas demais esperam a próxima pausa.
    if (before.length < MIN_SENTENCE && !m[0].includes('\n')) continue;
    if (/\b\d$/.test(before) && m[1] === '.') continue;
    if (before.length === 0) continue;
    return end;
  }
  return -1;
}

/**
 * Palavra de ativação: se a frase chama o Ultron, devolve o pedido que vem
 * depois do nome (vazio se só chamou); senão, `null`. O whisper às vezes
 * escreve o nome de outro jeito ("Ultrom", "Ultrão").
 */
export function wakeCommand(text: string): string | null {
  const plain = text.normalize('NFD').replace(/[̀-ͯ]/g, '');
  const match = /(^|[^a-z0-9])(ei,?\s+|oi,?\s+|ola,?\s+)?ul\s?tr(on|om|ao|an)(?![a-z0-9])/i.exec(plain);
  if (!match) return null;
  // Só vale o nome no começo da frase (ou logo depois de "ei"/"oi"):
  // "falei com o ultron ontem" não é um chamado.
  const before = plain.slice(0, match.index + match[1].length).trim();
  if (before.length > 0) return null;
  const rest = text.slice(match.index + match[0].length);
  return rest.replace(/^[\s,.!?:;-]+/, '').trim();
}
