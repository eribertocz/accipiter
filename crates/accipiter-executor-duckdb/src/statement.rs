//! The second barrier of EXD-5.7: the SQL of a plan is a single read query, a `SELECT`,
//! optionally preceded by `WITH` (Menura PLN-2.3), before the engine sees it.
//!
//! The text is scanned, not parsed: string literals, quoted identifiers, dollar-quoted strings
//! and comments are skipped, and the statement must start with `SELECT` or `WITH` and contain
//! no `;` other than at its end. A text the scan cannot follow to its end, such as an
//! unterminated literal, is refused. The engine prepares a statement only after this check,
//! since preparing a text of several statements would execute all but the last.

/// The plan is not a single read query (EXD-5.7): `ACC_EXD_NOT_A_QUERY`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotAQuery;

/// Checks that `sql` is a single read query.
///
/// # Errors
///
/// [`NotAQuery`] for any other text.
pub fn check_single_read_query(sql: &str) -> Result<(), NotAQuery> {
    let tokens = scan(sql)?;
    let first_word = tokens.first().map(|token| match token {
        Token::Word(word) => word.to_ascii_uppercase(),
        Token::Other | Token::Semicolon => String::new(),
    });
    if !matches!(first_word.as_deref(), Some("SELECT" | "WITH")) {
        return Err(NotAQuery);
    }
    let last_statement_token = tokens
        .iter()
        .rposition(|token| !matches!(token, Token::Semicolon))
        .ok_or(NotAQuery)?;
    if tokens
        .iter()
        .take(last_statement_token)
        .any(|token| *token == Token::Semicolon)
    {
        return Err(NotAQuery);
    }
    Ok(())
}

/// What the scan keeps of a text: words, `;` and anything else.
#[derive(Debug, PartialEq, Eq)]
enum Token {
    Word(String),
    Semicolon,
    Other,
}

fn scan(sql: &str) -> Result<Vec<Token>, NotAQuery> {
    let characters: Vec<char> = sql.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while let Some(&character) = characters.get(index) {
        let next = characters.get(index + 1).copied();
        let (end, token) = match character {
            _ if character.is_whitespace() => (index + 1, None),
            '-' if next == Some('-') => (line_end(&characters, index), None),
            '/' if next == Some('*') => (comment_end(&characters, index)?, None),
            '\'' | '"' => (
                quoted_end(&characters, index, character, false)?,
                Some(Token::Other),
            ),
            'e' | 'E' if next == Some('\'') => (
                quoted_end(&characters, index + 1, '\'', true)?,
                Some(Token::Other),
            ),
            '$' => (dollar_end(&characters, index)?, Some(Token::Other)),
            ';' => (index + 1, Some(Token::Semicolon)),
            _ if character.is_alphabetic() || character == '_' => {
                let end = word_end(&characters, index);
                (
                    end,
                    Some(Token::Word(
                        characters.iter().take(end).skip(index).collect(),
                    )),
                )
            }
            _ => (index + 1, Some(Token::Other)),
        };
        tokens.extend(token);
        index = end;
    }
    Ok(tokens)
}

fn word_end(characters: &[char], start: usize) -> usize {
    characters
        .iter()
        .skip(start)
        .position(|character| !(character.is_alphanumeric() || *character == '_'))
        .map_or(characters.len(), |offset| start + offset)
}

fn line_end(characters: &[char], start: usize) -> usize {
    characters
        .iter()
        .skip(start)
        .position(|character| *character == '\n')
        .map_or(characters.len(), |offset| start + offset + 1)
}

fn comment_end(characters: &[char], start: usize) -> Result<usize, NotAQuery> {
    let mut index = start + 2;
    while index + 1 < characters.len() {
        if characters.get(index) == Some(&'*') && characters.get(index + 1) == Some(&'/') {
            return Ok(index + 2);
        }
        index += 1;
    }
    Err(NotAQuery)
}

/// The end of a literal opened by `quote` at `start`: a doubled quote stays inside, and so
/// does a quote after a backslash when `backslash_escapes`.
fn quoted_end(
    characters: &[char],
    start: usize,
    quote: char,
    backslash_escapes: bool,
) -> Result<usize, NotAQuery> {
    let mut index = start + 1;
    while let Some(&character) = characters.get(index) {
        if backslash_escapes && character == '\\' {
            index += 2;
        } else if character == quote {
            if characters.get(index + 1) == Some(&quote) {
                index += 2;
            } else {
                return Ok(index + 1);
            }
        } else {
            index += 1;
        }
    }
    Err(NotAQuery)
}

/// The end of a dollar-quoted string `$tag$…$tag$`, or of a parameter `$n`.
fn dollar_end(characters: &[char], start: usize) -> Result<usize, NotAQuery> {
    let tag_end = characters
        .iter()
        .skip(start + 1)
        .position(|character| !(character.is_alphanumeric() || *character == '_'))
        .map_or(characters.len(), |offset| start + 1 + offset);
    let tag: Vec<char> = characters
        .iter()
        .take(tag_end)
        .skip(start)
        .copied()
        .collect();
    let is_parameter = tag.len() > 1 && tag.iter().skip(1).all(char::is_ascii_digit);
    if characters.get(tag_end) != Some(&'$') || is_parameter {
        return Ok(tag_end);
    }
    let mut delimiter = tag;
    delimiter.push('$');
    let body_start = tag_end + 1;
    (body_start..=characters.len().saturating_sub(delimiter.len()))
        .find(|&index| characters.get(index..index + delimiter.len()) == Some(delimiter.as_slice()))
        .map(|index| index + delimiter.len())
        .ok_or(NotAQuery)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exd_5_7_a_select_or_a_with_query_passes() {
        for sql in [
            "SELECT 1",
            "  select 1;",
            "WITH a AS (SELECT 1) SELECT * FROM a;\n  ",
            "-- the plan\nSELECT ';' AS \"a;b\", $1, $$;$$ FROM t /* ; */",
            "SELECT E'it\\'s;' AS x",
            "SELECT E'\\'; DROP TABLE t; --' AS x",
        ] {
            assert_eq!(check_single_read_query(sql), Ok(()), "{sql}");
        }
    }

    #[test]
    fn exd_5_7_anything_but_a_single_read_query_is_refused() {
        for sql in [
            "",
            ";",
            "INSERT INTO t VALUES (1)",
            "SELECT 1; SELECT 2",
            "SELECT 1; DROP TABLE t",
            "ATTACH 'x' AS y",
            "COPY t TO 'file'",
            "PRAGMA version",
            "SET threads = 1",
            "SELECT 'unterminated",
            "SELECT 1 /* open",
            "(SELECT 1)",
        ] {
            assert_eq!(check_single_read_query(sql), Err(NotAQuery), "{sql}");
        }
    }
}
