//! The YAML subset the build script reads: what it accepts and what makes the build fail.

use serde_json::json;

use crate::yaml_subset::parse;

#[test]
fn api_8_1_the_subset_reads_mappings_sequences_anchors_and_flows() {
    let text = "\
info:
  title: Test
  description: A text that
    goes on.
security:
- token: []
paths:
  /v1/a:
    get:
      parameters: &shared
      - &first
        name: id
        required: true
      x-scopes:
      - accipiter:query
      responses:
        '200':
          schema: {type: [integer, 'null'], minimum: 0}
  /v1/b:
    get:
      parameters: *shared
      summary: 'It''s: here'
      version: 1.5
";
    let value = parse(text).unwrap();
    assert_eq!(value["info"]["description"], "A text that goes on.");
    assert_eq!(value["security"], json!([{"token": []}]));
    let parameters = json!([{"name": "id", "required": true}]);
    assert_eq!(value["paths"]["/v1/a"]["get"]["parameters"], parameters);
    assert_eq!(value["paths"]["/v1/b"]["get"]["parameters"], parameters);
    assert_eq!(
        value["paths"]["/v1/a"]["get"]["x-scopes"],
        json!(["accipiter:query"])
    );
    assert_eq!(
        value["paths"]["/v1/a"]["get"]["responses"]["200"]["schema"],
        json!({"type": ["integer", "null"], "minimum": 0})
    );
    assert_eq!(value["paths"]["/v1/b"]["get"]["summary"], "It's: here");
    assert_eq!(value["paths"]["/v1/b"]["get"]["version"], json!(1.5));
}

#[test]
fn api_8_1_anything_outside_the_subset_fails() {
    for text in [
        "a:\n\tb: 1\n",
        "a: |\n  text\n",
        "a: >\n  text\n",
        "a: !tag value\n",
        "---\na: 1\n",
        "a: 1 # comment\n",
        "a: *unknown\n",
        "a: [1, 2\n",
        "a: 'open\n",
        "a: 1\na: 2\n",
        "a:\n    b: 1\n  c: 2\n",
    ] {
        assert!(parse(text).is_err(), "{text:?}");
    }
}
