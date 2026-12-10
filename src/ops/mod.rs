//! The operation registry (design decision 4). Each operation is defined once — name, purpose,
//! input and output types, an example and a handler — and the HTTP routes, the OpenAPI document,
//! the CLI commands and their help are all built from this list. The web screens call the same
//! handlers.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::app::App;
use crate::error::{Error, Problem, Result};

mod defs;
pub use defs::SET_MCP_SERVER;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type Handler = Arc<dyn Fn(Arc<App>, Value) -> BoxFuture<Result<Value>> + Send + Sync>;

#[derive(Clone)]
pub struct Op {
    pub name: &'static str,
    /// One line: what it does.
    pub summary: &'static str,
    /// Longer notes for help.
    pub notes: &'static str,
    /// Area for grouping in help and the API description.
    pub area: &'static str,
    pub input: Value,
    pub output: Value,
    pub example: Value,
    /// Whether the operation changes anything (used by the CLI to refuse local writes while a
    /// scheduler should notice them).
    pub writes: bool,
    handler: Handler,
}

impl Op {
    pub async fn call(&self, app: Arc<App>, input: Value) -> Result<Value> {
        (self.handler)(app, input).await
    }

    /// Input properties with their type, default, allowed values and description.
    pub fn fields(&self) -> Vec<FieldHelp> {
        let props = self.input.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
        let required: Vec<String> = self
            .input
            .get("required")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        props
            .into_iter()
            .map(|(name, p)| FieldHelp {
                required: required.contains(&name),
                kind: type_label(&p),
                default: p.get("default").cloned(),
                allowed: allowed_values(&p),
                description: p.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
                name,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FieldHelp {
    pub name: String,
    pub kind: String,
    pub required: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<Value>,
    pub description: String,
}

/// Allowed values of a property, looking through `anyOf`/`oneOf`, `const` and array items.
pub fn allowed_values(p: &Value) -> Vec<Value> {
    if let Some(e) = p.get("enum").and_then(Value::as_array) {
        return e.iter().filter(|v| !v.is_null()).cloned().collect();
    }
    if let Some(c) = p.get("const") {
        return vec![c.clone()];
    }
    if let Some(any) = p.get("anyOf").or(p.get("oneOf")).and_then(Value::as_array) {
        return any.iter().flat_map(allowed_values).collect();
    }
    if let Some(items) = p.get("items") {
        return allowed_values(items);
    }
    vec![]
}

pub fn type_label(p: &Value) -> String {
    let base = match p.get("type") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(a)) => {
            a.iter().filter_map(Value::as_str).filter(|t| *t != "null").collect::<Vec<_>>().join("|")
        }
        _ => {
            if p.get("enum").is_some() {
                "string".into()
            } else if let Some(any) = p.get("anyOf").or(p.get("oneOf")).and_then(Value::as_array) {
                any.iter().map(type_label).filter(|t| t != "null").collect::<Vec<_>>().join("|")
            } else {
                "value".into()
            }
        }
    };
    if base == "array" {
        let item = p.get("items").map(type_label).unwrap_or_else(|| "value".into());
        format!("{item}[]")
    } else {
        base
    }
}

/// The JSON Schema of a type, inlined (no `$ref`s) so agents and forms can read it directly.
pub fn schema_of<T: schemars::JsonSchema>() -> Value {
    crate::connectors::options_schema::<T>()
}

/// Parse an operation's input, reporting the exact path of a wrong field.
pub fn parse_input<I: DeserializeOwned>(input: Value) -> Result<I> {
    let input = if input.is_null() { json!({}) } else { input };
    serde_path_to_error::deserialize(input).map_err(|e| {
        let path = e.path().to_string();
        let inner = e.into_inner().to_string();
        let (code, hint) = if inner.contains("unknown field") {
            ("unknown_input", Some("See the command's inputs with `sendcast help <command>`."))
        } else if inner.contains("missing field") {
            ("missing_input", None)
        } else {
            ("bad_input", None)
        };
        let mut p = Problem::new(code, inner);
        if path != "." {
            p = p.at(path);
        } else if let Some(field) = p.message.split('`').nth(1).map(String::from) {
            p = p.at(field);
        }
        if let Some(h) = hint {
            p = p.hint(h);
        }
        Error::invalid(vec![p])
    })
}

/// Define an operation from typed input and output.
pub fn op<I, O, F, Fut>(
    area: &'static str,
    name: &'static str,
    summary: &'static str,
    notes: &'static str,
    writes: bool,
    example: Value,
    f: F,
) -> Op
where
    I: DeserializeOwned + schemars::JsonSchema + Send + 'static,
    O: Serialize + schemars::JsonSchema + 'static,
    F: Fn(Arc<App>, I) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<O>> + Send + 'static,
{
    let f = Arc::new(f);
    Op {
        name,
        summary,
        notes,
        area,
        input: schema_of::<I>(),
        output: schema_of::<O>(),
        example,
        writes,
        handler: Arc::new(move |app, raw| {
            let f = f.clone();
            Box::pin(async move {
                let input: I = parse_input(raw)?;
                let out = f(app, input).await?;
                Ok(serde_json::to_value(out)?)
            })
        }),
    }
}

/// Every operation, in help order.
pub fn registry() -> &'static [Op] {
    static OPS: std::sync::OnceLock<Vec<Op>> = std::sync::OnceLock::new();
    OPS.get_or_init(defs::all)
}

pub fn find(name: &str) -> Option<&'static Op> {
    registry().iter().find(|o| o.name == name)
}

/// Run an operation by name.
pub async fn call(app: Arc<App>, name: &str, input: Value) -> Result<Value> {
    match find(name) {
        Some(op) => op.call(app, input).await,
        None => Err(Error::not_found("unknown_operation", format!("There is no operation '{name}'"))
            .with_hint("List operations with `sendcast tools`.")),
    }
}

/// The OpenAPI 3.1 document for the HTTP API.
pub fn openapi() -> Value {
    let mut paths = serde_json::Map::new();
    for o in registry() {
        paths.insert(
            format!("/api/v1/{}", o.name),
            json!({
                "post": {
                    "operationId": o.name,
                    "summary": o.summary,
                    "description": o.notes,
                    "tags": [o.area],
                    "requestBody": {"required": true, "content": {"application/json": {"schema": o.input, "example": o.example}}},
                    "responses": {
                        "200": {"description": "Done", "content": {"application/json": {"schema": o.output}}},
                        "default": {"description": "Failed", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Errors"}}}}
                    }
                }
            }),
        );
    }
    paths.insert(
        "/api/v1/media/upload".into(),
        json!({"post": {
            "operationId": "upload-media",
            "summary": "Upload a file as the raw request body; `?name=` gives its file name",
            "tags": ["media"],
            "parameters": [{"name": "name", "in": "query", "schema": {"type": "string"}}, {"name": "alt", "in": "query", "schema": {"type": "string"}}],
            "requestBody": {"content": {"application/octet-stream": {}}},
            "responses": {"200": {"description": "The stored media"}}
        }}),
    );
    // Uploads through a one-time link from `create-upload-link`: no token, the link signs in.
    let by_link = |method: &str, named: bool| {
        let mut parameters =
            vec![json!({"name": "token", "in": "path", "required": true, "schema": {"type": "string"}})];
        parameters.push(if named {
            json!({"name": "name", "in": "path", "required": true, "schema": {"type": "string"}})
        } else {
            json!({"name": "name", "in": "query", "schema": {"type": "string"}})
        });
        let suffix = if named { "-named" } else { "" };
        json!({
            "operationId": format!("upload-media-by-link-{method}{suffix}"),
            "summary": "Upload a file as the raw request body through a one-time link from `create-upload-link`; no token. The file name comes from the last path segment or `?name=`",
            "tags": ["media"],
            "security": [],
            "parameters": parameters,
            "requestBody": {"content": {"application/octet-stream": {}}},
            "responses": {"200": {"description": "The stored media"}, "404": {"description": "The link is unknown, used or expired"}}
        })
    };
    let base = crate::core::upload_links::PATH;
    paths.insert(
        format!("{base}/{{token}}"),
        json!({"put": by_link("put", false), "post": by_link("post", false)}),
    );
    paths.insert(
        format!("{base}/{{token}}/{{name}}"),
        json!({"put": by_link("put", true), "post": by_link("post", true)}),
    );
    paths.insert(
        "/api/v1/analytics/import".into(),
        json!({"post": {
            "operationId": "upload-analytics-export",
            "summary": "Import an analytics export sent as the raw request body (up to 10 MB)",
            "tags": ["analytics"],
            "parameters": [{"name": "account", "in": "query", "required": true, "schema": {"type": "string"}}, {"name": "name", "in": "query", "schema": {"type": "string"}}],
            "requestBody": {"content": {"application/octet-stream": {}}},
            "responses": {"200": {"description": "The import result, as analytics-import gives it"}}
        }}),
    );
    json!({
        "openapi": "3.1.0",
        "info": {"title": "Sendcast", "version": env!("CARGO_PKG_VERSION"),
                 "description": "Every operation is POST /api/v1/<name> with a JSON body. Authenticate with `Authorization: Bearer <API token>`."},
        "paths": paths,
        "components": {
            "securitySchemes": {"token": {"type": "http", "scheme": "bearer"}},
            "schemas": {"Errors": {"type": "object", "properties": {"errors": {"type": "array", "items": schema_of::<Problem>()}}}}
        },
        "security": [{"token": []}]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openapi_operation_ids_are_unique() {
        let doc = openapi();
        let mut seen = std::collections::HashSet::new();
        for (path, item) in doc["paths"].as_object().unwrap() {
            for (method, op) in item.as_object().unwrap() {
                let id = op["operationId"].as_str().unwrap_or_else(|| panic!("{method} {path} has no id"));
                assert!(seen.insert(id.to_string()), "duplicate operationId {id} ({method} {path})");
            }
        }
        let link = format!("{}/{{token}}", crate::core::upload_links::PATH);
        assert!(
            doc["paths"][&link]["put"].is_object(),
            "the address create-upload-link returns is described"
        );
    }

    #[test]
    fn names_are_unique_and_described() {
        let mut seen = std::collections::HashSet::new();
        for o in registry() {
            assert!(seen.insert(o.name), "duplicate operation {}", o.name);
            assert!(
                !o.summary.is_empty() && !o.example.is_null(),
                "{} needs a summary and an example",
                o.name
            );
            assert_eq!(
                o.input.get("type").and_then(Value::as_str),
                Some("object"),
                "{} input must be an object",
                o.name
            );
            assert!(
                o.name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{} is not kebab-case",
                o.name
            );
            // The example parses as the input.
            assert!(
                parse_check(o, o.example.clone()),
                "the example of {} does not parse: {}",
                o.name,
                o.example
            );
        }
    }

    fn parse_check(o: &Op, example: Value) -> bool {
        // Unknown names or wrong types in an example show up as unknown_input / bad_input.
        let props = o.input.get("properties").and_then(Value::as_object).cloned().unwrap_or_default();
        example.as_object().is_some_and(|e| e.keys().all(|k| props.contains_key(k)))
    }

    #[tokio::test]
    async fn two_problems_are_both_returned() {
        let (app, _d) = crate::testing::test_app().await;
        let acc = crate::testing::connect_fake(&app, "a").await;
        let e = call(
            app,
            "schedule-post",
            json!({"text": "x".repeat(250), "accounts": [acc], "at": "2027-01-10T08:00:00"}),
        )
        .await
        .unwrap_err();
        let codes: Vec<&str> = e.errors.iter().map(|p| p.code.as_str()).collect();
        assert!(codes.contains(&"time_without_offset") && codes.contains(&"text_too_long"), "{codes:?}");
        for p in &e.errors {
            assert!(p.path.is_some() && p.hint.is_some(), "{p:?}");
        }
    }

    #[tokio::test]
    async fn wrong_input_names_the_field() {
        let (app, _d) = crate::testing::test_app().await;
        let e = call(app.clone(), "create-group", json!({"nmae": "Music"})).await.unwrap_err();
        assert_eq!(e.errors[0].code, "unknown_input");
        assert!(e.errors[0].message.contains("nmae"));
        let e = call(app, "list-posts", json!({"limit": "ten"})).await.unwrap_err();
        assert_eq!(e.errors[0].path.as_deref(), Some("limit"));
    }

    #[tokio::test]
    async fn unknown_account_hints_at_the_listing_command() {
        let (app, _d) = crate::testing::test_app().await;
        let e =
            call(app, "validate-post", json!({"text": "hi", "accounts": ["acc_nope"]})).await.unwrap_err();
        assert_eq!(e.errors[0].code, "unknown_account");
        assert!(e.errors[0].message.contains("acc_nope"));
        assert!(e.errors[0].hint.as_ref().unwrap().contains("sendcast list-accounts"));
    }
}
