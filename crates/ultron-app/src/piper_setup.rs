//! Voz natural opcional: o Ultron baixa sozinho o Piper (síntese de voz
//! neural que roda no computador) e uma voz em português.
//!
//! - Voz: do repositório `rhasspy/piper-voices` no Hugging Face, conferida
//!   pelo SHA-256 que o servidor informa. O `.onnx.json` ao lado descreve o
//!   modelo e precisa ser JSON válido.
//! - Programa (Windows x64): o `piper_windows_amd64.zip` da versão
//!   2023.11.14-2, conferido por um SHA-256 fixo no código e aberto com o
//!   `tar` do próprio Windows. Linux e macOS usam o `piper` instalado pelo
//!   sistema (`pip install piper-tts`).
//!
//! Tudo fica em `voice/` nos dados do app; nenhum texto sai do computador ao
//! falar.

use std::path::{Path, PathBuf};

use crate::voice_setup::{Progress, client, download, voice_dir};

pub const DEFAULT_VOICE: &str = "pt_BR-faber-medium";
/// Revisão `v1.0.0` das vozes, a que combina com o Piper 2023.11.14-2: o
/// `main` de hoje descreve fonemas de mais de um caractere (`aɪ`) e esse
/// Piper se recusa a abrir a voz.
pub const DEFAULT_VOICE_BASE_URL: &str =
    "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0";
const WINDOWS_ZIP_URL: &str =
    "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip";
const WINDOWS_ZIP_SHA256: &str = "f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea";

/// De onde baixar (trocável nos testes).
#[derive(Debug, Clone)]
pub struct Sources {
    pub voice_base_url: String,
    pub program_url: String,
    pub program_sha256: Option<String>,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            voice_base_url: DEFAULT_VOICE_BASE_URL.to_owned(),
            program_url: WINDOWS_ZIP_URL.to_owned(),
            program_sha256: Some(WINDOWS_ZIP_SHA256.to_owned()),
        }
    }
}

/// Dá para o Ultron instalar o programa sozinho (Windows x64) ou já existe
/// um `piper` no sistema?
pub fn can_install() -> bool {
    cfg!(all(windows, target_arch = "x86_64")) || crate::which("piper").is_some()
}

/// Pasta de dados para o Piper. No Windows o Piper falha quando o modelo ou o
/// `espeak-ng-data` estão num caminho com acento (um usuário "Usuário"); nesse
/// caso tudo vai para uma pasta só com ASCII, como `C:\Users\Public\Ultron`.
pub fn safe_data_dir(data_dir: &Path) -> PathBuf {
    let shared = ["PUBLIC", "ProgramData"]
        .iter()
        .filter_map(|var| std::env::var_os(var))
        .map(|base| PathBuf::from(base).join("Ultron"));
    ascii_dir(data_dir, shared)
}

/// A primeira pasta cujo caminho é só ASCII; sem nenhuma, a própria.
fn ascii_dir(own: &Path, fallbacks: impl IntoIterator<Item = PathBuf>) -> PathBuf {
    std::iter::once(own.to_path_buf())
        .chain(fallbacks)
        .find(|p| p.to_str().is_some_and(str::is_ascii))
        .unwrap_or_else(|| own.to_path_buf())
}

fn program_dir(data_dir: &Path) -> PathBuf {
    voice_dir(data_dir).join("piper")
}

pub fn voice_path(data_dir: &Path, voice: &str) -> PathBuf {
    voice_dir(data_dir)
        .join("piper-voices")
        .join(format!("{voice}.onnx"))
}

/// `pt_BR-faber-medium` → `pt/pt_BR/faber/medium`. Só aceita o formato do
/// repositório (idioma_REGIÃO-nome-qualidade): nada de `/` ou `..` no nome.
fn voice_remote_dir(voice: &str) -> Option<String> {
    let mut parts = voice.split('-');
    let (locale, name, quality) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let (lang, region) = locale.split_once('_')?;
    let ascii = |s: &str, ok: fn(char) -> bool| !s.is_empty() && s.chars().all(ok);
    let valid = ascii(lang, |c| c.is_ascii_lowercase())
        && ascii(region, |c| c.is_ascii_uppercase())
        && ascii(name, |c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'
        })
        && matches!(quality, "x_low" | "low" | "medium" | "high");
    valid.then(|| format!("{lang}/{locale}/{name}/{quality}"))
}

fn program_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["piper.exe"]
    } else {
        &["piper"]
    }
}

/// O `piper` baixado pelo Ultron, ou o do sistema.
pub fn find_program(data_dir: &Path) -> Option<PathBuf> {
    search(&program_dir(data_dir), 3).or_else(|| crate::which("piper"))
}

fn search(dir: &Path, depth: usize) -> Option<PathBuf> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    for name in program_names() {
        if let Some(p) = entries
            .iter()
            .find(|p| p.is_file() && p.file_name().is_some_and(|n| n == *name))
        {
            return Some(p.clone());
        }
    }
    if depth == 0 {
        return None;
    }
    entries
        .iter()
        .filter(|p| p.is_dir())
        .find_map(|p| search(p, depth - 1))
}

/// Programa e voz já instalados: dá para falar sem baixar nada?
pub fn ready(data_dir: &Path, voice: &str) -> Option<(PathBuf, PathBuf)> {
    let model = voice_path(data_dir, voice);
    (model.is_file() && model.with_extension("onnx.json").is_file())
        .then(|| find_program(data_dir).map(|program| (program, model)))
        .flatten()
}

/// Instala o que falta (voz e, no Windows, o programa).
pub async fn install(
    data_dir: &Path,
    voice: &str,
    sources: &Sources,
    progress: impl Fn(Progress) + Send + Sync,
) -> Result<(), String> {
    let remote = voice_remote_dir(voice)
        .ok_or_else(|| format!("voz desconhecida: {voice} (use o formato pt_BR-faber-medium)"))?;
    let client = client()?;
    let model = voice_path(data_dir, voice);
    if !model.is_file() {
        let url = format!(
            "{}/{remote}/{voice}.onnx",
            sources.voice_base_url.trim_end_matches('/')
        );
        // O Hugging Face informa o SHA-256 dos arquivos grandes no cabeçalho.
        let expected = client
            .head(&url)
            .send()
            .await
            .ok()
            .and_then(|r| {
                r.headers()
                    .get("x-linked-etag")
                    .and_then(|v| v.to_str().ok())
                    .map(|v| v.trim_matches('"').to_lowercase())
            })
            .filter(|v| v.len() == 64 && v.chars().all(|c| c.is_ascii_hexdigit()));
        download(
            &client,
            &url,
            &model,
            expected.as_deref(),
            "voice",
            &progress,
        )
        .await?;
    }
    let config = model.with_extension("onnx.json");
    if !config.is_file() {
        let url = format!(
            "{}/{remote}/{voice}.onnx.json",
            sources.voice_base_url.trim_end_matches('/')
        );
        download(&client, &url, &config, None, "voice", &progress).await?;
        let valid = std::fs::read(&config)
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .is_some_and(|v| v.is_object());
        if !valid {
            let _ = std::fs::remove_file(&config);
            return Err(String::from("a descrição da voz baixada não é válida"));
        }
    }
    if find_program(data_dir).is_some() {
        return Ok(());
    }
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err(String::from(
            "voz baixada; falta o programa piper: rode `pip install piper-tts` e reabra o Ultron",
        ));
    }
    let dir = program_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip = dir.join("piper_windows_amd64.zip");
    download(
        &client,
        &sources.program_url,
        &zip,
        sources.program_sha256.as_deref(),
        "program",
        &progress,
    )
    .await?;
    // `tar` vem no Windows 10 (1803) em diante e abre .zip.
    let status = crate::process::quiet(
        std::process::Command::new("tar")
            .arg("-xf")
            .arg(&zip)
            .arg("-C")
            .arg(&dir),
    )
    .status()
    .map_err(|e| format!("tar: {e}"))?;
    let _ = std::fs::remove_file(&zip);
    if !status.success() {
        return Err(String::from("não deu para abrir o pacote do Piper"));
    }
    find_program(data_dir).ok_or_else(|| String::from("o pacote do Piper veio sem o piper.exe"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_names_map_to_the_repository_layout() {
        assert_eq!(
            voice_remote_dir("pt_BR-faber-medium").as_deref(),
            Some("pt/pt_BR/faber/medium")
        );
        assert_eq!(
            voice_remote_dir("pt_BR-edresson-low").as_deref(),
            Some("pt/pt_BR/edresson/low")
        );
    }

    #[test]
    fn voice_names_cannot_escape_the_voices_folder() {
        for bad in [
            "",
            "../x-y-medium",
            "pt_BR-fa/ber-medium",
            "pt_BR-faber-medium-extra",
            "pt_BR-faber-enorme",
            "pt-faber-medium",
            "PT_br-faber-medium",
            "pt_BR-..-medium",
        ] {
            assert!(voice_remote_dir(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn ready_needs_the_voice_its_description_and_the_program() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ready(dir.path(), DEFAULT_VOICE).is_none());

        let model = voice_path(dir.path(), DEFAULT_VOICE);
        std::fs::create_dir_all(model.parent().unwrap()).unwrap();
        std::fs::write(&model, b"onnx").unwrap();
        // Sem a descrição ao lado, o Piper não abre a voz.
        assert!(ready(dir.path(), DEFAULT_VOICE).is_none());
        std::fs::write(model.with_extension("onnx.json"), b"{}").unwrap();

        let release = program_dir(dir.path()).join("piper");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::write(release.join(program_names()[0]), b"").unwrap();
        let (program, found_model) = ready(dir.path(), DEFAULT_VOICE).unwrap();
        assert_eq!(program, release.join(program_names()[0]));
        assert_eq!(found_model, model);
    }

    #[test]
    fn accented_data_folders_move_the_piper_files_to_an_ascii_path() {
        let own = Path::new("C:/Users/Usuário/AppData/app");
        let shared = PathBuf::from("C:/Users/Public/Ultron");
        assert_eq!(ascii_dir(own, [shared.clone()]), shared);
        // Já em ASCII, fica onde está.
        let plain = Path::new("C:/Users/ana/app");
        assert_eq!(ascii_dir(plain, [shared]), plain);
        // Sem alternativa em ASCII, tenta a própria pasta.
        assert_eq!(ascii_dir(own, [PathBuf::from("C:/Usuário")]), own);
    }

    #[test]
    fn the_description_file_sits_next_to_the_voice() {
        let model = voice_path(Path::new("dados"), DEFAULT_VOICE);
        assert_eq!(
            model.with_extension("onnx.json").file_name().unwrap(),
            "pt_BR-faber-medium.onnx.json"
        );
    }
}
