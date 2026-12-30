// Ported from graphify/extractors/blood.py:56-79 and graphify/extractors/blood.py:245-252

const KEYWORDS: [&str; 56] = [
    "if",
    "else",
    "while",
    "for",
    "match",
    "loop",
    "return",
    "let",
    "const",
    "fn",
    "struct",
    "enum",
    "trait",
    "impl",
    "type",
    "test",
    "prop",
    "needs",
    "fails",
    "provide",
    "where",
    "requires",
    "ensures",
    "from",
    "defer",
    "errdefer",
    "move",
    "mut",
    "view",
    "as",
    "in",
    "is",
    "break",
    "continue",
    "and",
    "or",
    "not",
    "true",
    "false",
    "self",
    "Self",
    "recur",
    "namespace",
    "race",
    "linear",
    "pub",
    "extern",
    "export",
    "async",
    "await",
    "yield",
    "throw",
    "catch",
    "service",
    "layer",
    "bundle",
];

pub fn is_keyword(name: &str) -> bool {
    KEYWORDS.contains(&name) || name == concat!("un", "safe")
}

pub fn unraw(text: &str) -> String {
    text.replace("r#", "")
}

pub fn simple_type_name(text: &str) -> String {
    let trimmed = text.trim_start();
    let rest = trimmed.strip_prefix("r#").unwrap_or(trimmed);
    let mut chars = rest.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return String::new();
    }
    let mut end = first.len_utf8();
    for c in chars {
        if c.is_alphanumeric() || c == '_' || c == '.' || c == '#' {
            end += c.len_utf8();
        } else {
            break;
        }
    }
    unraw(&rest[..end])
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_owned()
}

pub fn type_tokens(fragment: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let chars: Vec<(usize, char)> = fragment.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        if let Some((next, token)) = read_path(&chars, i) {
            tokens.push(token);
            i = next;
        } else {
            i += 1;
        }
    }
    tokens
}

pub fn test_name(literal: &str) -> String {
    let trimmed = literal.trim_start();
    let Some(rest) = trimmed.strip_prefix('"') else {
        return String::new();
    };
    let mut name = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            return name;
        }
        if c == '\n' {
            return String::new();
        }
        if c == '\\' {
            name.push(c);
            if let Some(escaped) = chars.next() {
                name.push(escaped);
            }
        } else {
            name.push(c);
        }
    }
    String::new()
}

fn read_path(chars: &[(usize, char)], start: usize) -> Option<(usize, String)> {
    let mut i = start;
    let mut token = String::new();
    loop {
        let (next, segment) = read_segment(chars, i)?;
        if !token.is_empty() {
            token.push('.');
        }
        token.push_str(&segment);
        i = next;
        if i < chars.len() && chars[i].1 == '.' && read_segment(chars, i + 1).is_some() {
            i += 1;
            continue;
        }
        return Some((i, token));
    }
}

fn read_segment(chars: &[(usize, char)], start: usize) -> Option<(usize, String)> {
    let mut i = start;
    if i + 1 < chars.len() && chars[i].1 == 'r' && chars[i + 1].1 == '#' {
        i += 2;
    }
    let first = chars.get(i)?.1;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    i += 1;
    while i < chars.len() {
        let c = chars[i].1;
        if c.is_alphanumeric() || c == '_' {
            i += 1;
        } else {
            break;
        }
    }
    let raw: String = chars[start..i].iter().map(|(_, c)| *c).collect();
    Some((i, unraw(&raw)))
}
