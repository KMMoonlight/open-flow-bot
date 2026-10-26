use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

/// Maximum characters kept in the extracted-text sidecar. Large documents
/// remain readable through paginated `read_file` calls on the sidecar.
pub const MAX_TEXT_CHARS: usize = 200_000;

static SCRIPT_STYLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<(script|style)[^>]*>.*?</(script|style)>").expect("script regex")
});
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]+>").expect("tag regex"));

pub struct Extracted {
    pub text: String,
    pub truncated: bool,
}

pub fn text_path_for(path: &str) -> String {
    format!("{path}.txt")
}

/// Extract plain text from common document formats. Returns `None` for
/// unsupported or binary-only formats and when parsing fails.
pub fn extract(name: &str, mime: &str, data: &[u8]) -> Option<Extracted> {
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mime = mime.to_ascii_lowercase();
    let text = if extension == "pdf" || mime == "application/pdf" {
        if data.len() > 25 * 1024 * 1024 {
            return None;
        }
        let text = pdf_extract::extract_text_from_mem(data).ok()?;
        normalize(&text)
    } else if extension == "docx"
        || mime == "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    {
        let xml = read_zip_entry(data, "word/document.xml")?;
        let xml = xml.replace("</w:p>", "\n").replace("<w:br", "\n<w:br");
        normalize(&decode_entities(&TAGS.replace_all(&xml, "")))
    } else if extension == "pptx"
        || mime == "application/vnd.openxmlformats-officedocument.presentationml.presentation"
    {
        let mut parts = vec![];
        for entry in read_zip_entries(data, |name| {
            name.starts_with("ppt/slides/slide") && name.ends_with(".xml")
        })? {
            let xml = entry.replace("</a:p>", "\n");
            parts.push(normalize(&decode_entities(&TAGS.replace_all(&xml, ""))));
        }
        parts.join("\n\n")
    } else if extension == "html" || extension == "htm" || mime == "text/html" {
        if data.len() > 10 * 1024 * 1024 {
            return None;
        }
        let raw = String::from_utf8_lossy(data);
        let raw = SCRIPT_STYLE.replace_all(&raw, " ");
        normalize(&decode_entities(&TAGS.replace_all(&raw, " ")))
    } else if extension == "epub" || mime == "application/epub+zip" {
        let mut parts = vec![];
        for entry in read_zip_entries(data, |name| {
            (name.starts_with("OEBPS/") || name.starts_with("EPUB/") || name.starts_with("Text/"))
                && (name.ends_with(".xhtml") || name.ends_with(".html") || name.ends_with(".htm"))
        })? {
            let raw = SCRIPT_STYLE.replace_all(&entry, " ");
            parts.push(normalize(&decode_entities(&TAGS.replace_all(&raw, " "))));
        }
        parts.join("\n\n")
    } else if is_text(&extension, &mime) {
        if data.len() > 10 * 1024 * 1024 {
            return None;
        }
        decode_text(data)
    } else {
        return None;
    };
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let truncated = text.chars().count() > MAX_TEXT_CHARS;
    Some(Extracted {
        text: text.chars().take(MAX_TEXT_CHARS).collect(),
        truncated,
    })
}

/// Explain why `extract` returned `None`, so callers can tell a scanned PDF
/// apart from an unsupported format. `None` means "nothing to report".
pub fn note(name: &str, mime: &str, size: usize) -> Option<&'static str> {
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_pdf = extension == "pdf" || mime.eq_ignore_ascii_case("application/pdf");
    if !is_pdf {
        return None;
    }
    if size > 25 * 1024 * 1024 {
        return Some("PDF is larger than 25MB, text extraction was skipped.");
    }
    Some("PDF has no text layer (likely a scanned document); OCR is required to read it.")
}

fn is_text(extension: &str, mime: &str) -> bool {
    mime.starts_with("text/")
        || matches!(
            mime,
            "application/json"
                | "application/xml"
                | "application/x-yaml"
                | "application/yaml"
                | "application/toml"
                | "application/javascript"
                | "application/sql"
        )
        || matches!(
            extension,
            "txt"
                | "md"
                | "markdown"
                | "csv"
                | "tsv"
                | "json"
                | "jsonl"
                | "yaml"
                | "yml"
                | "toml"
                | "xml"
                | "log"
                | "ini"
                | "cfg"
                | "conf"
                | "sh"
                | "bash"
                | "zsh"
                | "py"
                | "js"
                | "jsx"
                | "ts"
                | "tsx"
                | "rs"
                | "go"
                | "java"
                | "kt"
                | "c"
                | "h"
                | "cc"
                | "cpp"
                | "hpp"
                | "rb"
                | "php"
                | "swift"
                | "sql"
                | "css"
                | "scss"
                | "tex"
                | "rst"
                | "vue"
                | "svelte"
        )
}

fn decode_text(data: &[u8]) -> String {
    // Honour UTF-16 byte-order marks; everything else is treated as UTF-8.
    if data.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = data[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if data.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = data[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let text = String::from_utf8_lossy(data);
    // Reject obvious binary payloads mislabeled as text.
    if text.chars().take(8_000).any(|value| value == '\0') {
        return String::new();
    }
    text.into_owned()
}

fn read_zip_entry(data: &[u8], wanted: &str) -> Option<String> {
    let cursor = std::io::Cursor::new(data);
    let mut archive = zip::ZipArchive::new(cursor).ok()?;
    let file = archive.by_name(wanted).ok()?;
    read_limited(file, 5 * 1024 * 1024)
}

fn read_zip_entries(data: &[u8], predicate: impl Fn(&str) -> bool) -> Option<Vec<String>> {
    let cursor = std::io::Cursor::new(data);
    let mut archive = zip::ZipArchive::new(cursor).ok()?;
    let names: Vec<String> = archive.file_names().map(str::to_string).collect();
    let mut entries = vec![];
    // Cap total decompressed bytes so a zip bomb cannot exhaust memory.
    let mut budget = 20 * 1024 * 1024;
    for name in names {
        if !predicate(&name) || budget == 0 {
            continue;
        }
        let Ok(file) = archive.by_name(&name) else {
            continue;
        };
        if let Some(text) = read_limited(file, budget.min(2 * 1024 * 1024)) {
            budget = budget.saturating_sub(text.len());
            entries.push(text);
        }
        if entries.len() >= 200 || budget == 0 {
            break;
        }
    }
    Some(entries)
}

fn read_limited(file: impl Read, max: usize) -> Option<String> {
    let mut bytes = vec![];
    file.take(max as u64).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn decode_entities(value: &str) -> String {
    html_escape::decode_html_entities(value).into_owned()
}

fn normalize(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    for line in value.replace('\r', "\n").lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&line);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_plain_text_without_reformatting() {
        let extracted = extract("notes.md", "text/markdown", b"hello   world\n\n\nbye").unwrap();
        assert_eq!(extracted.text, "hello   world\n\n\nbye");
        assert!(!extracted.truncated);
    }

    #[test]
    fn ignores_binary_files() {
        assert!(extract("blob.bin", "application/octet-stream", &[0, 1, 2]).is_none());
    }

    #[test]
    fn strips_html() {
        let extracted = extract(
            "page.html",
            "text/html",
            b"<html><style>x</style><body><p>Hello &amp; bye</p></body></html>",
        )
        .unwrap();
        assert!(extracted.text.contains("Hello & bye"));
        assert!(!extracted.text.contains("x"));
    }

    #[test]
    fn explains_missing_pdf_text_layer() {
        assert!(note("scan.pdf", "application/pdf", 1024).is_some());
        assert!(note("scan.PDF", "application/octet-stream", 1024).is_some());
        assert!(
            note("huge.pdf", "application/pdf", 26 * 1024 * 1024)
                .unwrap()
                .contains("25MB")
        );
        assert!(note("notes.md", "text/markdown", 10).is_none());
    }
}
