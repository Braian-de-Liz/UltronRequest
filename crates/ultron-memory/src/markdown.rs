//! Parser determinístico de notas Markdown do vault (Plano Diretor 6.2.1).
//!
//! Extrai frontmatter YAML (`title`, `project`, `type`, `aliases`, `tags`),
//! headings com `start_line` / `end_line` e wikilinks `[[...]]` ignorando
//! blocos de código cercados por crases.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedHeading {
    pub level: u8,
    pub text: String,
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedNote {
    pub title: String,
    pub project: Option<String>,
    pub note_type: Option<String>,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub headings: Vec<ParsedHeading>,
    /// Alvos brutos dos wikilinks `[[alvo]]` (sem `#seção` nem `|rótulo`).
    pub wikilinks: Vec<String>,
    pub body: String,
    pub content_hash: String,
}

pub fn content_hash(raw: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Faz o parsing de uma nota Markdown. `fallback_title` normalmente é o stem do
/// arquivo (sem `.md`).
pub fn parse_markdown(raw: &str, fallback_title: &str) -> ParsedNote {
    let normalized = raw.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let total_lines = lines.len();

    let (frontmatter_end, fm) = parse_frontmatter(&lines);

    let mut headings: Vec<ParsedHeading> = Vec::new();
    let mut wikilinks: Vec<String> = Vec::new();
    let mut in_fence = false;

    for (idx, line) in lines.iter().enumerate().skip(frontmatter_end) {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if let Some((level, text)) = parse_heading_line(trimmed) {
            headings.push(ParsedHeading {
                level,
                text,
                start_line: idx + 1,
                end_line: total_lines.max(idx + 1),
            });
        }
        extract_wikilinks(line, &mut wikilinks);
    }

    // Calcula end_line de cada heading: termina antes do próximo heading de nível <= atual.
    for i in 0..headings.len() {
        let level = headings[i].level;
        let mut end = total_lines.max(headings[i].start_line);
        for next in &headings[(i + 1)..] {
            if next.level <= level {
                end = next
                    .start_line
                    .saturating_sub(1)
                    .max(headings[i].start_line);
                break;
            }
        }
        headings[i].end_line = end;
    }

    let title = fm
        .title
        .or_else(|| {
            headings
                .iter()
                .find(|h| h.level == 1)
                .map(|h| h.text.clone())
        })
        .unwrap_or_else(|| fallback_title.to_owned());

    let body = if frontmatter_end < lines.len() {
        lines[frontmatter_end..].join("\n")
    } else {
        String::new()
    };

    ParsedNote {
        title,
        project: fm.project,
        note_type: fm.note_type,
        aliases: fm.aliases,
        tags: fm.tags,
        headings,
        wikilinks,
        body,
        content_hash: content_hash(&normalized),
    }
}

#[derive(Default)]
struct Frontmatter {
    title: Option<String>,
    project: Option<String>,
    note_type: Option<String>,
    aliases: Vec<String>,
    tags: Vec<String>,
}

fn parse_frontmatter(lines: &[&str]) -> (usize, Frontmatter) {
    if lines.first().map(|l| l.trim()) != Some("---") {
        return (0, Frontmatter::default());
    }
    let Some(close_idx) = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, l)| matches!(l.trim(), "---" | "..."))
        .map(|(idx, _)| idx)
    else {
        return (0, Frontmatter::default());
    };

    let mut fm = Frontmatter::default();
    let mut active_list: Option<&str> = None;

    for line in &lines[1..close_idx] {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            let value = unquote(item.trim());
            if !value.is_empty() {
                match active_list {
                    Some("aliases") => fm.aliases.push(value),
                    Some("tags") => fm.tags.push(value.trim_start_matches('#').to_owned()),
                    _ => {}
                }
            }
            continue;
        }

        active_list = None;
        let Some((key, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let val = raw_val.trim();

        match key {
            "title" if !val.is_empty() => fm.title = Some(unquote(val)),
            "project" if !val.is_empty() => fm.project = Some(unquote(val)),
            "type" if !val.is_empty() => fm.note_type = Some(unquote(val)),
            "aliases" => {
                if val.is_empty() {
                    active_list = Some("aliases");
                } else {
                    fm.aliases.extend(parse_inline_list(val));
                }
            }
            "tags" => {
                if val.is_empty() {
                    active_list = Some("tags");
                } else {
                    fm.tags.extend(
                        parse_inline_list(val)
                            .into_iter()
                            .map(|t| t.trim_start_matches('#').to_owned()),
                    );
                }
            }
            _ => {}
        }
    }

    (close_idx + 1, fm)
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
    {
        s[1..s.len() - 1].to_owned()
    } else {
        s.to_owned()
    }
}

fn parse_inline_list(val: &str) -> Vec<String> {
    let inner = val
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(val);
    inner
        .split(',')
        .map(unquote)
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_heading_line(trimmed: &str) -> Option<(u8, String)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &trimmed[hashes..];
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let text = rest.trim().trim_end_matches('#').trim();
    if text.is_empty() {
        return None;
    }
    Some((hashes as u8, text.to_owned()))
}

fn extract_wikilinks(line: &str, out: &mut Vec<String>) {
    let mut rest = line;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else {
            break;
        };
        let raw_link = &after[..end];
        let target = raw_link
            .split('|')
            .next()
            .unwrap_or("")
            .split('#')
            .next()
            .unwrap_or("")
            .trim();
        if !target.is_empty() {
            out.push(target.to_owned());
        }
        rest = &after[end + 2..];
    }
}

/// Normaliza uma chave de lookup para resolução de títulos, nomes de arquivo e aliases
/// (minúsculas, sem extensão `.md` e com separador `/`).
pub fn normalize_lookup_key(raw: &str) -> String {
    let cleaned = raw.trim().replace('\\', "/");
    let without_ext = cleaned
        .strip_suffix(".md")
        .or_else(|| cleaned.strip_suffix(".MD"))
        .unwrap_or(&cleaned);
    without_ext.trim().to_lowercase()
}
