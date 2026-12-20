//! A reader of the subset of YAML 1.2 that `spec/doors/api/openapi.yaml` uses, for the build
//! script that converts it to JSON (API-8.1). No YAML crate is approved (TEC-2.1).
//!
//! The subset, and nothing else:
//!
//! - indentation with spaces only; blank lines and lines whose first character is `#`;
//! - block mappings `key: value` and `key:` followed by a more indented block or by a block
//!   sequence at the same indentation; keys plain or single-quoted;
//! - block sequences `- value`, whose item may be a mapping that starts on the same line;
//! - anchors `&name` before a value or a block, and aliases `*name` as a whole value;
//! - plain scalars, which may continue on more indented lines (folded with one space), typed as
//!   `true`, `false`, `null`, `~`, an integer, a decimal number, or else a string;
//! - single-quoted scalars (`''` is a quote) and double-quoted scalars with the escapes `\"`,
//!   `\\`, `\n` and `\t`, each on one line;
//! - flow sequences `[a, b]` and flow mappings `{a: b}` on one line, nested.
//!
//! Anything else (tabs, block scalars `|` and `>`, tags, documents, complex keys, a comment
//! after a value, a quoted scalar over several lines) is an error, so the build fails rather
//! than read it wrongly.

use std::collections::BTreeMap;

use serde_json::{Map, Number, Value};

/// One significant line: its indentation and its text.
#[derive(Clone)]
struct Line {
    indent: usize,
    text: String,
    number: usize,
}

/// The reader of one document.
struct Reader {
    lines: Vec<Line>,
    position: usize,
    anchors: BTreeMap<String, Value>,
}

/// The JSON value of the YAML document `text`.
///
/// # Errors
///
/// A message naming the line of the first construct outside the subset.
pub fn parse(text: &str) -> Result<Value, String> {
    let mut lines = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        if raw.contains('\t') {
            return Err(format!("line {}: a tab", index + 1));
        }
        let trimmed = raw.trim_start_matches(' ');
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.contains(" #") || trimmed.starts_with("---") || trimmed.starts_with("...") {
            return Err(format!("line {}: outside the subset", index + 1));
        }
        lines.push(Line {
            indent: raw.len() - trimmed.len(),
            text: trimmed.trim_end().to_owned(),
            number: index + 1,
        });
    }
    let mut reader = Reader {
        lines,
        position: 0,
        anchors: BTreeMap::new(),
    };
    let value = reader.block(0)?;
    match reader.lines.get(reader.position) {
        Some(line) => Err(format!("line {}: unexpected indentation", line.number)),
        None => Ok(value),
    }
}

impl Reader {
    fn current(&self) -> Option<&Line> {
        self.lines.get(self.position)
    }

    /// The block that starts at the current line, indented by `indent`.
    fn block(&mut self, indent: usize) -> Result<Value, String> {
        match self.current() {
            Some(line) if line.indent == indent && is_item(&line.text) => self.sequence(indent),
            Some(line) if line.indent == indent => self.mapping(indent),
            Some(line) => Err(format!("line {}: unexpected indentation", line.number)),
            None => Ok(Value::Null),
        }
    }

    fn sequence(&mut self, indent: usize) -> Result<Value, String> {
        let mut items = Vec::new();
        while let Some(line) = self.current().cloned() {
            if line.indent != indent || !is_item(&line.text) {
                break;
            }
            let rest = line
                .text
                .get(1..)
                .unwrap_or_default()
                .trim_start()
                .to_owned();
            let inner = indent + line.text.len() - rest.len();
            if !rest.is_empty() && !rest.starts_with('&') && key_of(&rest).is_some() {
                let current = self
                    .lines
                    .get_mut(self.position)
                    .ok_or_else(|| format!("line {}: past the end", line.number))?;
                *current = Line {
                    indent: inner,
                    text: rest,
                    number: line.number,
                };
                items.push(self.mapping(inner)?);
            } else {
                self.position += 1;
                items.push(self.value(&rest, indent, line.number)?);
            }
        }
        Ok(Value::Array(items))
    }

    fn mapping(&mut self, indent: usize) -> Result<Value, String> {
        let mut members = Map::new();
        while let Some(line) = self.current().cloned() {
            if line.indent != indent || is_item(&line.text) {
                break;
            }
            let (key, rest) =
                key_of(&line.text).ok_or_else(|| format!("line {}: not a key", line.number))?;
            self.position += 1;
            let value = self.value(&rest, indent, line.number)?;
            if members.insert(key, value).is_some() {
                return Err(format!("line {}: a repeated key", line.number));
            }
        }
        Ok(Value::Object(members))
    }

    /// The value written `rest` after a key or a dash at `indent`, with what follows it.
    fn value(&mut self, rest: &str, indent: usize, number: usize) -> Result<Value, String> {
        if let Some(anchored) = rest.strip_prefix('&') {
            let (name, after) = anchored.split_once(' ').unwrap_or((anchored, ""));
            let value = self.value(after.trim_start(), indent, number)?;
            self.anchors.insert(name.to_owned(), value.clone());
            return Ok(value);
        }
        if let Some(name) = rest.strip_prefix('*') {
            return self
                .anchors
                .get(name)
                .cloned()
                .ok_or_else(|| format!("line {number}: an unknown alias"));
        }
        if rest.is_empty() {
            return match self.current() {
                Some(next) if next.indent > indent => self.block(next.indent),
                Some(next) if next.indent == indent && is_item(&next.text) => self.sequence(indent),
                _ => Ok(Value::Null),
            };
        }
        if rest.starts_with(['[', '{']) {
            let mut flow = Flow { text: rest, at: 0 };
            let value = flow
                .value()
                .map_err(|message| format!("line {number}: {message}"))?;
            return if flow.at == rest.len() {
                Ok(value)
            } else {
                Err(format!("line {number}: text after a flow collection"))
            };
        }
        if rest.starts_with(['\'', '"']) {
            return quoted(rest).map_err(|message| format!("line {number}: {message}"));
        }
        if rest.starts_with(['|', '>', '!', '%', '@', '`', '?']) {
            return Err(format!("line {number}: outside the subset"));
        }
        let mut text = rest.to_owned();
        while let Some(next) = self.current() {
            if next.indent <= indent {
                break;
            }
            text.push(' ');
            text.push_str(&next.text);
            self.position += 1;
        }
        Ok(plain(&text))
    }
}

/// Whether `text` is an item of a block sequence.
fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// The key of a mapping line and the rest of the line after `:`.
fn key_of(text: &str) -> Option<(String, String)> {
    if let Some(quoted_key) = text.strip_prefix('\'') {
        let end = quoted_key.find("':")?;
        let (key, rest) = (quoted_key.get(..end)?, quoted_key.get(end + 2..)?);
        return (rest.is_empty() || rest.starts_with(' '))
            .then(|| (key.replace("''", "'"), rest.trim_start().to_owned()));
    }
    if text.starts_with(['[', '{', '"', '&', '*', '-']) {
        return None;
    }
    let (key, rest) = match text.split_once(": ") {
        Some(parts) => parts,
        None => (text.strip_suffix(':')?, ""),
    };
    (!key.is_empty() && !key.contains(": ")).then(|| (key.to_owned(), rest.trim_start().to_owned()))
}

/// A quoted scalar that is the whole of `text`.
fn quoted(text: &str) -> Result<Value, String> {
    let mut flow = Flow { text, at: 0 };
    let value = flow.quoted()?;
    if flow.at == text.len() {
        Ok(value)
    } else {
        Err("text after a quoted scalar".to_owned())
    }
}

/// A plain scalar, typed.
fn plain(text: &str) -> Value {
    match text {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        "null" | "~" => Value::Null,
        _ => number(text).unwrap_or_else(|| Value::String(text.to_owned())),
    }
}

/// An integer or a decimal number: an optional `-`, digits, and at most one `.` followed by
/// digits.
fn number(text: &str) -> Option<Value> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits =
        |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    if !all_digits(whole) {
        return None;
    }
    if !digits.contains('.') {
        return text.parse::<i64>().ok().map(Value::from);
    }
    if !all_digits(fraction) {
        return None;
    }
    text.parse::<f64>()
        .ok()
        .and_then(Number::from_f64)
        .map(Value::Number)
}

/// A reader of a flow collection or a quoted scalar inside one line.
struct Flow<'a> {
    text: &'a str,
    at: usize,
}

impl Flow<'_> {
    /// The text not read yet.
    fn rest(&self) -> &str {
        self.text.get(self.at..).unwrap_or_default()
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn skip_spaces(&mut self) {
        while self.peek() == Some(' ') {
            self.at += 1;
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.skip_spaces();
        match self.peek() {
            Some('[') => self.sequence(),
            Some('{') => self.mapping(),
            Some('\'' | '"') => self.quoted(),
            Some(_) => Ok(plain(self.plain_text())),
            None => Err("a value is missing".to_owned()),
        }
    }

    fn plain_text(&mut self) -> &str {
        let start = self.at;
        while let Some(character) = self.peek() {
            if matches!(character, ',' | ']' | '}') || self.rest().starts_with(": ") {
                break;
            }
            self.at += character.len_utf8();
        }
        self.text.get(start..self.at).unwrap_or_default().trim_end()
    }

    fn sequence(&mut self) -> Result<Value, String> {
        self.at += 1;
        let mut items = Vec::new();
        loop {
            self.skip_spaces();
            if self.peek() == Some(']') {
                self.at += 1;
                return Ok(Value::Array(items));
            }
            items.push(self.value()?);
            self.separator(']')?;
        }
    }

    fn mapping(&mut self) -> Result<Value, String> {
        self.at += 1;
        let mut members = Map::new();
        loop {
            self.skip_spaces();
            if self.peek() == Some('}') {
                self.at += 1;
                return Ok(Value::Object(members));
            }
            let Value::String(key) = self.value()? else {
                return Err("a key that is not a string".to_owned());
            };
            if !self.rest().starts_with(": ") {
                return Err("a key without a value".to_owned());
            }
            self.at += 2;
            let value = self.value()?;
            members.insert(key, value);
            self.separator('}')?;
        }
    }

    /// After an entry: `, ` or the closing character `end`, which is left in place.
    fn separator(&mut self, end: char) -> Result<(), String> {
        self.skip_spaces();
        match self.peek() {
            Some(',') => {
                self.at += 1;
                Ok(())
            }
            Some(character) if character == end => Ok(()),
            _ => Err("an unclosed flow collection".to_owned()),
        }
    }

    fn quoted(&mut self) -> Result<Value, String> {
        let quote = self.peek().ok_or("a value is missing")?;
        self.at += 1;
        let mut value = String::new();
        loop {
            let character = self.peek().ok_or("an unclosed quoted scalar")?;
            self.at += character.len_utf8();
            match (quote, character) {
                ('\'', '\'') if self.peek() == Some('\'') => {
                    self.at += 1;
                    value.push('\'');
                }
                ('"', '\\') => {
                    let escaped = self.peek().ok_or("an unclosed quoted scalar")?;
                    self.at += escaped.len_utf8();
                    value.push(match escaped {
                        '"' => '"',
                        '\\' => '\\',
                        'n' => '\n',
                        't' => '\t',
                        _ => return Err("an escape outside the subset".to_owned()),
                    });
                }
                (quote, character) if quote == character => return Ok(Value::String(value)),
                (_, character) => value.push(character),
            }
        }
    }
}
