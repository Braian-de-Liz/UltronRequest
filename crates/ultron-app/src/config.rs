//! Configuração do app: `config.json` na pasta de dados, com variáveis de
//! ambiente por cima. Nenhum segredo fica no arquivo: a chave de API é lida
//! da variável indicada em `api_key_env`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ultron_security::AutonomyProfile;

/// Modelo padrão do motor Nativo quando só a chave da Anthropic existe.
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-5-5";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    /// Nome do projeto (aparece na auditoria e no MCP).
    pub project_name: String,
    /// Pasta de trabalho: onde os agentes começam e de onde partem caminhos
    /// relativos. Padrão: a pasta pessoal. Não limita os arquivos: o Ultron
    /// mexe em toda a pasta pessoal e nas `extra_folders`.
    pub project_root: Option<PathBuf>,
    /// Pastas liberadas além da pessoal (outro disco, por exemplo).
    pub extra_folders: Vec<PathBuf>,
    pub profile: AutonomyProfile,
    /// Vault Markdown (Obsidian) indexado na memória.
    pub vault_root: Option<PathBuf>,
    pub claude: ClaudeSettings,
    pub kiro: KiroSettings,
    pub antigravity: AntigravitySettings,
    pub native: Option<NativeSettings>,
    pub voice: VoiceSettings,
    /// Servidores MCP externos (Gmail, GitHub, Spotify...) ligados ao
    /// próprio Ultron: as ferramentas deles valem para todos os cérebros.
    pub mcp_servers: Vec<McpServerSettings>,
    /// Atalho global que chama o Ultron de qualquer lugar (app desktop).
    /// Vazio desliga. `ULTRON_HOTKEY` substitui.
    pub hotkey: String,
    /// Atalho global da parada de emergência: cancela os turnos, nega as
    /// aprovações pendentes e bloqueia o teclado e o mouse do Ultron até a
    /// próxima mensagem. Vazio desliga. `ULTRON_EMERGENCY_HOTKEY` substitui.
    pub emergency_hotkey: String,
    /// Segundos de conversa parada até o Ultron gravar o resumo dela na
    /// memória. `0` desliga. `ULTRON_MEMORY_IDLE_SECS` substitui.
    pub memory_idle_secs: u64,
    /// Operador do computador (janelas, teclado).
    pub desktop: DesktopSettings,
}

/// Ajustes do operador do computador.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DesktopSettings {
    /// Programas (nome do executável, sem `.exe`) em que digitar ou teclar
    /// sempre pede aprovação, sem aprovação por prazo: gerenciadores de
    /// senha, telas de login e de elevação. Substitui a lista padrão; terminais,
    /// a caixa Executar e programas como administrador pedem sempre, fora
    /// desta lista.
    pub sensitive_apps: Vec<String>,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            sensitive_apps: crate::input_policy::DEFAULT_SENSITIVE_APPS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        }
    }
}

/// Atalho global padrão: Win+Alt+U.
pub const DEFAULT_HOTKEY: &str = "Super+Alt+U";

/// Atalho global padrão da parada de emergência: Ctrl+Alt+Pause.
pub const DEFAULT_EMERGENCY_HOTKEY: &str = "Ctrl+Alt+Pause";

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            project_name: String::from("default"),
            project_root: None,
            extra_folders: Vec::new(),
            profile: AutonomyProfile::Assisted,
            vault_root: None,
            claude: ClaudeSettings::default(),
            kiro: KiroSettings::default(),
            antigravity: AntigravitySettings::default(),
            native: None,
            voice: VoiceSettings::default(),
            hotkey: String::from(DEFAULT_HOTKEY),
            emergency_hotkey: String::from(DEFAULT_EMERGENCY_HOTKEY),
            mcp_servers: Vec::new(),
            memory_idle_secs: crate::recall::DEFAULT_IDLE.as_secs(),
            desktop: DesktopSettings::default(),
        }
    }
}

/// Um servidor MCP externo. Por `command` (stdio, processo local, como
/// `npx -y @modelcontextprotocol/server-github`) ou por `url` (HTTP).
/// Valores de `env` e `headers` aceitam `${VARIAVEL}` do ambiente, para o
/// token não ficar no `config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McpServerSettings {
    /// Nome curto (letras, números, `-`, `_`): entra no nome das ferramentas.
    pub name: String,
    pub enabled: bool,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: std::collections::BTreeMap<String, String>,
    pub url: Option<String>,
    pub headers: std::collections::BTreeMap<String, String>,
    /// Ferramentas só de leitura deste servidor que podem rodar sem pedir
    /// aprovação (ficam auditadas). As outras sempre pedem.
    pub allow: Vec<String>,
}

impl Default for McpServerSettings {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            command: None,
            args: Vec::new(),
            env: std::collections::BTreeMap::new(),
            url: None,
            headers: std::collections::BTreeMap::new(),
            allow: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClaudeSettings {
    pub enabled: bool,
    /// Binário do Claude Code. Padrão: `claude` no PATH.
    pub executable: Option<PathBuf>,
    /// Binário `ultron-hook`. Padrão: ao lado do executável do app.
    pub hook_executable: Option<PathBuf>,
    /// Expor a memória do Ultron ao Claude Code por MCP.
    pub mcp: bool,
    /// Tempo máximo de um turno, em segundos.
    pub turn_timeout_secs: u64,
    /// Variáveis extras do processo (não coloque segredos aqui).
    pub env: std::collections::BTreeMap<String, String>,
}

impl Default for ClaudeSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            executable: None,
            hook_executable: None,
            mcp: true,
            turn_timeout_secs: 600,
            env: std::collections::BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KiroSettings {
    pub enabled: bool,
    pub binary: Option<PathBuf>,
    /// Argumentos do processo. Vazio: `acp`.
    pub args: Vec<String>,
}

/// Antigravity CLI (`agy acp`, versão 1.5 ou mais nova).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AntigravitySettings {
    pub enabled: bool,
    /// Binário. Padrão: `agy` no PATH.
    pub binary: Option<PathBuf>,
    /// Argumentos do processo. Vazio: `acp`.
    pub args: Vec<String>,
}

impl Default for AntigravitySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            binary: None,
            args: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeApi {
    Anthropic,
    OpenaiCompatible,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeSettings {
    pub api: NativeApi,
    pub model: String,
    /// Raiz da API. Padrão: a oficial da Anthropic; para Ollama,
    /// `http://localhost:11434/v1`.
    #[serde(default)]
    pub base_url: Option<String>,
    /// Variável de ambiente com a chave (o valor nunca vai para o arquivo).
    #[serde(default)]
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VoiceSettings {
    /// Comando de transcrição; `{input}` vira o caminho do WAV 16 kHz.
    /// Ex.: `["whisper-cli", "-m", "ggml-small.bin", "-l", "pt", "-nt", "-f", "{input}"]`.
    pub stt_command: Option<Vec<String>>,
    /// Comando que fala uma frase; `{text}` vira a frase.
    /// Ex.: `["espeak-ng", "-v", "pt-br", "{text}"]`.
    pub tts_command: Option<Vec<String>>,
    /// Modelo do whisper.cpp que o Ultron baixa sozinho (`tiny`, `base`,
    /// `small`, `medium`; padrão `base`). `ULTRON_WHISPER_SIZE` substitui.
    pub model: Option<String>,
    /// De onde baixar os modelos (padrão: o repositório oficial).
    pub model_url: Option<String>,
    /// Voz de saída: `system` (padrão: SAPI, `say`, `espeak-ng`) ou `piper`
    /// (voz neural local, baixada pelo próprio Ultron). Um `tts_command`
    /// explícito vence os dois.
    pub engine: Option<String>,
    /// Voz do Piper (padrão `pt_BR-faber-medium`). `ULTRON_PIPER_VOICE`
    /// substitui.
    pub piper_voice: Option<String>,
    /// Pasta de dados do Piper, quando não é a do app. O Ultron preenche sozinho
    /// no Windows se o caminho dos dados tem acento, porque o Piper não abre
    /// modelos nesse tipo de caminho.
    pub piper_dir: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("não foi possível ler {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("não foi possível gravar {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("config.json inválido: {0}")]
    Parse(#[from] serde_json::Error),
}

impl AppConfig {
    pub const FILE_NAME: &'static str = "config.json";

    /// Grava só `extra_folders` no `config.json`, preservando o resto do
    /// arquivo como o usuário escreveu (variáveis de ambiente não entram).
    pub fn save_extra_folders(data_dir: &Path, folders: &[PathBuf]) -> Result<(), ConfigError> {
        Self::save_field(data_dir, "extra_folders", serde_json::json!(folders))
    }

    /// Servidores MCP gravados no `config.json` (sem as variáveis de ambiente).
    pub fn saved_mcp_servers(data_dir: &Path) -> Result<Vec<McpServerSettings>, ConfigError> {
        let path = data_dir.join(Self::FILE_NAME);
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok(serde_json::from_str::<Self>(&text)?.mcp_servers),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(source) => Err(ConfigError::Read { path, source }),
        }
    }

    pub fn save_mcp_servers(
        data_dir: &Path,
        servers: &[McpServerSettings],
    ) -> Result<(), ConfigError> {
        Self::save_field(data_dir, "mcp_servers", serde_json::json!(servers))
    }

    /// Grava um campo de `voice` no `config.json`, preservando o resto do
    /// arquivo e os outros campos de `voice`.
    pub fn save_voice_field(
        data_dir: &Path,
        key: &str,
        value: serde_json::Value,
    ) -> Result<(), ConfigError> {
        let path = data_dir.join(Self::FILE_NAME);
        let mut doc = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<serde_json::Value>(&text)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
            Err(source) => return Err(ConfigError::Read { path, source }),
        };
        if !doc.is_object() {
            doc = serde_json::json!({});
        }
        if !doc["voice"].is_object() {
            doc["voice"] = serde_json::json!({});
        }
        doc["voice"][key] = value;
        let text = serde_json::to_vec_pretty(&doc).unwrap_or_default();
        std::fs::write(&path, text).map_err(|source| ConfigError::Write { path, source })
    }

    /// Troca um campo do `config.json` preservando o resto do arquivo.
    fn save_field(data_dir: &Path, key: &str, value: serde_json::Value) -> Result<(), ConfigError> {
        let path = data_dir.join(Self::FILE_NAME);
        let mut doc = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<serde_json::Value>(&text)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
            Err(source) => return Err(ConfigError::Read { path, source }),
        };
        if !doc.is_object() {
            doc = serde_json::json!({});
        }
        doc[key] = value;
        let text = serde_json::to_vec_pretty(&doc).unwrap_or_default();
        std::fs::write(&path, text).map_err(|source| ConfigError::Write { path, source })
    }

    /// Lê `config.json` (se existir) e aplica as variáveis de ambiente.
    pub fn load(data_dir: &Path) -> Result<Self, ConfigError> {
        let path = data_dir.join(Self::FILE_NAME);
        let mut config = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(source) => return Err(ConfigError::Read { path, source }),
        };
        config.apply_env(|key| std::env::var(key).ok());
        Ok(config)
    }

    /// Variáveis aceitas:
    /// `ULTRON_PROJECT_ROOT`, `ULTRON_PROJECT_NAME`, `ULTRON_VAULT`,
    /// `ULTRON_CLAUDE_BIN`, `ULTRON_HOOK_BIN`, `ULTRON_KIRO_BIN` (liga o Kiro),
    /// `ULTRON_AGY_BIN`, `ULTRON_NATIVE_API`
    /// (`anthropic`|`openai_compatible`), `ULTRON_NATIVE_MODEL`,
    /// `ULTRON_NATIVE_BASE_URL`, `ULTRON_NATIVE_KEY_ENV`, `ULTRON_STT_CMD` e
    /// `ULTRON_TTS_CMD` (JSON com a lista de argumentos), `ULTRON_HOTKEY`,
    /// `ULTRON_MEMORY_IDLE_SECS`. Sem configuração
    /// do Nativo, `ANTHROPIC_API_KEY` presente liga o Nativo com a Anthropic.
    pub fn apply_env(&mut self, get: impl Fn(&str) -> Option<String>) {
        let non_empty = |key: &str| get(key).filter(|v| !v.trim().is_empty());
        if let Some(v) = non_empty("ULTRON_PROJECT_ROOT") {
            self.project_root = Some(PathBuf::from(v));
        }
        if let Some(v) = get("ULTRON_EXTRA_FOLDERS") {
            for folder in std::env::split_paths(&v) {
                if !folder.as_os_str().is_empty() && !self.extra_folders.contains(&folder) {
                    self.extra_folders.push(folder);
                }
            }
        }
        if let Some(v) = non_empty("ULTRON_PROJECT_NAME") {
            self.project_name = v;
        }
        if let Some(v) = non_empty("ULTRON_VAULT") {
            self.vault_root = Some(PathBuf::from(v));
        }
        if let Some(v) = non_empty("ULTRON_WHISPER_SIZE") {
            self.voice.model = Some(v.trim().to_owned());
        }
        if let Some(v) = non_empty("ULTRON_WHISPER_MODEL_URL") {
            self.voice.model_url = Some(v.trim().to_owned());
        }
        if let Some(v) = non_empty("ULTRON_TTS_ENGINE") {
            self.voice.engine = Some(v.trim().to_lowercase());
        }
        if let Some(v) = non_empty("ULTRON_PIPER_VOICE") {
            self.voice.piper_voice = Some(v.trim().to_owned());
        }
        if let Some(v) = get("ULTRON_HOTKEY") {
            self.hotkey = v.trim().to_owned();
        }
        if let Some(v) = get("ULTRON_EMERGENCY_HOTKEY") {
            self.emergency_hotkey = v.trim().to_owned();
        }
        if let Some(secs) = non_empty("ULTRON_MEMORY_IDLE_SECS").and_then(|v| v.trim().parse().ok())
        {
            self.memory_idle_secs = secs;
        }
        if let Some(v) = non_empty("ULTRON_CLAUDE_BIN") {
            self.claude.executable = Some(PathBuf::from(v));
        }
        if let Some(v) = non_empty("ULTRON_HOOK_BIN") {
            self.claude.hook_executable = Some(PathBuf::from(v));
        }
        if let Some(v) = non_empty("ULTRON_KIRO_BIN") {
            self.kiro.enabled = true;
            self.kiro.binary = Some(PathBuf::from(v));
        }
        if let Some(v) = non_empty("ULTRON_AGY_BIN") {
            self.antigravity.binary = Some(PathBuf::from(v));
        }
        if let Some(v) = non_empty("ULTRON_STT_CMD")
            && let Ok(cmd) = serde_json::from_str(&v)
        {
            self.voice.stt_command = Some(cmd);
        }
        if let Some(v) = non_empty("ULTRON_TTS_CMD")
            && let Ok(cmd) = serde_json::from_str(&v)
        {
            self.voice.tts_command = Some(cmd);
        }

        let api = non_empty("ULTRON_NATIVE_API").and_then(|v| match v.as_str() {
            "anthropic" => Some(NativeApi::Anthropic),
            "openai_compatible" | "openai" | "ollama" => Some(NativeApi::OpenaiCompatible),
            _ => None,
        });
        if let Some(api) = api {
            let native = self.native.get_or_insert_with(|| NativeSettings {
                api,
                model: String::new(),
                base_url: None,
                api_key_env: None,
                max_tokens: None,
            });
            native.api = api;
        } else if self.native.is_none() && non_empty("ANTHROPIC_API_KEY").is_some() {
            self.native = Some(NativeSettings {
                api: NativeApi::Anthropic,
                model: String::from(DEFAULT_ANTHROPIC_MODEL),
                base_url: None,
                api_key_env: Some(String::from("ANTHROPIC_API_KEY")),
                max_tokens: None,
            });
        }
        if let Some(native) = self.native.as_mut() {
            if let Some(v) = non_empty("ULTRON_NATIVE_MODEL") {
                native.model = v;
            }
            if let Some(v) = non_empty("ULTRON_NATIVE_BASE_URL") {
                native.base_url = Some(v);
            }
            if let Some(v) = non_empty("ULTRON_NATIVE_KEY_ENV") {
                native.api_key_env = Some(v);
            }
            if native.model.is_empty() && native.api == NativeApi::Anthropic {
                native.model = String::from(DEFAULT_ANTHROPIC_MODEL);
            }
            if native.api_key_env.is_none() && native.api == NativeApi::Anthropic {
                native.api_key_env = Some(String::from("ANTHROPIC_API_KEY"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn anthropic_key_alone_enables_native_without_storing_the_key() {
        let mut config = AppConfig::default();
        config.apply_env(env(&[("ANTHROPIC_API_KEY", "sk-x")]));
        let native = config.native.unwrap();
        assert_eq!(native.api, NativeApi::Anthropic);
        assert_eq!(native.model, DEFAULT_ANTHROPIC_MODEL);
        assert_eq!(native.api_key_env.as_deref(), Some("ANTHROPIC_API_KEY"));
    }

    #[test]
    fn ollama_via_env() {
        let mut config = AppConfig::default();
        config.apply_env(env(&[
            ("ULTRON_NATIVE_API", "ollama"),
            ("ULTRON_NATIVE_MODEL", "qwen3"),
            ("ULTRON_NATIVE_BASE_URL", "http://localhost:11434/v1"),
        ]));
        let native = config.native.unwrap();
        assert_eq!(native.api, NativeApi::OpenaiCompatible);
        assert_eq!(native.model, "qwen3");
        assert_eq!(native.api_key_env, None);
    }

    #[test]
    fn file_rejects_unknown_fields_and_parses_commands() {
        let ok: AppConfig = serde_json::from_str(
            r#"{"profile":"observer","voice":{"tts_command":["espeak-ng","{text}"]}}"#,
        )
        .unwrap();
        assert_eq!(ok.profile, AutonomyProfile::Observer);
        assert_eq!(ok.voice.tts_command.unwrap()[1], "{text}");
        assert!(serde_json::from_str::<AppConfig>(r#"{"api_key":"x"}"#).is_err());
    }

    #[test]
    fn agentes_acp_por_arquivo_e_por_variavel() {
        let defaults = AppConfig::default();
        assert!(
            defaults.antigravity.enabled,
            "Antigravity é procurado por padrão"
        );
        assert!(!defaults.kiro.enabled, "Kiro só quando pedido");

        let off: AppConfig = serde_json::from_str(r#"{"antigravity":{"enabled":false}}"#).unwrap();
        assert!(!off.antigravity.enabled);

        let mut config = AppConfig::default();
        config.apply_env(env(&[
            ("ULTRON_AGY_BIN", "/opt/agy/bin/agy"),
            ("ULTRON_KIRO_BIN", "/opt/kiro/kiro-cli"),
        ]));
        assert_eq!(
            config.antigravity.binary.as_deref(),
            Some(Path::new("/opt/agy/bin/agy"))
        );
        assert!(config.kiro.enabled);
        assert_eq!(
            config.kiro.binary.as_deref(),
            Some(Path::new("/opt/kiro/kiro-cli"))
        );
    }
}
