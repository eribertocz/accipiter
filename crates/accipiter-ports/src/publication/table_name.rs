//! The parts of the `name` of a table, which is an SQL qualified name (EXD-4.1, Menura E6-4.3).

use std::iter::Peekable;
use std::str::Chars;

/// The name of a table, as a plan and a manifest write it, without the quotes that delimit its
/// parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableName {
    /// The first of three parts; `None` for a table of the default database.
    pub database: Option<String>,
    /// The schema.
    pub schema: String,
    /// The table.
    pub table: String,
}

impl TableName {
    /// Reads `text`; `None` when it is not a qualified name of two or three parts.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        let mut parts = qualified_name(text)?.into_iter();
        let (first, second, third) = (parts.next()?, parts.next()?, parts.next());
        if parts.next().is_some() {
            return None;
        }
        Some(match third {
            Some(table) => Self {
                database: Some(first),
                schema: second,
                table,
            },
            None => Self {
                database: None,
                schema: first,
                table: second,
            },
        })
    }
}

/// The parts of `text`, or `None` when one is empty or its quotes are not well formed.
fn qualified_name(text: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    let mut characters = text.chars().peekable();
    loop {
        skip_spaces(&mut characters);
        let part = match characters.next_if_eq(&'"') {
            Some(_) => quoted_part(&mut characters)?,
            None => bare_part(&mut characters),
        };
        if part.is_empty() {
            return None;
        }
        parts.push(part);
        skip_spaces(&mut characters);
        match characters.next() {
            None => return Some(parts),
            Some('.') => {}
            Some(_) => return None,
        }
    }
}

fn skip_spaces(characters: &mut Peekable<Chars<'_>>) {
    while characters.next_if(|next| next.is_whitespace()).is_some() {}
}

/// A part without quotes around it: the text up to the next dot, without the spaces at its end.
fn bare_part(characters: &mut Peekable<Chars<'_>>) -> String {
    let mut part = String::new();
    while let Some(character) = characters.next_if(|next| *next != '.') {
        part.push(character);
    }
    part.trim_end().to_owned()
}

/// A quoted part, after its opening quote; `None` when it has no closing one.
fn quoted_part(characters: &mut Peekable<Chars<'_>>) -> Option<String> {
    let mut part = String::new();
    loop {
        match characters.next()? {
            '"' if characters.next_if_eq(&'"').is_none() => return Some(part),
            character => part.push(character),
        }
    }
}
