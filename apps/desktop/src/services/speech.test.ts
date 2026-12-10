import { describe, expect, it } from 'bun:test';

import { SentenceStream, speakable, wakeCommand } from './speech';

describe('speakable', () => {
  it('remove marcação e código', () => {
    expect(speakable('**Pronto!** Abri o `notepad`.')).toBe('Pronto! Abri o notepad.');
    expect(speakable('## Título\n- item um\n- item dois')).toBe('Título\nitem um\nitem dois');
    expect(speakable('Veja [a doc](https://x.y) em https://a.b/c')).toBe('Veja a doc em');
    expect(speakable('Assim:\n```js\nfoo()\n```\nfeito')).toContain('o código está na tela');
  });
});

describe('SentenceStream', () => {
  it('fala cada frase assim que ela fecha', () => {
    const s = new SentenceStream();
    expect(s.push('Abri o Bloco de No')).toEqual([]);
    expect(s.push('tas para você. Agora vou dig')).toEqual(['Abri o Bloco de Notas para você.']);
    expect(s.push('itar o texto')).toEqual([]);
    expect(s.flush()).toEqual(['Agora vou digitar o texto']);
    expect(s.flush()).toEqual([]);
  });

  it('segura frases curtas e números de lista', () => {
    const s = new SentenceStream();
    expect(s.push('Ok. 1. Primeiro passo feito com sucesso. ')).toEqual([
      'Ok. 1. Primeiro passo feito com sucesso.',
    ]);
  });

  it('não fala dentro de um bloco de código aberto', () => {
    const s = new SentenceStream();
    expect(s.push('Use isto:\n```\nlinha. outra. ')).toEqual(['Use isto:']);
    expect(s.push('\n```\nFeito agora mesmo. ')).toEqual(['(o código está na tela)', 'Feito agora mesmo.']);
  });
});

describe('wakeCommand', () => {
  it('reconhece o chamado e separa o pedido', () => {
    expect(wakeCommand('Ultron, abre o bloco de notas.')).toBe('abre o bloco de notas.');
    expect(wakeCommand('Ei Ultron que horas são?')).toBe('que horas são?');
    expect(wakeCommand('Ultrom!')).toBe('');
    expect(wakeCommand('ultrão, toca uma música')).toBe('toca uma música');
  });

  it('ignora o resto da conversa da sala', () => {
    expect(wakeCommand('falei com o Ultron ontem')).toBeNull();
    expect(wakeCommand('outro dia eu fui lá')).toBeNull();
    expect(wakeCommand('Ultronizar')).toBeNull();
    expect(wakeCommand('')).toBeNull();
  });
});
