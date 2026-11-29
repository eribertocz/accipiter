//! Print the route table of the API door, one JSON object per line:
//! `{"method":"post","path":"/v1/query","operation":"query","scopes":["accipiter:query"],`
//! `"query_parameters":[],"since":"0.3.0"}`.
//!
//! The `openapi` check reads this output (API-8.2). The JSON is written by hand, so the door
//! needs no serialization dependency.

#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;

use accipiter_door_api::route::Route;
use accipiter_door_api::routes::ROUTES;

/// Print the table; fail, without panicking, if the output cannot be written.
fn main() -> ExitCode {
    match print_routes(&mut io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// Write one line per route of the table to `output`.
fn print_routes(output: &mut impl Write) -> io::Result<()> {
    for route in ROUTES {
        writeln!(output, "{}", json_line(*route))?;
    }
    output.flush()
}

/// The JSON object of one route, with its keys in a fixed order.
fn json_line(route: Route) -> String {
    let scopes: Vec<&str> = route.scopes().iter().map(|scope| scope.name()).collect();
    format!(
        "{{\"method\":{},\"path\":{},\"operation\":{},\"scopes\":{},\"query_parameters\":{},\"since\":{}}}",
        json_string(route.method().as_str()),
        json_string(route.path().as_str()),
        json_string(route.operation()),
        json_list(&scopes),
        json_list(route.query_parameters()),
        json_string(&route.since().to_string()),
    )
}

/// A JSON array of strings.
fn json_list(items: &[&str]) -> String {
    let literals: Vec<String> = items.iter().map(|item| json_string(item)).collect();
    format!("[{}]", literals.join(","))
}

/// A JSON string literal of `text`, with quotes, backslashes and control characters escaped.
fn json_string(text: &str) -> String {
    let mut literal = String::with_capacity(text.len() + 2);
    literal.push('"');
    for character in text.chars() {
        match character {
            '"' => literal.push_str("\\\""),
            '\\' => literal.push_str("\\\\"),
            control if u32::from(control) < 0x20 => {
                literal.push_str("\\u00");
                literal.push(hex_digit(u32::from(control) >> 4));
                literal.push(hex_digit(u32::from(control) & 0xf));
            }
            other => literal.push(other),
        }
    }
    literal.push('"');
    literal
}

/// The lower-case hexadecimal digit of `value`, which is below 16.
fn hex_digit(value: u32) -> char {
    char::from_digit(value, 16).unwrap_or('0')
}

#[cfg(test)]
mod tests {
    use super::{json_line, json_string};
    use accipiter_core::Scope;
    use accipiter_door_api::route::{Method, PathTemplate, Route, Version};

    #[test]
    fn api_8_2_route_is_printed_as_one_json_object() {
        let route = Route::new(
            Method::Post,
            PathTemplate::new("/v1/values"),
            "fieldValues",
            &[Scope::Discover, Scope::Query],
            Version::new(0, 3, 0),
        )
        .with_query_parameters(&["page"]);
        assert_eq!(
            json_line(route),
            concat!(
                r#"{"method":"post","path":"/v1/values","operation":"fieldValues","#,
                r#""scopes":["accipiter:discover","accipiter:query"],"#,
                r#""query_parameters":["page"],"since":"0.3.0"}"#
            )
        );
    }

    #[test]
    fn api_8_2_json_string_escapes_quotes_backslashes_and_controls() {
        assert_eq!(json_string("a\"b\\c\u{1}"), r#""a\"b\\c\u0001""#);
    }
}
