//! Busca nos favoritos dos navegadores, para o agente achar um link (a pasta
//! do Drive, um site) sem varrer o perfil do navegador pelo terminal.
//!
//! Só lê arquivos chamados exatamente `Bookmarks` (formato JSON do Chrome, Edge,
//! Brave, Opera, Vivaldi e Arc). A pasta do perfil guarda também senhas, cookies
//! e chaves, que ficam protegidos: nenhum outro arquivo é aberto aqui.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// Nome do único arquivo lido em cada perfil.
const BOOKMARKS_FILE: &str = "Bookmarks";
/// Perfis com no máximo isto de pastas por navegador (`Default`, `Profile 1`...).
const MAX_PROFILES: usize = 20;
/// Teto do arquivo de favoritos lido (Chrome grava poucos MB no máximo).
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_LIMIT: usize = 25;
const DEFAULT_LIMIT: usize = 10;

/// Um favorito encontrado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub browser: String,
    pub folder: String,
    pub name: String,
    pub url: String,
}

/// Pastas `User Data` (ou equivalentes) dos navegadores, no sistema atual.
pub fn browser_roots() -> Vec<(String, PathBuf)> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut roots = Vec::new();
    if let Some(local) = env("LOCALAPPDATA") {
        roots.push((
            "Chrome",
            local.join("Google").join("Chrome").join("User Data"),
        ));
        roots.push((
            "Edge",
            local.join("Microsoft").join("Edge").join("User Data"),
        ));
        roots.push((
            "Brave",
            local
                .join("BraveSoftware")
                .join("Brave-Browser")
                .join("User Data"),
        ));
        roots.push(("Vivaldi", local.join("Vivaldi").join("User Data")));
        roots.push(("Arc", local.join("Arc").join("User Data")));
    }
    if let Some(roaming) = env("APPDATA") {
        roots.push(("Opera", roaming.join("Opera Software").join("Opera Stable")));
        roots.push((
            "Opera GX",
            roaming.join("Opera Software").join("Opera GX Stable"),
        ));
    }
    if let Some(home) = env("HOME").or_else(|| env("USERPROFILE")) {
        roots.push(("Chrome", home.join(".config").join("google-chrome")));
        roots.push(("Chromium", home.join(".config").join("chromium")));
        roots.push((
            "Chrome",
            home.join("Library")
                .join("Application Support")
                .join("Google")
                .join("Chrome"),
        ));
    }
    roots
        .into_iter()
        .map(|(name, dir)| (name.to_owned(), dir))
        .filter(|(_, dir)| dir.is_dir())
        .collect()
}

/// Arquivos `Bookmarks` de uma pasta de navegador: o de cada perfil
/// (`Default`, `Profile N`) e o da própria pasta (Opera guarda lá).
fn bookmark_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    let direct = root.join(BOOKMARKS_FILE);
    if direct.is_file() {
        files.push((String::new(), direct));
    }
    let Ok(entries) = std::fs::read_dir(root) else {
        return files;
    };
    let mut profiles: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name == "Default" || name.starts_with("Profile "))
        .collect();
    profiles.sort();
    profiles.truncate(MAX_PROFILES);
    for profile in profiles {
        let file = root.join(&profile).join(BOOKMARKS_FILE);
        if file.is_file() {
            files.push((profile, file));
        }
    }
    files
}

/// Todos os favoritos de um JSON do Chrome, com o caminho da pasta.
pub fn parse_bookmarks(json: &str, browser: &str) -> Vec<Bookmark> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(roots) = root.get("roots").and_then(Value::as_object) {
        for node in roots.values() {
            collect(node, browser, &mut Vec::new(), &mut out);
        }
    }
    out
}

fn collect(node: &Value, browser: &str, path: &mut Vec<String>, out: &mut Vec<Bookmark>) {
    let name = node.get("name").and_then(Value::as_str).unwrap_or_default();
    match node.get("type").and_then(Value::as_str) {
        Some("url") => {
            if let Some(url) = node.get("url").and_then(Value::as_str) {
                out.push(Bookmark {
                    browser: browser.to_owned(),
                    folder: path.join(" > "),
                    name: name.to_owned(),
                    url: url.to_owned(),
                });
            }
        }
        Some("folder") => {
            path.push(name.to_owned());
            if let Some(children) = node.get("children").and_then(Value::as_array) {
                for child in children {
                    collect(child, browser, path, out);
                }
            }
            path.pop();
        }
        _ => {}
    }
}

/// Minúsculas e sem acentos, para "metalurgica" achar "Metalúrgica".
fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Sem diferenciar maiúsculas nem acentos; todas as palavras da busca
/// precisam aparecer no nome, na URL ou na pasta.
pub fn matches(bookmark: &Bookmark, query: &str) -> bool {
    let haystack = fold(&format!(
        "{} {} {}",
        bookmark.name, bookmark.url, bookmark.folder
    ));
    fold(query)
        .split_whitespace()
        .all(|word| haystack.contains(word))
}

/// Procura `query` nos favoritos das pastas de navegador dadas.
pub fn search(roots: &[(String, PathBuf)], query: &str, limit: Option<usize>) -> String {
    let query = query.trim();
    if query.is_empty() {
        return String::from("informe o que procurar (parte do nome, da pasta ou do link)");
    }
    let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let mut found: Vec<Bookmark> = Vec::new();
    let mut files_read = 0usize;
    let mut seen_urls = std::collections::HashSet::new();
    for (browser, root) in roots {
        for (profile, file) in bookmark_files(root) {
            let small = std::fs::metadata(&file).is_ok_and(|m| m.len() <= MAX_FILE_BYTES);
            let Some(text) = small.then(|| std::fs::read_to_string(&file).ok()).flatten() else {
                continue;
            };
            files_read += 1;
            let label = if profile.is_empty() {
                browser.clone()
            } else {
                format!("{browser}/{profile}")
            };
            for bookmark in parse_bookmarks(&text, &label) {
                if matches(&bookmark, query) && seen_urls.insert(bookmark.url.clone()) {
                    found.push(bookmark);
                }
            }
        }
    }
    if files_read == 0 {
        return String::from("nenhum navegador com favoritos encontrado neste computador");
    }
    if found.is_empty() {
        return format!("nenhum favorito casa com \"{query}\" ({files_read} perfil(is) lido(s))");
    }
    let total = found.len();
    let mut out: Vec<String> = found
        .into_iter()
        .take(limit)
        .map(|b| {
            let folder = if b.folder.is_empty() {
                String::new()
            } else {
                format!("{} > ", b.folder)
            };
            format!("[{}] {}{}\n  {}", b.browser, folder, b.name, b.url)
        })
        .collect();
    if total > limit {
        out.push(format!("… {total} favoritos casam, mostrando {limit}"));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "roots": {
        "bookmark_bar": { "type": "folder", "name": "Barra", "children": [
          { "type": "folder", "name": "Faculdade", "children": [
            { "type": "url", "name": "Engenharia Metalúrgica", "url": "https://drive.google.com/drive/folders/abc" },
            { "type": "url", "name": "Portal", "url": "https://portal.exemplo.edu" }
          ]},
          { "type": "url", "name": "Banco", "url": "https://banco.exemplo.com" }
        ]},
        "other": { "type": "folder", "name": "Outros", "children": [] }
      }
    }"#;

    #[test]
    fn parses_nested_folders_into_a_path() {
        let all = parse_bookmarks(SAMPLE, "Chrome");
        assert_eq!(all.len(), 3);
        let drive = all.iter().find(|b| b.name.contains("Metal")).unwrap();
        assert_eq!(drive.folder, "Barra > Faculdade");
        assert_eq!(drive.url, "https://drive.google.com/drive/folders/abc");
    }

    #[test]
    fn matches_every_word_ignoring_case_in_name_url_or_folder() {
        let all = parse_bookmarks(SAMPLE, "Chrome");
        let hit = |q: &str| all.iter().filter(|b| matches(b, q)).count();
        assert_eq!(hit("METALÚRGICA"), 1);
        assert_eq!(hit("faculdade drive"), 1); // só o do Drive tem as duas
        assert_eq!(hit("metalurgica"), 1, "sem acento também acha");
        assert_eq!(hit("drive.google.com"), 1);
        assert_eq!(hit("inexistente"), 0);
    }

    #[test]
    fn invalid_json_gives_no_results() {
        assert!(parse_bookmarks("não é json", "Chrome").is_empty());
    }

    #[test]
    fn search_reads_only_the_bookmarks_file_of_each_profile() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("Default");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("Bookmarks"), SAMPLE).unwrap();
        // Arquivos sensíveis do perfil: nunca abertos, nem se tiverem o termo.
        std::fs::write(profile.join("Login Data"), "metalurgica senha").unwrap();
        std::fs::write(profile.join("Cookies"), "metalurgica sessao").unwrap();
        let roots = vec![(String::from("Chrome"), dir.path().to_path_buf())];

        let out = search(&roots, "metalúrgica", None);
        assert!(
            out.contains("[Chrome/Default] Barra > Faculdade > Engenharia"),
            "{out}"
        );
        assert!(out.contains("https://drive.google.com/drive/folders/abc"));
        assert!(!out.contains("senha") && !out.contains("sessao"));
    }

    #[test]
    fn empty_query_and_missing_browsers_are_explained() {
        assert!(search(&[], "  ", None).contains("informe"));
        assert!(search(&[], "drive", None).contains("nenhum navegador"));
    }
}
