//! The functions of the core that a step can call, and how each door names them (CFS-3.2).
//!
//! A function takes the name of its tool of the MCP door, and where that door has none, that of
//! its operation in the API description, in lower case with `_`. Its arguments have the names of
//! the tool, and so of the members of the body, the query parameters and the path of the route.

/// A function of the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Function {
    /// The name in the cases.
    pub name: &'static str,
    /// The method of its route.
    pub method: &'static str,
    /// The path of its route; a part between braces is an argument.
    pub path: &'static str,
    /// Whether the MCP door has it, as the tool of the same name.
    pub is_tool: bool,
}

/// A function of both doors.
const fn tool(name: &'static str, method: &'static str, path: &'static str) -> Function {
    Function {
        name,
        method,
        path,
        is_tool: true,
    }
}

/// A function of the API door alone.
const fn route(name: &'static str, method: &'static str, path: &'static str) -> Function {
    Function {
        name,
        method,
        path,
        is_tool: false,
    }
}

/// The functions.
static FUNCTIONS: [Function; 29] = [
    tool("capabilities", "GET", "/v1/capabilities"),
    tool("combinable", "POST", "/v1/catalog/combinable"),
    tool("compare_receipts", "POST", "/v1/receipts/compare"),
    tool("describe_element", "POST", "/v1/catalog/element"),
    tool("describe_session", "GET", "/v1/sessions/current"),
    tool("field_values", "POST", "/v1/values"),
    tool("freshness", "GET", "/v1/freshness"),
    tool("get_receipt", "GET", "/v1/receipts/{request_id}"),
    tool("list_catalog", "GET", "/v1/catalog"),
    tool("model_changes", "GET", "/v1/catalog/changes"),
    tool("open_session", "POST", "/v1/sessions"),
    tool("query", "POST", "/v1/query"),
    tool("renew_session", "POST", "/v1/sessions/current/renew"),
    tool("search_catalog", "POST", "/v1/catalog/search"),
    tool("search_values", "POST", "/v1/values/search"),
    tool("verify_receipt", "POST", "/v1/receipts/verify"),
    route("admin_purge_cache", "POST", "/v1/admin/cache/purge"),
    route("close_session", "DELETE", "/v1/sessions/current"),
    route("create_batch", "POST", "/v1/batch"),
    route("create_export", "POST", "/v1/exports"),
    route("create_pages", "POST", "/v1/pages"),
    route("download_export", "GET", "/v1/exports/{id}/file"),
    route("explain", "POST", "/v1/explain"),
    route("get_batch_result", "GET", "/v1/requests/{id}/result"),
    route("get_page", "GET", "/v1/pages/{id}/{n}"),
    route("get_request", "GET", "/v1/requests/{request_id}"),
    route("my_queries", "GET", "/v1/audit/mine"),
    route("search_audit", "POST", "/v1/audit/search"),
    route("verify_audit", "POST", "/v1/audit/verify"),
];

/// The function that the cases call `name`.
#[must_use]
pub fn function(name: &str) -> Option<&'static Function> {
    FUNCTIONS.iter().find(|function| function.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfs_3_2_a_function_has_one_name() {
        let mut names: Vec<&str> = FUNCTIONS.iter().map(|function| function.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), FUNCTIONS.len());
        for name in names {
            assert_eq!(function(name).map(|function| function.name), Some(name));
        }
        assert_eq!(function("reboot"), None);
    }
}
