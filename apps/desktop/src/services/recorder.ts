/**
 * Gravação do Push-to-Talk: microfone → PCM mono → WAV 16 kHz 16-bit em
 * base64, o formato que o STT (whisper.cpp) espera.
 */

const TARGET_RATE = 16_000;

export interface Recording {
  stop(): Promise<string>;
  cancel(): void;
}

export interface ListenOptions {
  /** Chamado quando a pessoa termina de falar (silêncio depois da fala). */
  onUtteranceEnd?: () => void;
  /** Chamado quando a fala começa. */
  onSpeechStart?: () => void;
  /** Silêncio que encerra a frase (padrão 900 ms). */
  silenceMs?: number;
}

/**
 * Detector de voz por energia, com o piso de ruído medido no próprio
 * ambiente: fala é energia bem acima do ruído de fundo.
 */
export class VoiceActivity {
  private floor = 0.004;
  private speechMs = 0;
  private silenceMs = 0;
  private totalMs = 0;
  started = false;

  constructor(
    private readonly endSilenceMs = 900,
    /** Fala contínua mínima para valer (tosse, clique de teclado não valem). */
    private readonly minSpeechMs = 180,
    /** Frase longa demais: encerra mesmo sem pausa. */
    private readonly maxMs = 30_000,
  ) {}

  /** Um bloco de áudio. Devolve `true` quando a frase terminou. */
  feed(rms: number, ms: number): boolean {
    const threshold = Math.max(0.012, this.floor * 3.5);
    const loud = rms > threshold;
    if (!this.started) {
      if (loud) {
        this.speechMs += ms;
        if (this.speechMs >= this.minSpeechMs) {
          this.started = true;
          this.silenceMs = 0;
        }
      } else {
        this.speechMs = 0;
        // Ruído de fundo se adapta devagar (ventilador, ar-condicionado).
        this.floor = this.floor * 0.95 + rms * 0.05;
      }
      return false;
    }
    this.totalMs += ms;
    this.silenceMs = loud ? 0 : this.silenceMs + ms;
    return this.silenceMs >= this.endSilenceMs || this.totalMs >= this.maxMs;
  }
}

/** Antes da fala, guarda só um pouco de áudio (o começo da primeira sílaba). */
const PRE_ROLL_CHUNKS = 4;

export async function startRecording(options: ListenOptions = {}): Promise<Recording> {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true },
  });
  const ctx = new AudioContext();
  const source = ctx.createMediaStreamSource(stream);
  const processor = ctx.createScriptProcessor(4096, 1, 1);
  const chunks: Float32Array[] = [];
  const vad = options.onUtteranceEnd ? new VoiceActivity(options.silenceMs) : null;
  let ended = false;
  processor.onaudioprocess = (e) => {
    const data = new Float32Array(e.inputBuffer.getChannelData(0));
    if (!vad) {
      chunks.push(data);
      return;
    }
    if (ended) return;
    let sum = 0;
    for (let i = 0; i < data.length; i++) sum += data[i] * data[i];
    const rms = Math.sqrt(sum / Math.max(1, data.length));
    const wasStarted = vad.started;
    const done = vad.feed(rms, (data.length / ctx.sampleRate) * 1000);
    chunks.push(data);
    if (!vad.started && chunks.length > PRE_ROLL_CHUNKS) chunks.shift();
    if (!wasStarted && vad.started) options.onSpeechStart?.();
    if (done) {
      ended = true;
      options.onUtteranceEnd?.();
    }
  };
  source.connect(processor);
  processor.connect(ctx.destination);

  const release = () => {
    processor.disconnect();
    source.disconnect();
    stream.getTracks().forEach((t) => t.stop());
    void ctx.close();
  };

  return {
    async stop() {
      const rate = ctx.sampleRate;
      release();
      return encodeWavBase64(downsample(concat(chunks), rate, TARGET_RATE), TARGET_RATE);
    },
    cancel: release,
  };
}

function concat(chunks: Float32Array[]): Float32Array {
  const out = new Float32Array(chunks.reduce((n, c) => n + c.length, 0));
  let offset = 0;
  for (const c of chunks) {
    out.set(c, offset);
    offset += c.length;
  }
  return out;
}

export function downsample(input: Float32Array, from: number, to: number): Float32Array {
  if (from === to) return input;
  const ratio = from / to;
  const out = new Float32Array(Math.floor(input.length / ratio));
  for (let i = 0; i < out.length; i++) {
    const start = Math.floor(i * ratio);
    const end = Math.min(input.length, Math.floor((i + 1) * ratio));
    let sum = 0;
    for (let j = start; j < end; j++) sum += input[j];
    out[i] = end > start ? sum / (end - start) : 0;
  }
  return out;
}

export function encodeWavBase64(samples: Float32Array, rate: number): string {
  const buffer = new ArrayBuffer(44 + samples.length * 2);
  const view = new DataView(buffer);
  const write = (offset: number, text: string) => {
    for (let i = 0; i < text.length; i++) view.setUint8(offset + i, text.charCodeAt(i));
  };
  write(0, 'RIFF');
  view.setUint32(4, 36 + samples.length * 2, true);
  write(8, 'WAVEfmt ');
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  write(36, 'data');
  view.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i++) {
    const s = Math.max(-1, Math.min(1, samples[i]));
    view.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
  }
  const bytes = new Uint8Array(buffer);
  let binary = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}
