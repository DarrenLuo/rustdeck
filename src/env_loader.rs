use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Scans CLI arguments for `--env-file <path>` or `--env-file=<path>`, falling
/// back to the `RUSTDESK_ENV_FILE` environment variable when not supplied on CLI.
pub fn extract_env_file_arg(args: &[String]) -> Option<PathBuf> {
    extract_env_file_arg_with_env(args, std::env::var_os("RUSTDESK_ENV_FILE"))
}

fn extract_env_file_arg_with_env(
    args: &[String],
    env_fallback: Option<OsString>,
) -> Option<PathBuf> {
    let mut found: Option<PathBuf> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            break;
        }
        if arg == "--env-file" {
            if let Some(val) = iter.next() {
                if !val.is_empty() {
                    found = Some(PathBuf::from(val));
                }
            }
        } else if let Some(val) = arg.strip_prefix("--env-file=") {
            if !val.is_empty() {
                found = Some(PathBuf::from(val));
            }
        }
    }

    if found.is_some() {
        return found;
    }

    env_fallback
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Loads environment variables from a `.env` file using the lookup priority:
/// 1. `explicit_path` (if `Some`): MUST exist and be readable, otherwise returns `Err`.
/// 2. Current working directory `./.env` (if it exists as a regular file).
/// 3. Executable directory `<exe_dir>/.env` (if it exists as a regular file).
/// 4. Returns `Ok(None)` when no `.env` file is present.
///
/// Environment variables that are ALREADY set in the process environment are NEVER
/// overwritten (`CLI > OS Env > .env > Default`).
///
/// # Safety / Threading
/// Must be called during single-threaded startup before spawning any worker threads
/// (for example, before starting the Tokio runtime), because `std::env::set_var` is
/// `unsafe` in Rust 2024 when other threads may concurrently read the environment.
pub fn load_dotenv(explicit_path: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let cwd = std::env::current_dir().ok();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));

    let Some(path) = resolve_dotenv_path(explicit_path, cwd.as_deref(), exe_dir.as_deref())?
    else {
        return Ok(None);
    };

    let content = std::fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read .env file '{}': {e}", path.display()))?;

    let pairs = parse_dotenv_content(&content);
    apply_env_pairs(
        &pairs,
        |key| std::env::var_os(key).is_some(),
        |key, val| {
            // SAFETY: Called synchronously in `main()` before initializing the Tokio
            // runtime or spawning any threads.
            unsafe {
                std::env::set_var(key, val);
            }
        },
    );

    Ok(Some(path))
}

fn resolve_dotenv_path(
    explicit_path: Option<&Path>,
    cwd: Option<&Path>,
    exe_dir: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if let Some(p) = explicit_path {
        if !p.is_file() {
            return Err(format!(
                "Specified .env file does not exist or is not a file: {}",
                p.display()
            ));
        }
        return Ok(Some(p.to_path_buf()));
    }

    if let Some(dir) = cwd {
        let candidate = dir.join(".env");
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
    }

    if let Some(dir) = exe_dir {
        let candidate = dir.join(".env");
        if candidate.is_file() {
            return Ok(Some(candidate));
        }
    }

    Ok(None)
}

fn apply_env_pairs<FExists, FSet>(
    pairs: &[(String, String)],
    mut exists_in_env: FExists,
    mut set_var: FSet,
) where
    FExists: FnMut(&str) -> bool,
    FSet: FnMut(&str, &str),
{
    // Collapse duplicate keys within the same .env file (last definition wins),
    // preserving first-seen order while never overwriting existing OS env vars.
    let mut resolved: Vec<(&str, &str)> = Vec::with_capacity(pairs.len());
    for (key, value) in pairs {
        if let Some(existing) = resolved.iter_mut().find(|(k, _)| *k == key.as_str()) {
            existing.1 = value.as_str();
        } else {
            resolved.push((key.as_str(), value.as_str()));
        }
    }

    for (key, value) in resolved {
        if !exists_in_env(key) {
            set_var(key, value);
        }
    }
}

/// Parses `.env` file contents into `(KEY, VALUE)` pairs.
///
/// Supported syntax:
/// - Optional leading UTF-8 BOM (`\u{feff}`).
/// - Blank lines and `#` comment lines.
/// - Optional leading `export ` prefix.
/// - Double-quoted values (`"..."`) supporting `\"`, `\\`, `\n`, `\r`, `\t`.
/// - Single-quoted literal values (`'...'`).
/// - Unquoted values with inline ` #...` comment stripping (when `#` is preceded
///   by whitespace) and surrounding whitespace trimming.
pub fn parse_dotenv_content(content: &str) -> Vec<(String, String)> {
    let content = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut result = Vec::new();

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let line = if let Some(rest) = trimmed.strip_prefix("export") {
            if rest.starts_with(|c: char| c == ' ' || c == '\t') {
                rest.trim_start()
            } else {
                trimmed
            }
        } else {
            trimmed
        };

        let Some((raw_key, raw_val)) = line.split_once('=') else {
            continue;
        };

        let key = raw_key.trim();
        if key.is_empty() {
            continue;
        }

        let value = parse_value(raw_val);
        result.push((key.to_string(), value));
    }

    result
}

fn parse_value(raw_val: &str) -> String {
    let val_start = raw_val.trim_start();
    if let Some(rest) = val_start.strip_prefix('"') {
        parse_double_quoted(rest)
    } else if let Some(rest) = val_start.strip_prefix('\'') {
        parse_single_quoted(rest)
    } else {
        parse_unquoted(raw_val)
    }
}

fn parse_double_quoted(rest: &str) -> String {
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => break,
            '\\' => match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            other => out.push(other),
        }
    }
    out
}

fn parse_single_quoted(rest: &str) -> String {
    match rest.find('\'') {
        Some(end) => rest[..end].to_string(),
        None => rest.to_string(),
    }
}

fn parse_unquoted(raw_val: &str) -> String {
    let mut prev_ws = false;
    let mut cut_idx = raw_val.len();
    for (idx, ch) in raw_val.char_indices() {
        if ch == '#' && prev_ws {
            cut_idx = idx;
            break;
        }
        prev_ws = ch.is_whitespace();
    }
    raw_val[..cut_idx].trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(label: &str) -> Self {
            let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "rustdesk_env_loader_test_{}_{}_{}",
                std::process::id(),
                label,
                seq
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_parse_bom_comments_blank_and_export() {
        let input = "\u{feff}\r\n# Full-line comment\r\n   # Indented comment\r\n\r\nRUSTDESK_API_ADDR=0.0.0.0:21114\r\nexport RUSTDESK_ADMIN_USER=admin\r\nexport   RUSTDESK_KEY=abc123==\r\nexport_flag=true\r\n=missing_key\r\nNO_EQUALS_LINE\r\n";
        let pairs = parse_dotenv_content(input);
        assert_eq!(
            pairs,
            vec![
                ("RUSTDESK_API_ADDR".to_string(), "0.0.0.0:21114".to_string()),
                ("RUSTDESK_ADMIN_USER".to_string(), "admin".to_string()),
                ("RUSTDESK_KEY".to_string(), "abc123==".to_string()),
                ("export_flag".to_string(), "true".to_string()),
            ]
        );
    }

    #[test]
    fn test_parse_quotes_escapes_and_inline_comments() {
        let input = r#"
DOUBLE="hello \"world\"\nline2\r\t\\end # keep hash" # trailing comment
SINGLE='literal \n \t \" # keep hash' # trailing comment
UNQUOTED=plain_value   # inline comment
HASH_NO_SPACE=pass#123 # real comment
LEADING_HASH=#0f172a
EMPTY_BEFORE_COMMENT= # comment only
EMPTY_VALUE=
SPACED_KEY =   spaced value   
"#;
        let pairs = parse_dotenv_content(input);
        assert_eq!(
            pairs,
            vec![
                (
                    "DOUBLE".to_string(),
                    "hello \"world\"\nline2\r\t\\end # keep hash".to_string()
                ),
                (
                    "SINGLE".to_string(),
                    r#"literal \n \t \" # keep hash"#.to_string()
                ),
                ("UNQUOTED".to_string(), "plain_value".to_string()),
                ("HASH_NO_SPACE".to_string(), "pass#123".to_string()),
                ("LEADING_HASH".to_string(), "#0f172a".to_string()),
                ("EMPTY_BEFORE_COMMENT".to_string(), "".to_string()),
                ("EMPTY_VALUE".to_string(), "".to_string()),
                ("SPACED_KEY".to_string(), "spaced value".to_string()),
            ]
        );
    }

    #[test]
    fn test_resolve_precedence_explicit_cwd_exe_none() {
        let explicit_dir = TempDirGuard::new("explicit");
        let cwd_dir = TempDirGuard::new("cwd");
        let exe_dir = TempDirGuard::new("exe");

        let explicit_file = explicit_dir.path().join("custom.env");
        let cwd_file = cwd_dir.path().join(".env");
        let exe_file = exe_dir.path().join(".env");

        std::fs::write(&explicit_file, "A=1\n").unwrap();
        std::fs::write(&cwd_file, "A=2\n").unwrap();
        std::fs::write(&exe_file, "A=3\n").unwrap();

        // 1. Explicit path beats CWD and exe_dir
        let got = resolve_dotenv_path(
            Some(&explicit_file),
            Some(cwd_dir.path()),
            Some(exe_dir.path()),
        )
        .unwrap();
        assert_eq!(got, Some(explicit_file.clone()));

        // 2. Missing explicit path must return Err
        let missing = explicit_dir.path().join("does-not-exist.env");
        let err = resolve_dotenv_path(Some(&missing), Some(cwd_dir.path()), Some(exe_dir.path()));
        assert!(err.is_err());

        // 3. CWD beats exe_dir
        let got = resolve_dotenv_path(None, Some(cwd_dir.path()), Some(exe_dir.path())).unwrap();
        assert_eq!(got, Some(cwd_file.clone()));

        // 4. exe_dir fallback when CWD has no .env
        std::fs::remove_file(&cwd_file).unwrap();
        let got = resolve_dotenv_path(None, Some(cwd_dir.path()), Some(exe_dir.path())).unwrap();
        assert_eq!(got, Some(exe_file.clone()));

        // 5. Neither exists -> Ok(None)
        std::fs::remove_file(&exe_file).unwrap();
        let got = resolve_dotenv_path(None, Some(cwd_dir.path()), Some(exe_dir.path())).unwrap();
        assert_eq!(got, None);
    }

    #[test]
    fn test_apply_env_pairs_never_overwrites_existing_env() {
        let mut env: HashMap<String, String> = HashMap::new();
        env.insert("EXISTING".to_string(), "from_os".to_string());

        let pairs = parse_dotenv_content(
            "EXISTING=from_dotenv\nNEW_KEY=first\nNEW_KEY=second\nOTHER=val\n",
        );

        let existing_snapshot = env.clone();
        apply_env_pairs(
            &pairs,
            |k| existing_snapshot.contains_key(k),
            |k, v| {
                env.insert(k.to_string(), v.to_string());
            },
        );

        assert_eq!(env.get("EXISTING").map(String::as_str), Some("from_os"));
        assert_eq!(env.get("NEW_KEY").map(String::as_str), Some("second"));
        assert_eq!(env.get("OTHER").map(String::as_str), Some("val"));
    }

    #[test]
    fn test_extract_env_file_arg() {
        let args = vec![
            "rustdesk-selfhost-api".to_string(),
            "--addr".to_string(),
            "127.0.0.1:21114".to_string(),
            "--env-file".to_string(),
            "/etc/rustdesk/.env".to_string(),
        ];
        assert_eq!(
            extract_env_file_arg_with_env(&args, Some(OsString::from("/fallback/.env"))),
            Some(PathBuf::from("/etc/rustdesk/.env"))
        );

        let eq_args = vec![
            "rustdesk-selfhost-api".to_string(),
            "--env-file=./prod.env".to_string(),
        ];
        assert_eq!(
            extract_env_file_arg_with_env(&eq_args, None),
            Some(PathBuf::from("./prod.env"))
        );

        let no_flag_args = vec!["rustdesk-selfhost-api".to_string()];
        assert_eq!(
            extract_env_file_arg_with_env(&no_flag_args, Some(OsString::from("/fallback/.env"))),
            Some(PathBuf::from("/fallback/.env"))
        );

        let after_ddash = vec![
            "rustdesk-selfhost-api".to_string(),
            "--".to_string(),
            "--env-file=/ignored.env".to_string(),
        ];
        assert_eq!(extract_env_file_arg_with_env(&after_ddash, None), None);
    }
}
