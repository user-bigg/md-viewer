use std::{env, fs, process::ExitCode};

fn main() -> ExitCode {
    let mut failed = false;
    for path in env::args_os().skip(1) {
        let result = fs::read_to_string(&path).and_then(|source| {
            let stripped = strip(&source);
            if stripped != source {
                fs::write(&path, stripped)?;
                println!("stripped comments: {}", path.display());
            }
            Ok(())
        });
        if let Err(error) = result {
            eprintln!("{}: {error}", path.display());
            failed = true;
        }
    }
    ExitCode::from(u8::from(failed))
}

fn strip(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut pos = 0;
    while let Some(ch) = source[pos..].chars().next() {
        let rest = &source[pos..];
        if rest.starts_with("//") {
            pos += rest.find('\n').unwrap_or(rest.len());
            pos += close_gap(&mut out, &source[pos..]);
        } else if rest.starts_with("/*") {
            pos += block_comment_len(rest);
            pos += close_gap(&mut out, &source[pos..]);
        } else {
            let len = token_len(rest, ch);
            out.push_str(&rest[..len]);
            pos += len;
        }
    }
    out
}

fn close_gap(out: &mut String, rest: &str) -> usize {
    let line_end = rest.find('\n').unwrap_or(rest.len());
    if !rest[..line_end].trim().is_empty() {
        out.push(' ');
        return 0;
    }
    let line_start = out.rfind('\n').map_or(0, |index| index + 1);
    if out[line_start..].trim().is_empty() {
        out.truncate(line_start);
        (line_end + 1).min(rest.len())
    } else {
        out.truncate(out.trim_end().len());
        line_end
    }
}

fn block_comment_len(rest: &str) -> usize {
    let bytes = rest.as_bytes();
    let mut depth = 0;
    let mut pos = 0;
    while pos < bytes.len() {
        if bytes[pos..].starts_with(b"/*") {
            depth += 1;
            pos += 2;
        } else if bytes[pos..].starts_with(b"*/") {
            depth -= 1;
            pos += 2;
            if depth == 0 {
                return pos;
            }
        } else {
            pos += 1;
        }
    }
    rest.len()
}

fn token_len(rest: &str, ch: char) -> usize {
    if ch == '"' {
        return quoted_len(rest, '"');
    }
    if ch == '\'' {
        return char_or_lifetime_len(rest);
    }
    if ch.is_alphanumeric() || ch == '_' {
        let word = rest
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        if matches!(&rest[..word], "r" | "br" | "cr")
            && let Some(len) = raw_string_len(&rest[word..])
        {
            return word + len;
        }
        return word;
    }
    ch.len_utf8()
}

fn quoted_len(rest: &str, quote: char) -> usize {
    let mut chars = rest.char_indices().skip(1);
    while let Some((index, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if ch == quote {
            return index + 1;
        }
    }
    rest.len()
}

fn char_or_lifetime_len(rest: &str) -> usize {
    let mut chars = rest.chars().skip(1);
    match (chars.next(), chars.next()) {
        (Some('\\'), _) | (_, Some('\'')) => quoted_len(rest, '\''),
        _ => 1,
    }
}

fn raw_string_len(rest: &str) -> Option<usize> {
    let hashes = rest.bytes().take_while(|&byte| byte == b'#').count();
    let body = rest[hashes..].strip_prefix('"')?;
    let close = format!("\"{}", "#".repeat(hashes));
    let end = body.find(&close)?;
    Some(hashes + 1 + end + close.len())
}

#[cfg(test)]
mod tests {
    use super::strip;

    #[test]
    fn removes_whole_line_comments() {
        assert_eq!(strip("/// doc\nfn a() {}\n    // x\n"), "fn a() {}\n");
    }

    #[test]
    fn removes_trailing_comments() {
        assert_eq!(strip("let a = 1; // one\nb();"), "let a = 1;\nb();");
        assert_eq!(strip("a(); // end"), "a();");
    }

    #[test]
    fn removes_nested_block_comments() {
        assert_eq!(strip("a(/* x /* y */ z */1);"), "a( 1);");
        assert_eq!(strip("/* a\n b */\nc();\n"), "c();\n");
        assert_eq!(strip("  /* a */ /* b */\nc();\n"), "c();\n");
    }

    #[test]
    fn keeps_strings() {
        for source in [
            r#"let a = "https://example.com";"#,
            r#"let a = "\" // x";"#,
            r##"let a = r#"" // x "#;"##,
            r#"let a = br"\"; b();"#,
            r#"let a = b"/* x */";"#,
            "let a = \"привет // мир\";",
        ] {
            assert_eq!(strip(source), source);
        }
    }

    #[test]
    fn distinguishes_chars_from_lifetimes() {
        assert_eq!(strip("let a = '\"'; // x"), "let a = '\"';");
        assert_eq!(strip("let a = '\\''; // x"), "let a = '\\'';");
        assert_eq!(strip("fn a<'a>(b: &'a str) {} // x"), "fn a<'a>(b: &'a str) {}");
    }

    #[test]
    fn keeps_raw_identifiers() {
        assert_eq!(strip("let r#type = 1; // x"), "let r#type = 1;");
    }
}
