use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_FILES_PER_DIR: usize = 128;

#[derive(Debug, Clone)]
pub struct RagSnippet {
    pub source: String,
    pub heading: String,
    pub content: String,
    pub score: usize,
}

#[derive(Debug, Clone)]
pub struct RagResult {
    pub formatted: String,
    pub sources: Vec<String>,
}

fn tokenize(text: &str) -> Vec<String> {
    let stopwords: HashSet<&str> = [
        "the", "and", "for", "with", "from", "that", "this", "are", "was", "were", "have", "has",
        "not", "but", "you", "your", "can", "how", "what", "when", "where", "why", "les", "des",
        "une", "pour", "dans", "avec", "sur", "par", "est", "sont", "que", "qui", "pas", "plus",
        "aux", "mais", "comme", "tout", "vous", "nous", "mon", "ton", "son",
    ]
    .into_iter()
    .collect();

    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            if cur.len() >= 3 && !stopwords.contains(cur.as_str()) {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.len() >= 3 && !stopwords.contains(cur.as_str()) {
        out.push(cur);
    }
    out
}

fn collect_markdown_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    if out.len() >= MAX_FILES_PER_DIR {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|v| v.path())).collect();
    paths.sort();

    for path in paths {
        if out.len() >= MAX_FILES_PER_DIR {
            break;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(canon) = fs::canonicalize(&path) else {
            continue;
        };
        if !canon.starts_with(root) {
            // Block symlink escape outside knowledge_dir
            continue;
        }
        if canon.is_dir() {
            collect_markdown_files(root, &canon, out);
        } else if canon.is_file() {
            let ext = canon
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "md" | "txt") {
                if let Ok(meta) = fs::metadata(&canon) {
                    if meta.len() <= MAX_FILE_BYTES {
                        out.push(canon);
                    }
                }
            }
        }
    }
}

fn split_sections(source: &str, content: &str) -> Vec<(String, String, String)> {
    let mut sections = Vec::new();
    let mut cur_heading = "Overview".to_string();
    let mut cur_body = String::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            if !cur_body.trim().is_empty() {
                sections.push((
                    source.to_string(),
                    cur_heading.clone(),
                    cur_body.trim().to_string(),
                ));
                cur_body.clear();
            }
            cur_heading = trimmed.trim_start_matches('#').trim().to_string();
            if cur_heading.is_empty() {
                cur_heading = "Section".to_string();
            }
        } else {
            cur_body.push_str(line);
            cur_body.push('\n');
        }
    }
    if !cur_body.trim().is_empty() {
        sections.push((source.to_string(), cur_heading, cur_body.trim().to_string()));
    }
    sections
}

pub fn retrieve_context(
    knowledge_dir: &str,
    query: &str,
    top_k: usize,
    max_chars: usize,
) -> Option<RagResult> {
    if top_k == 0 || max_chars == 0 {
        return None;
    }
    let query_tokens: HashSet<String> = tokenize(query).into_iter().collect();
    if query_tokens.is_empty() {
        return None;
    }
    let root = fs::canonicalize(Path::new(knowledge_dir)).ok()?;
    if !root.is_dir() {
        return None;
    }

    let mut files = Vec::new();
    collect_markdown_files(&root, &root, &mut files);
    if files.is_empty() {
        return None;
    }

    let query_lc = query.to_lowercase();
    let mut scored: Vec<RagSnippet> = Vec::new();

    for file in files {
        let Ok(raw) = fs::read_to_string(&file) else {
            continue;
        };
        let rel = file
            .strip_prefix(&root)
            .ok()
            .and_then(|p| p.to_str())
            .unwrap_or("doc.md")
            .to_string();

        for (source, heading, body) in split_sections(&rel, &raw) {
            let heading_tokens: HashSet<String> = tokenize(&heading).into_iter().collect();
            let body_tokens = tokenize(&body);

            let mut score = 0usize;
            for qt in &query_tokens {
                if heading_tokens.contains(qt) {
                    score += 4;
                }
                let tf = body_tokens.iter().filter(|t| *t == qt).count();
                score += tf.min(5);
            }
            if query_lc.len() >= 5 && body.to_lowercase().contains(&query_lc) {
                score += 6;
            }
            if score > 0 {
                scored.push(RagSnippet {
                    source,
                    heading,
                    content: body,
                    score,
                });
            }
        }
    }

    if scored.is_empty() {
        return None;
    }

    scored.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.source.cmp(&b.source))
            .then_with(|| a.heading.cmp(&b.heading))
    });

    let mut formatted = String::new();
    let mut sources = Vec::new();

    for snip in scored.into_iter().take(top_k) {
        let block = format!(
            "[Source: {} | Section: {}]\n{}\n\n",
            snip.source, snip.heading, snip.content
        );
        if formatted.len() + block.len() > max_chars {
            let remaining = max_chars.saturating_sub(formatted.len());
            if remaining > 64 {
                let mut end = remaining;
                while end > 0 && !block.is_char_boundary(end) {
                    end -= 1;
                }
                formatted.push_str(&block[..end]);
                formatted.push_str("...\n");
                sources.push(format!("{} ({})", snip.source, snip.heading));
            }
            break;
        }
        formatted.push_str(&block);
        sources.push(format!("{} ({})", snip.source, snip.heading));
    }

    if formatted.trim().is_empty() {
        None
    } else {
        Some(RagResult { formatted, sources })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn retrieves_matching_markdown_section() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tg_llm_rag_test_{}", nonce));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("runbook.md"),
            "# Deployment\nUse rolling restarts.\n\n## Database Failover\nRun pg_rewind and promote standby node.\n",
        )
        .unwrap();

        let res = retrieve_context(dir.to_str().unwrap(), "how to run database failover?", 2, 1000)
            .expect("should match section");
        assert!(res.formatted.contains("pg_rewind"));
        assert!(res.sources[0].contains("Database Failover"));

        let _ = fs::remove_dir_all(&dir);
    }
}
