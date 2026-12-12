//! Voz sem instalação manual: na primeira vez, o Ultron baixa sozinho o
//! modelo de transcrição (whisper.cpp, multilíngue, roda no computador) e,
//! no Windows, o próprio programa `whisper-cli`.
//!
//! - Modelo: do repositório oficial do whisper.cpp no Hugging Face, conferido
//!   pelo SHA-256 que o servidor informa e pelo cabeçalho GGML.
//! - Programa (Windows x64): o `whisper-bin-x64.zip` da última versão do
//!   whisper.cpp no GitHub, conferido pelo SHA-256 da API quando houver,
//!   aberto com o `tar` do próprio Windows.
//! - Linux e macOS não têm binário oficial: o Ultron baixa o modelo e usa o
//!   `whisper-cli` instalado pelo gerenciador de pacotes.
//!
//! Tudo fica em `voice/` nos dados do app; nada sai do computador ao
//! transcrever.

use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// Modelo padrão: rápido no processador e bom em português.
pub const DEFAULT_MODEL: &str = "base";
pub const MODELS: &[&str] = &["tiny", "base", "small", "medium"];
pub const DEFAULT_MODEL_BASE_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";
pub const GITHUB_RELEASE_API: &str =
    "https://api.github.com/repos/ggml-org/whisper.cpp/releases/latest";
/// Versão conhecida, se a API do GitHub não responder.
pub const PINNED_WINDOWS_ZIP: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/v1.7.6/whisper-bin-x64.zip";
const WINDOWS_ASSET: &str = "whisper-bin-x64.zip";
/// Modelos GGML começam com este número mágico (`ggml` em little-endian).
const GGML_MAGIC: &[u8; 4] = b"lmgg";

/// Andamento da instalação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// `model` ou `program`.
    pub stage: &'static str,
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// De onde baixar (trocável nos testes).
#[derive(Debug, Clone)]
pub struct Sources {
    pub model_base_url: String,
    pub release_api: String,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            model_base_url: DEFAULT_MODEL_BASE_URL.to_owned(),
            release_api: GITHUB_RELEASE_API.to_owned(),
        }
    }
}

pub fn voice_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("voice")
}

pub fn model_path(data_dir: &Path, model: &str) -> PathBuf {
    voice_dir(data_dir)
        .join("models")
        .join(format!("ggml-{model}.bin"))
}

/// O maior modelo já baixado.
pub fn installed_model(data_dir: &Path) -> Option<PathBuf> {
    MODELS
        .iter()
        .rev()
        .map(|m| model_path(data_dir, m))
        .find(|p| p.is_file())
}

fn cli_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["whisper-cli.exe", "main.exe"]
    } else {
        &["whisper-cli"]
    }
}

/// O `whisper-cli` baixado pelo Ultron, ou o do sistema.
pub fn find_cli(data_dir: &Path) -> Option<PathBuf> {
    let root = voice_dir(data_dir).join("whisper");
    if let Some(found) = search(&root, 3) {
        return Some(found);
    }
    crate::which("whisper-cli")
}

fn search(dir: &Path, depth: usize) -> Option<PathBuf> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .collect();
    for name in cli_names() {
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

/// Comando de transcrição em português. O `--prompt` puxa a grafia do nome
/// do Ultron (sem ele, o modelo escreve "outro", "ultrom"...).
pub fn stt_command(cli: &Path, model: &Path) -> Vec<String> {
    vec![
        cli.to_string_lossy().into_owned(),
        "-m".into(),
        model.to_string_lossy().into_owned(),
        "-l".into(),
        "pt".into(),
        "-nt".into(),
        "--prompt".into(),
        "Ultron.".into(),
        "-f".into(),
        "{input}".into(),
    ]
}

/// Já dá para transcrever sem baixar nada?
pub fn ready_command(data_dir: &Path) -> Option<Vec<String>> {
    Some(stt_command(
        &find_cli(data_dir)?,
        &installed_model(data_dir)?,
    ))
}

pub(crate) fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("ultron-voice-setup")
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())
}

/// Instala o que falta e devolve o comando de transcrição.
pub async fn install(
    data_dir: &Path,
    model: &str,
    sources: &Sources,
    progress: impl Fn(Progress) + Send + Sync,
) -> Result<Vec<String>, String> {
    if !MODELS.contains(&model) {
        return Err(format!(
            "modelo desconhecido: {model} (use {})",
            MODELS.join(", ")
        ));
    }
    let client = client()?;
    let model_file = model_path(data_dir, model);
    if !model_file.is_file() {
        download_model(&client, sources, model, &model_file, &progress).await?;
    }
    let cli = match find_cli(data_dir) {
        Some(cli) => cli,
        None if cfg!(all(windows, target_arch = "x86_64")) => {
            download_windows_cli(&client, sources, data_dir, &progress).await?;
            find_cli(data_dir)
                .ok_or_else(|| String::from("o pacote do whisper.cpp veio sem o whisper-cli.exe"))?
        }
        None => {
            return Err(String::from(if cfg!(target_os = "macos") {
                "modelo baixado; falta o programa: rode `brew install whisper-cpp` e reabra o Ultron"
            } else {
                "modelo baixado; falta o programa whisper-cli (pacote whisper.cpp da sua \
                 distribuição, ou compile o whisper.cpp) e reabra o Ultron"
            }));
        }
    };
    Ok(stt_command(&cli, &model_file))
}

async fn download_model(
    client: &reqwest::Client,
    sources: &Sources,
    model: &str,
    dest: &Path,
    progress: &(impl Fn(Progress) + Send + Sync),
) -> Result<(), String> {
    let url = format!(
        "{}/ggml-{model}.bin",
        sources.model_base_url.trim_end_matches('/')
    );
    // O Hugging Face informa o SHA-256 no cabeçalho antes do redirecionamento.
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
    download(client, &url, dest, expected.as_deref(), "model", progress).await?;
    let mut magic = [0u8; 4];
    let ok = std::fs::File::open(dest)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut magic))
        .is_ok()
        && &magic == GGML_MAGIC;
    if !ok {
        let _ = std::fs::remove_file(dest);
        return Err(String::from(
            "o arquivo baixado não é um modelo do whisper.cpp",
        ));
    }
    Ok(())
}

async fn download_windows_cli(
    client: &reqwest::Client,
    sources: &Sources,
    data_dir: &Path,
    progress: &(impl Fn(Progress) + Send + Sync),
) -> Result<(), String> {
    let (url, sha) = latest_windows_asset(client, &sources.release_api)
        .await
        .unwrap_or_else(|| (PINNED_WINDOWS_ZIP.to_owned(), None));
    let dir = voice_dir(data_dir).join("whisper");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip = dir.join(WINDOWS_ASSET);
    download(client, &url, &zip, sha.as_deref(), "program", progress).await?;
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
        return Err(String::from("não deu para abrir o pacote do whisper.cpp"));
    }
    Ok(())
}

/// URL e SHA-256 do pacote Windows na última versão.
async fn latest_windows_asset(
    client: &reqwest::Client,
    api: &str,
) -> Option<(String, Option<String>)> {
    let release: serde_json::Value = client
        .get(api)
        .header("accept", "application/vnd.github+json")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    let asset = release
        .get("assets")?
        .as_array()?
        .iter()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(WINDOWS_ASSET))?;
    let url = asset.get("browser_download_url")?.as_str()?.to_owned();
    let sha = asset
        .get("digest")
        .and_then(|d| d.as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(str::to_lowercase);
    Some((url, sha))
}

pub(crate) async fn download(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_sha256: Option<&str>,
    stage: &'static str,
    progress: &(impl Fn(Progress) + Send + Sync),
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("download de {url}: {e}"))?;
    let total = response.content_length();
    let part = dest.with_extension("part");
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let mut last_reported = 0u64;
    let mut stream = response.bytes_stream();
    progress(Progress {
        stage,
        downloaded: 0,
        total,
    });
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("download interrompido: {e}"))?;
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        // Avisa a cada ~1 MB.
        if downloaded - last_reported >= 1 << 20 {
            last_reported = downloaded;
            progress(Progress {
                stage,
                downloaded,
                total,
            });
        }
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);
    if let Some(expected) = expected_sha256 {
        let actual: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if actual != expected {
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "o arquivo baixado não confere (SHA-256 {actual}, esperado {expected})"
            ));
        }
    }
    std::fs::rename(&part, dest).map_err(|e| e.to_string())?;
    progress(Progress {
        stage,
        downloaded,
        total: Some(downloaded),
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_biggest_downloaded_model() {
        let dir = tempfile::tempdir().unwrap();
        assert!(installed_model(dir.path()).is_none());
        for m in ["base", "small"] {
            let p = model_path(dir.path(), m);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"lmgg").unwrap();
        }
        assert_eq!(
            installed_model(dir.path()).unwrap(),
            model_path(dir.path(), "small")
        );
    }

    #[test]
    fn finds_the_downloaded_program_in_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        let release = voice_dir(dir.path()).join("whisper").join("Release");
        std::fs::create_dir_all(&release).unwrap();
        let name = cli_names()[0];
        std::fs::write(release.join(name), b"").unwrap();
        assert_eq!(
            search(&voice_dir(dir.path()).join("whisper"), 3).unwrap(),
            release.join(name)
        );
    }
}
