//! The schema of the configuration, derived from the blocks of `spec/reference/configuration.md`
//! (ADM-2.9).
//!
//! The keys of the configuration are those the blocks show. Each key takes the TOML type of the
//! value shown; a list takes the type of its elements, string for an empty list; a string shown as
//! `secret:<name>` takes only a secret reference. The entries of an array of tables follow the
//! union of the keys shown in all its entries.

use std::collections::BTreeMap;

use toml::{Table, Value};

mod later_keys;
mod named_keys;

/// The specification page the schema is derived from, embedded at build time.
const REFERENCE: &str = include_str!("../../../../spec/reference/configuration.md");

/// The prefix of a secret reference (ADM-2.2).
pub const SECRET_PREFIX: &str = "secret:";

/// The TOML types a configuration value can be expected to have (ADM-2.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// A TOML string.
    String,
    /// A TOML integer.
    Integer,
    /// A TOML float.
    Float,
    /// A TOML boolean.
    Boolean,
    /// A TOML array.
    List,
    /// A TOML table, inline or not.
    Table,
}

impl ValueKind {
    /// The name of the type in the message `wrong type, expected <type>`.
    pub fn name(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Integer => "integer",
            Self::Float => "float",
            Self::Boolean => "boolean",
            Self::List => "list",
            Self::Table => "table",
        }
    }
}

/// Whether a string key takes a secret reference (ADM-2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretUse {
    /// The reference shows `secret:<name>`: only a secret reference, by name or by file, is
    /// accepted.
    Required,
    /// A secret reference, or the absolute path of its file as a string (ADM-10.7).
    RequiredOrPath,
    /// The reference shows a plain string: a secret reference is refused.
    NotAllowed,
}

impl SecretUse {
    /// Whether the key holds a secret.
    pub fn is_secret(self) -> bool {
        self != Self::NotAllowed
    }
}

/// What a key accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A string, with or without a secret reference.
    Text(SecretUse),
    /// An integer.
    Integer,
    /// A float.
    Float,
    /// A boolean.
    Boolean,
    /// A list whose elements all have the inner shape.
    List(Box<Shape>),
    /// A table with known keys.
    Table(TableShape),
    /// A table whose keys the deployment names, each entry with the inner shape (ADM-2.9).
    NamedKeys(Box<Shape>),
}

impl Shape {
    /// The TOML type of the shape.
    pub fn kind(&self) -> ValueKind {
        match self {
            Self::Text(_) => ValueKind::String,
            Self::Integer => ValueKind::Integer,
            Self::Float => ValueKind::Float,
            Self::Boolean => ValueKind::Boolean,
            Self::List(_) => ValueKind::List,
            Self::Table(_) | Self::NamedKeys(_) => ValueKind::Table,
        }
    }
}

/// The keys a table accepts, each with its shape.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableShape {
    keys: BTreeMap<String, Shape>,
    /// The keys whose function this version does not offer yet, whatever their value (ADM-2.12).
    later: &'static [&'static str],
}

impl TableShape {
    /// The shape of `key`, or `None` when the key is unknown.
    pub fn get(&self, key: &str) -> Option<&Shape> {
        self.keys.get(key)
    }

    /// The keys that the table accepts in this version, in alphabetical order (ADM-2.11a).
    pub fn accepted(&self) -> Vec<String> {
        let keys = self.keys.keys();
        let offered = keys.filter(|key| !self.later.contains(&key.as_str()));
        offered.cloned().collect()
    }

    /// Every key with its shape.
    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Shape)> {
        self.keys.iter()
    }
}

/// The schema of the whole configuration: the shape of the root table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schema {
    root: TableShape,
}

impl Schema {
    /// The shape of the root table.
    pub fn root(&self) -> &TableShape {
        &self.root
    }
}

/// A block of the reference that the schema cannot be derived from.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the defects are read by the tests that keep the reference sound"
    )
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchemaDefect {
    /// The block, counted from 0, is not valid TOML.
    BlockNotValidToml(usize),
    /// The value shown at this key has a type no configuration value can have (a date-time).
    UnsupportedValue(String),
    /// Two values shown for this key, or two elements of one list, have different shapes.
    Conflict(String),
    /// A table whose keys the deployment names is not shown, or is shown without an entry.
    NamedTableNotShown(String),
}

/// The schema and every defect found while deriving it.
pub struct Derivation {
    /// The schema, made of every block and key that had no defect.
    pub schema: Schema,
    /// The defects; empty for a sound reference.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "the defects are read by the tests that keep the reference sound"
        )
    )]
    pub defects: Vec<SchemaDefect>,
}

/// Derive the schema from the embedded `spec/reference/configuration.md`, with the tables whose
/// keys the deployment names (ADM-2.9).
pub fn reference() -> Derivation {
    let mut derivation = derive(REFERENCE);
    named_keys::apply(&mut derivation.schema.root, &mut derivation.defects);
    later_keys::apply(&mut derivation.schema.root);
    derivation
}

/// Derive the schema from the `toml` blocks of a Markdown page.
pub fn derive(page: &str) -> Derivation {
    let mut schema = Schema::default();
    let mut defects = Vec::new();
    for (index, block) in toml_blocks(page).iter().enumerate() {
        match block.parse::<Table>() {
            Ok(table) => {
                let shape = table_shape(&table, "", &mut defects);
                merge_tables(&mut schema.root, shape, "", &mut defects);
            }
            Err(_) => defects.push(SchemaDefect::BlockNotValidToml(index)),
        }
    }
    Derivation { schema, defects }
}

/// The text of every block of the page fenced with ```` ```toml ````, in order.
fn toml_blocks(page: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in page.lines() {
        match (&mut current, line.trim_end()) {
            (None, "```toml") => current = Some(String::new()),
            (Some(_), "```") => blocks.extend(current.take()),
            (Some(block), text) => {
                block.push_str(text);
                block.push('\n');
            }
            (None, _) => {}
        }
    }
    blocks
}

fn join(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}

fn table_shape(table: &Table, prefix: &str, defects: &mut Vec<SchemaDefect>) -> TableShape {
    let mut shape = TableShape::default();
    for (key, value) in table {
        let path = join(prefix, key);
        if let Some(value_shape) = value_shape(value, &path, defects) {
            shape.keys.insert(key.clone(), value_shape);
        }
    }
    shape
}

fn value_shape(value: &Value, path: &str, defects: &mut Vec<SchemaDefect>) -> Option<Shape> {
    match value {
        Value::String(text) if text.starts_with(SECRET_PREFIX) => {
            Some(Shape::Text(SecretUse::Required))
        }
        Value::String(_) => Some(Shape::Text(SecretUse::NotAllowed)),
        Value::Integer(_) => Some(Shape::Integer),
        Value::Float(_) => Some(Shape::Float),
        Value::Boolean(_) => Some(Shape::Boolean),
        Value::Datetime(_) => {
            defects.push(SchemaDefect::UnsupportedValue(path.to_owned()));
            None
        }
        Value::Array(items) => Some(list_shape(items, path, defects)),
        Value::Table(table) => Some(Shape::Table(table_shape(table, path, defects))),
    }
}

fn list_shape(items: &[Value], path: &str, defects: &mut Vec<SchemaDefect>) -> Shape {
    let element_path = format!("{path}[]");
    let mut element: Option<Shape> = None;
    for item in items {
        let Some(item_shape) = value_shape(item, &element_path, defects) else {
            continue;
        };
        match element.as_mut() {
            None => element = Some(item_shape),
            Some(current) => merge_shapes(current, item_shape, &element_path, defects),
        }
    }
    let element = element.unwrap_or(Shape::Text(SecretUse::NotAllowed));
    Shape::List(Box::new(element))
}

fn merge_shapes(target: &mut Shape, source: Shape, path: &str, defects: &mut Vec<SchemaDefect>) {
    match (target, source) {
        (Shape::Table(target), Shape::Table(source)) => merge_tables(target, source, path, defects),
        (Shape::NamedKeys(target), Shape::NamedKeys(source)) => {
            merge_shapes(target, *source, &format!("{path}.*"), defects);
        }
        (Shape::List(target), Shape::List(source)) => {
            merge_shapes(target, *source, &format!("{path}[]"), defects);
        }
        (target, source) if *target == source => {}
        _ => defects.push(SchemaDefect::Conflict(path.to_owned())),
    }
}

fn merge_tables(
    target: &mut TableShape,
    source: TableShape,
    prefix: &str,
    defects: &mut Vec<SchemaDefect>,
) {
    for (key, shape) in source.keys {
        let path = join(prefix, &key);
        match target.keys.get_mut(&key) {
            Some(existing) => merge_shapes(existing, shape, &path, defects),
            None => {
                target.keys.insert(key, shape);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema_of(blocks: &str) -> Derivation {
        derive(blocks)
    }

    fn table(shape: &Shape) -> &TableShape {
        match shape {
            Shape::Table(table) => table,
            other => panic!("expected a table, got {other:?}"),
        }
    }

    #[test]
    fn adm_2_9_the_reference_derives_without_defects() {
        let derivation = reference();
        assert_eq!(derivation.defects, Vec::new());
        let root = derivation.schema.root();
        assert_eq!(
            root.get("environment"),
            Some(&Shape::Text(SecretUse::NotAllowed))
        );
        let sessions = table(root.get("sessions").expect("sessions is shown"));
        assert_eq!(
            sessions.get("signing_key"),
            Some(&Shape::Text(SecretUse::Required))
        );
    }

    #[test]
    fn adm_2_9_tables_whose_keys_the_deployment_names() {
        let derivation = reference();
        let root = derivation.schema.root();
        let executors = table(root.get("executors").expect("executors is shown"));
        for engine in ["clickhouse", "duckdb"] {
            let engine = table(executors.get(engine).expect("the engine is shown"));
            let Some(Shape::NamedKeys(source)) = engine.get("sources") else {
                panic!("sources take keys the deployment names");
            };
            assert_ne!(table(source), &TableShape::default());
        }
        let Some(Shape::List(issuer)) =
            table(root.get("identity").expect("identity")).get("issuers")
        else {
            panic!("issuers is a list");
        };
        let issuer = table(issuer);
        for key in ["roles_map", "attributes"] {
            assert_eq!(
                issuer.get(key),
                Some(&Shape::NamedKeys(Box::new(Shape::Text(
                    SecretUse::NotAllowed
                ))))
            );
        }
        let lanes = table(
            table(root.get("limits").expect("limits"))
                .get("lanes")
                .expect("lanes"),
        );
        assert_eq!(lanes.get("other"), None);
    }

    #[test]
    fn adm_2_9_only_toml_blocks_count() {
        let derivation =
            schema_of("```toml\na = 1\n```\n\n```rust\nb = 2\n```\n\n```\nc = 3\n```\n");
        let root = derivation.schema.root();
        assert_eq!(root.get("a"), Some(&Shape::Integer));
        assert_eq!(root.get("b"), None);
        assert_eq!(root.get("c"), None);
    }

    #[test]
    fn adm_2_9_each_value_takes_its_toml_type() {
        let derivation = schema_of("```toml\ns = \"x\"\ni = 1\nf = 1.5\nb = true\n[t]\n```\n");
        let root = derivation.schema.root();
        assert_eq!(root.get("s").map(Shape::kind), Some(ValueKind::String));
        assert_eq!(root.get("i").map(Shape::kind), Some(ValueKind::Integer));
        assert_eq!(root.get("f").map(Shape::kind), Some(ValueKind::Float));
        assert_eq!(root.get("b").map(Shape::kind), Some(ValueKind::Boolean));
        assert_eq!(root.get("t"), Some(&Shape::Table(TableShape::default())));
    }

    #[test]
    fn adm_2_9_lists_take_their_element_type_and_string_when_empty() {
        let derivation = schema_of("```toml\nnumbers = [1, 2]\nempty = []\n```\n");
        let root = derivation.schema.root();
        assert_eq!(
            root.get("numbers"),
            Some(&Shape::List(Box::new(Shape::Integer)))
        );
        assert_eq!(
            root.get("empty"),
            Some(&Shape::List(Box::new(Shape::Text(SecretUse::NotAllowed))))
        );
    }

    #[test]
    fn adm_2_2_secret_references_are_marked() {
        let derivation = schema_of("```toml\nkey = \"secret:name\"\nplain = \"secretive\"\n```\n");
        let root = derivation.schema.root();
        assert_eq!(root.get("key"), Some(&Shape::Text(SecretUse::Required)));
        assert_eq!(root.get("plain"), Some(&Shape::Text(SecretUse::NotAllowed)));
    }

    #[test]
    fn adm_2_9_entries_of_an_array_of_tables_take_the_union_of_their_keys() {
        let derivation = schema_of(
            "```toml\n[[items]]\nid = \"a\"\nsize = 1\n\n[[items]]\nid = \"b\"\nname = \"c\"\n```\n",
        );
        let Some(Shape::List(element)) = derivation.schema.root().get("items") else {
            panic!("items is a list");
        };
        let entry = table(element);
        assert_eq!(entry.get("id"), Some(&Shape::Text(SecretUse::NotAllowed)));
        assert_eq!(entry.get("size"), Some(&Shape::Integer));
        assert_eq!(entry.get("name"), Some(&Shape::Text(SecretUse::NotAllowed)));
    }

    #[test]
    fn adm_2_9_blocks_are_merged_table_by_table() {
        let derivation = schema_of("```toml\n[a]\nx = 1\n```\n\n```toml\n[a]\ny = true\n```\n");
        let a = table(derivation.schema.root().get("a").expect("a is shown"));
        assert_eq!(a.get("x"), Some(&Shape::Integer));
        assert_eq!(a.get("y"), Some(&Shape::Boolean));
        assert_eq!(derivation.defects, Vec::new());
    }

    #[test]
    fn adm_2_9_defects_of_the_reference_are_reported() {
        let derivation = schema_of(
            "```toml\na = 1\n```\n\n```toml\na = \"x\"\nlist = [1, \"y\"]\nwhen = 1979-05-27\n```\n\n```toml\n= =\n```\n",
        );
        assert_eq!(
            derivation.defects,
            vec![
                SchemaDefect::Conflict("list[]".to_owned()),
                SchemaDefect::UnsupportedValue("when".to_owned()),
                SchemaDefect::Conflict("a".to_owned()),
                SchemaDefect::BlockNotValidToml(2),
            ]
        );
    }
}
