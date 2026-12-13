//! Escuta contínua sem janela (`ultron listen`): detector de voz por energia,
//! recorte das frases, palavra de ativação e o texto bom de falar.
//!
//! Porta fiel de `apps/desktop/src/services/recorder.ts` e `speech.ts`, para
//! o modo sem interface ouvir e falar do mesmo jeito que o app. Nada aqui
//! abre o microfone: quem captura entrega os blocos de áudio já em mono.

use std::collections::VecDeque;

use crate::AudioClip;

/// Taxa que o whisper.cpp espera.
pub const TARGET_RATE: u32 = 16_000;
/// Silêncio que encerra a frase no modo palavra de ativação.
pub const WAKE_SILENCE_MS: f64 = 700.0;
/// Antes da fala, guarda só um pouco de áudio (o começo da primeira sílaba).
const PRE_ROLL_CHUNKS: usize = 4;
/// Blocos de ~85 ms, como os de 4096 amostras a 48 kHz do `recorder.ts`.
const BLOCKS_PER_SEC: u32 = 12;

/// Detector de voz por energia, com o piso de ruído medido no próprio
/// ambiente: fala é energia bem acima do ruído de fundo.
#[derive(Debug, Clone)]
pub struct VoiceActivity {
    floor: f64,
    speech_ms: f64,
    silence_ms: f64,
    total_ms: f64,
    started: bool,
    end_silence_ms: f64,
    /// Fala contínua mínima para valer (tosse, clique de teclado não valem).
    min_speech_ms: f64,
    /// Frase longa demais: encerra mesmo sem pausa.
    max_ms: f64,
}

impl VoiceActivity {
    pub fn new(end_silence_ms: f64) -> Self {
        Self {
            floor: 0.004,
            speech_ms: 0.0,
            silence_ms: 0.0,
            total_ms: 0.0,
            started: false,
            end_silence_ms,
            min_speech_ms: 180.0,
            max_ms: 30_000.0,
        }
    }

    pub fn started(&self) -> bool {
        self.started
    }

    /// Um bloco de áudio. Devolve `true` quando a frase terminou.
    pub fn feed(&mut self, rms: f64, ms: f64) -> bool {
        let threshold = f64::max(0.012, self.floor * 3.5);
        let loud = rms > threshold;
        if !self.started {
            if loud {
                self.speech_ms += ms;
                if self.speech_ms >= self.min_speech_ms {
                    self.started = true;
                    self.silence_ms = 0.0;
                }
            } else {
                self.speech_ms = 0.0;
                // Ruído de fundo se adapta devagar (ventilador, ar-condicionado).
                self.floor = self.floor * 0.95 + rms * 0.05;
            }
            return false;
        }
        self.total_ms += ms;
        self.silence_ms = if loud { 0.0 } else { self.silence_ms + ms };
        self.silence_ms >= self.end_silence_ms || self.total_ms >= self.max_ms
    }

    /// Pronto para a próxima frase; o piso de ruído aprendido continua.
    pub fn reset(&mut self) {
        self.speech_ms = 0.0;
        self.silence_ms = 0.0;
        self.total_ms = 0.0;
        self.started = false;
    }
}

/// Corta o áudio contínuo do microfone em frases (fala entre silêncios).
#[derive(Debug)]
pub struct Segmenter {
    rate: u32,
    block_len: usize,
    pending: Vec<f32>,
    chunks: VecDeque<Vec<f32>>,
    vad: VoiceActivity,
}

impl Segmenter {
    /// `rate` é a taxa do áudio mono que vai chegar em `push`.
    pub fn new(rate: u32, end_silence_ms: f64) -> Self {
        let rate = rate.max(1);
        Self {
            rate,
            block_len: (rate / BLOCKS_PER_SEC).max(1) as usize,
            pending: Vec::new(),
            chunks: VecDeque::new(),
            vad: VoiceActivity::new(end_silence_ms),
        }
    }

    /// Alguém está falando agora.
    pub fn speaking(&self) -> bool {
        self.vad.started()
    }

    /// Acrescenta áudio mono; devolve as frases que terminaram, já em 16 kHz.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Vec<f32>> {
        let mut done = Vec::new();
        self.pending.extend_from_slice(samples);
        while self.pending.len() >= self.block_len {
            let block: Vec<f32> = self.pending.drain(..self.block_len).collect();
            if let Some(utterance) = self.block(block) {
                done.push(utterance);
            }
        }
        done
    }

    fn block(&mut self, block: Vec<f32>) -> Option<Vec<f32>> {
        let ms = block.len() as f64 / f64::from(self.rate) * 1000.0;
        let ended = self.vad.feed(rms(&block), ms);
        self.chunks.push_back(block);
        if !self.vad.started() {
            while self.chunks.len() > PRE_ROLL_CHUNKS {
                self.chunks.pop_front();
            }
            return None;
        }
        if !ended {
            return None;
        }
        let audio: Vec<f32> = self.chunks.drain(..).flatten().collect();
        self.vad.reset();
        Some(downsample(&audio, self.rate, TARGET_RATE))
    }
}

/// Energia média (RMS) de um bloco.
pub fn rms(block: &[f32]) -> f64 {
    let sum: f64 = block.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum / block.len().max(1) as f64).sqrt()
}

/// Áudio intercalado de vários canais → mono (média dos canais).
pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect()
}

/// Reamostra por média dos vizinhos (só para baixo, como o `recorder.ts`).
pub fn downsample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || from == 0 || to == 0 {
        return input.to_vec();
    }
    let ratio = f64::from(from) / f64::from(to);
    let len = (input.len() as f64 / ratio).floor() as usize;
    (0..len)
        .map(|i| {
            let start = (i as f64 * ratio).floor() as usize;
            let end = input.len().min(((i + 1) as f64 * ratio).floor() as usize);
            if end > start {
                input[start..end].iter().sum::<f32>() / (end - start) as f32
            } else {
                0.0
            }
        })
        .collect()
}

/// Frase do microfone aberto → clipe PCM 16-bit para o STT.
pub fn to_clip(samples: &[f32], rate: u32) -> AudioClip {
    AudioClip {
        samples: samples
            .iter()
            .map(|&s| {
                let s = s.clamp(-1.0, 1.0);
                if s < 0.0 {
                    (s * 32768.0) as i16
                } else {
                    (s * 32767.0) as i16
                }
            })
            .collect(),
        sample_rate_hz: rate,
        is_ambient: true,
    }
}

/// Minúscula e sem acento, um caractere por caractere (os índices batem
/// com o texto original).
fn fold(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        other => other,
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

/// Palavra de ativação: se a frase chama o Ultron, devolve o pedido que vem
/// depois do nome (vazio se só chamou); senão, `None`. O whisper às vezes
/// escreve o nome de outro jeito ("Ultrom", "Ultrão"). Só vale o nome no
/// começo da frase (ou logo depois de "ei", "oi", "olá"): "falei com o
/// Ultron ontem" não é um chamado.
pub fn wake_command(text: &str) -> Option<String> {
    let original: Vec<char> = text.chars().collect();
    let plain: Vec<char> = original.iter().map(|&c| fold(c)).collect();
    let mut i = 0;
    while i < plain.len() && !is_word(plain[i]) {
        i += 1;
    }
    let starts = |at: usize, word: &str| {
        word.chars()
            .enumerate()
            .all(|(k, w)| plain.get(at + k) == Some(&w))
    };
    for greeting in ["ei", "oi", "ola"] {
        let len = greeting.len();
        if starts(i, greeting) && !plain.get(i + len).copied().is_some_and(is_word) {
            let mut j = i + len;
            if plain.get(j) == Some(&',') {
                j += 1;
            }
            let spaces = plain[j..].iter().take_while(|c| c.is_whitespace()).count();
            if spaces > 0 {
                i = j + spaces;
            }
            break;
        }
    }
    if !starts(i, "ul") {
        return None;
    }
    let mut j = i + 2;
    if plain.get(j) == Some(&' ') {
        j += 1;
    }
    if !starts(j, "tr") {
        return None;
    }
    j += 2;
    if !["on", "om", "ao", "an"].iter().any(|end| starts(j, end)) {
        return None;
    }
    j += 2;
    if plain.get(j).copied().is_some_and(is_word) {
        return None;
    }
    let rest: String = original[j..].iter().collect();
    Some(
        rest.trim_start_matches(|c: char| c.is_whitespace() || ",.!?:;-".contains(c))
            .trim()
            .to_owned(),
    )
}

/// Pedido de parar ("para", "pare tudo", "cancela", "silêncio"): a voz pode
/// sempre interromper, nunca aprovar.
pub fn is_stop_command(command: &str) -> bool {
    const FIRST: &[&str] = &[
        "para",
        "pare",
        "parar",
        "cancela",
        "cancele",
        "cancelar",
        "chega",
        "silencio",
        "stop",
        "cala",
        "interrompe",
    ];
    const REST: &[&str] = &[
        "tudo", "agora", "ja", "isso", "por", "favor", "a", "boca", "de", "falar",
    ];
    let words: Vec<String> = command
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.chars().map(fold).collect())
        .collect();
    match words.split_first() {
        Some((first, rest)) => {
            FIRST.contains(&first.as_str())
                && rest.len() <= 3
                && rest.iter().all(|w| REST.contains(&w.as_str()))
        }
        None => false,
    }
}

/// O whisper escreve isto quando não ouviu fala de verdade.
pub fn is_noise_transcript(text: &str) -> bool {
    let t = text.trim();
    t.is_empty()
        || (t.starts_with('[') && t.ends_with(']'))
        || (t.starts_with('(') && t.ends_with(')'))
        || (t.starts_with('*') && t.ends_with('*'))
}

/// Texto do modelo → texto bom de ouvir: sem código, links, marcação de
/// Markdown nem tabelas.
pub fn speakable(text: &str) -> String {
    let text = strip_fences(text);
    let text = text.replace('`', "");
    let text = strip_links(&text);
    let text = strip_urls(&text);
    let mut lines = Vec::new();
    for line in text.lines() {
        if is_table_rule(line) {
            continue;
        }
        let line = strip_line_marks(line)
            .replace("**", "")
            .replace("__", "")
            .replace("~~", "")
            .replace('*', "")
            .replace('|', ", ");
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines.join("\n").trim().to_owned()
}

fn strip_fences(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("```") {
        out.push_str(&rest[..open]);
        out.push_str(" (o código está na tela) ");
        let after = &rest[open + 3..];
        match after.find("```") {
            Some(close) => rest = &after[close + 3..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// `[texto](link)` e `![texto](link)` → texto.
fn strip_links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|c| open + c) else {
            break;
        };
        let Some(end) = rest[close..].find(')').map(|e| close + e) else {
            break;
        };
        let before = &rest[..open];
        out.push_str(before.strip_suffix('!').unwrap_or(before));
        out.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_urls(text: &str) -> String {
    text.lines()
        .map(|line| {
            line.split(' ')
                .filter(|w| !(w.starts_with("http://") || w.starts_with("https://")))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_table_rule(line: &str) -> bool {
    let t = line.trim();
    t.contains('-') && t.chars().all(|c| "-:| \t".contains(c))
}

/// Cabeçalho (`#`), citação (`>`) e marcador de lista no começo da linha.
fn strip_line_marks(line: &str) -> &str {
    let t = line.trim_start();
    let hashes = t.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) && t[hashes..].starts_with(char::is_whitespace) {
        return t[hashes..].trim_start();
    }
    if let Some(quote) = t.strip_prefix('>') {
        return quote.trim_start();
    }
    for bullet in ["- ", "* ", "+ "] {
        if let Some(item) = t.strip_prefix(bullet) {
            return item.trim_start();
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_word_at_the_start_returns_the_request() {
        assert_eq!(
            wake_command("Ultron, abre o bloco de notas.").as_deref(),
            Some("abre o bloco de notas.")
        );
        assert_eq!(
            wake_command("Ultrão abre o Spotify").as_deref(),
            Some("abre o Spotify")
        );
        assert_eq!(wake_command("ultrom!").as_deref(), Some(""));
        assert_eq!(
            wake_command("Ei, Ultron, que horas são?").as_deref(),
            Some("que horas são?")
        );
        assert_eq!(
            wake_command("Olá Ultron tudo bem").as_deref(),
            Some("tudo bem")
        );
        assert_eq!(wake_command("  ...Ul tron, oi").as_deref(), Some("oi"));
    }

    #[test]
    fn name_in_the_middle_or_inside_a_word_is_not_a_call() {
        assert_eq!(wake_command("falei com o Ultron ontem"), None);
        assert_eq!(wake_command("Ultronico é outro nome"), None);
        assert_eq!(wake_command("abre o navegador"), None);
        assert_eq!(wake_command(""), None);
    }

    #[test]
    fn stop_words_stop_but_requests_do_not() {
        assert!(is_stop_command("para"));
        assert!(is_stop_command("Pare tudo agora!"));
        assert!(is_stop_command("silêncio"));
        assert!(is_stop_command("cancela isso"));
        assert!(!is_stop_command("para o Spotify e abre o YouTube"));
        assert!(!is_stop_command("abre o bloco de notas"));
        assert!(!is_stop_command(""));
    }

    #[test]
    fn whisper_markers_count_as_noise() {
        assert!(is_noise_transcript("[BLANK_AUDIO]"));
        assert!(is_noise_transcript(" (música) "));
        assert!(is_noise_transcript(""));
        assert!(!is_noise_transcript("Ultron, abre o Word"));
    }

    #[test]
    fn vad_needs_sustained_speech_then_silence() {
        let mut vad = VoiceActivity::new(900.0);
        // Ruído baixo: nunca começa.
        for _ in 0..20 {
            assert!(!vad.feed(0.002, 85.0));
        }
        assert!(!vad.started());
        // Um estalo curto não vale.
        assert!(!vad.feed(0.2, 85.0));
        assert!(!vad.feed(0.001, 85.0));
        assert!(!vad.started());
        // Fala de verdade (>= 180 ms) começa; 900 ms de silêncio encerra.
        for _ in 0..4 {
            vad.feed(0.2, 85.0);
        }
        assert!(vad.started());
        let ended = (0..11).any(|_| vad.feed(0.001, 85.0));
        assert!(ended);
    }

    #[test]
    fn segmenter_cuts_one_utterance_with_pre_roll_at_16k() {
        let rate = 48_000;
        let mut seg = Segmenter::new(rate, WAKE_SILENCE_MS);
        let block = (rate / BLOCKS_PER_SEC) as usize;
        let quiet = vec![0.001_f32; block * 10];
        let loud: Vec<f32> = (0..block * 6)
            .map(|i| if i % 2 == 0 { 0.3 } else { -0.3 })
            .collect();
        assert!(seg.push(&quiet).is_empty());
        assert!(seg.push(&loud).is_empty());
        assert!(seg.speaking());
        let out = seg.push(&quiet);
        assert_eq!(out.len(), 1);
        // Pré-roll + fala + silêncio até encerrar, a 16 kHz (1/3 de 48 kHz).
        let blocks = out[0].len() / (block / 3);
        assert!((10..=20).contains(&blocks), "{blocks} blocos");
        assert!(!seg.speaking());
    }

    #[test]
    fn downmix_and_downsample_keep_the_expected_lengths() {
        let stereo = [0.5, -0.5, 1.0, 0.0];
        assert_eq!(downmix(&stereo, 2), vec![0.0, 0.5]);
        assert_eq!(downsample(&vec![0.0; 48_000], 48_000, 16_000).len(), 16_000);
        assert_eq!(downsample(&vec![0.0; 441], 44_100, 16_000).len(), 160);
        let clip = to_clip(&[1.0, -1.0, 0.0], 16_000);
        assert_eq!(clip.samples, vec![32767, -32768, 0]);
    }

    #[test]
    fn speakable_drops_code_links_and_markdown() {
        let text = "# Pronto\n\nAbri o **Bloco de Notas**. Veja [o guia](https://x.dev) ou https://y.dev\n\n```rust\nfn main() {}\n```\n- item um\n| a | b |\n|---|---|";
        let out = speakable(text);
        assert!(
            out.starts_with("Pronto\nAbri o Bloco de Notas. Veja o guia ou"),
            "{out}"
        );
        assert!(out.contains("(o código está na tela)"));
        assert!(out.contains("item um"));
        assert!(!out.contains("http") && !out.contains('*') && !out.contains("---"));
        assert!(!out.contains("fn main"));
    }
}
