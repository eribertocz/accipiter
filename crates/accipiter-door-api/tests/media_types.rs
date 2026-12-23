//! Every answer of the API door has a media type that `doors/api/openapi.yaml` declares for its
//! route and its status, and none is `text/html` (ADM-1.6, API-8).

#![cfg(test)]

mod common;

use accipiter_door_api::description::OPENAPI_JSON;
use accipiter_door_api::routes::ROUTES;
use common::*;
use serde_json::Value;

/// The description, as the door serves it.
fn description() -> Value {
    serde_json::from_slice(OPENAPI_JSON).unwrap()
}

/// `value`, or the object its local `$ref` names in `document`.
fn resolved<'a>(document: &'a Value, value: &'a Value) -> &'a Value {
    match value.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let pointer = reference.trim_start_matches('#');
            resolved(document, document.pointer(pointer).unwrap())
        }
        None => value,
    }
}

/// The media types the description declares for `method` on `path` with `status`, from the
/// response of that status or the default one; `None` when it declares no such response.
fn declared(document: &Value, path: &str, method: &str, status: u16) -> Option<Vec<String>> {
    let responses = &document["paths"][path][method]["responses"];
    let response = responses
        .get(status.to_string())
        .or_else(|| responses.get("default"))?;
    let content = resolved(document, response).get("content");
    Some(
        content
            .and_then(Value::as_object)
            .map_or_else(Vec::new, |types| types.keys().cloned().collect()),
    )
}

/// The path of `template` with each parameter replaced by an invented value.
fn concrete(template: &str) -> String {
    template
        .split('/')
        .map(|segment| {
            if segment.starts_with('{') {
                "01890a5d-ac96-774b-bcce-b302099a8057"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[test]
fn adm_1_6_every_answer_has_a_media_type_the_description_declares_and_none_is_html() {
    let document = description();
    let door = Harness::start(Mode::Direct);
    let tokens = [None, Some(bearer(ALL_TOKEN)), Some(bearer(ADMIN_TOKEN))];
    for route in ROUTES {
        let (template, method) = (route.path().as_str(), route.method());
        let path = concrete(template);
        for token in &tokens {
            let mut headers = vec![("accept", "text/html, */*")];
            if let Some(token) = token {
                headers.push(("authorization", token.as_str()));
            }
            let body = if method.http_name() == "POST" {
                headers.push(("content-type", "application/json"));
                "{}"
            } else {
                ""
            };
            let reply = door.send(request(method.http_name(), &path, &headers, body));
            let status = reply.status.as_u16();
            let found = reply.header("content-type").map(|value| {
                value
                    .split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            });
            let declared = declared(&document, template, method.as_str(), status);
            let declared = declared.unwrap_or_else(|| {
                panic!(
                    "{} {template} answers {status}, not declared",
                    method.as_str()
                )
            });
            match found {
                Some(found) => {
                    assert!(!found.contains("html"), "{template}: {found}");
                    assert!(
                        declared.contains(&found),
                        "{} {template} {status}: {found} is not one of {declared:?}",
                        method.as_str()
                    );
                }
                None => assert!(
                    reply.body.is_empty(),
                    "{template} {status}: a body without a type"
                ),
            }
        }
    }
}
