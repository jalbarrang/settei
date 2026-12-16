use std::io;
use std::path::{Path, PathBuf};

use rustc_lexer::{TokenKind, tokenize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentKind {
    Line,
    Block,
}

impl CommentKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::Block => "block",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comment {
    pub line: usize,
    pub column: usize,
    pub kind: CommentKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub path: PathBuf,
    pub comment: Comment,
}

pub fn find_comments(source: &str) -> Vec<Comment> {
    let mut comments = Vec::new();
    let mut offset = 0usize;
    for token in tokenize(source) {
        let kind = match token.kind {
            TokenKind::LineComment => Some(CommentKind::Line),
            TokenKind::BlockComment { .. } => Some(CommentKind::Block),
            _ => None,
        };
        if let Some(kind) = kind {
            let (line, column) = line_and_column(source, offset);
            comments.push(Comment { line, column, kind });
        }
        offset += token.len;
    }
    comments
}

fn line_and_column(source: &str, offset: usize) -> (usize, usize) {
    let prefix = &source[..offset];
    let line = prefix.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let column = prefix.rsplit('\n').next().map_or(0, |line_text| line_text.chars().count()) + 1;
    (line, column)
}

const IGNORED_DIRECTORIES: &[&str] = &["target", ".git", "node_modules", ".venv", "__pycache__"];

pub fn scan_paths(paths: &[PathBuf]) -> io::Result<Vec<Finding>> {
    let mut rust_files = Vec::new();
    for path in paths {
        collect_rust_files(path, &mut rust_files)?;
    }
    rust_files.sort();
    rust_files.dedup();
    let mut findings = Vec::new();
    for path in rust_files {
        let source = std::fs::read_to_string(&path)?;
        for comment in find_comments(&source) {
            findings.push(Finding { path: path.clone(), comment });
        }
    }
    Ok(findings)
}

fn collect_rust_files(path: &Path, rust_files: &mut Vec<PathBuf>) -> io::Result<()> {
    if path.is_file() {
        if is_rust_source(path) {
            rust_files.push(path.to_owned());
        }
        return Ok(());
    }
    if !path.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} does not exist", path.display())));
    }
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let entry_path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            let directory_name = entry.file_name();
            if IGNORED_DIRECTORIES.iter().any(|ignored| directory_name.to_string_lossy() == *ignored) {
                continue;
            }
            collect_rust_files(&entry_path, rust_files)?;
        } else if file_type.is_file() && is_rust_source(&entry_path) {
            rust_files.push(entry_path);
        }
    }
    Ok(())
}

fn is_rust_source(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "rs") && path.is_file()
}

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("comment-lint crate must live inside tools/ of the workspace")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_line_block_and_doc_comments() {
        let source = "// line\n/// doc\n//! inner\n/* block */\nfn main() {}\n";
        let comments = find_comments(source);
        assert_eq!(comments.len(), 4);
        assert_eq!(comments[0], Comment { line: 1, column: 1, kind: CommentKind::Line });
        assert_eq!(comments[1], Comment { line: 2, column: 1, kind: CommentKind::Line });
        assert_eq!(comments[2], Comment { line: 3, column: 1, kind: CommentKind::Line });
        assert_eq!(comments[3], Comment { line: 4, column: 1, kind: CommentKind::Block });
    }

    #[test]
    fn flags_nested_block_comments() {
        let source = "/* outer /* inner */ still outer */\n";
        assert_eq!(find_comments(source).len(), 1);
    }

    #[test]
    fn ignores_comment_markers_inside_literals() {
        let source = r##"
const URL: &str = "https://example.com";
const RAW: &str = r#"// raw string marker"#;
const BYTES: &[u8] = b"/* byte string marker */";
const BYTE: u8 = b'/';
const CHAR: char = '/';
fn main() {}
"##;
        assert!(find_comments(source).is_empty(), "{:?}", find_comments(source));
    }

    #[test]
    fn workspace_rust_sources_have_no_comments() {
        let findings = scan_paths(&[workspace_root()]).unwrap();
        assert!(findings.is_empty(), "{findings:#?}");
    }
}
