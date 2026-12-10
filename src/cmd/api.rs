use crate::client::Client;
use crate::error::Result;
use crate::project::{FieldSpec, OutputOptions, render_projected};

pub const API_SPEC: FieldSpec = FieldSpec {
    command: "api",
    top_fields: &[],
    item_key: None,
    item_fields: &[],
    computed_fields: &[],
};

pub fn run_api(
    client: &Client,
    method: &str,
    path: &str,
    query_pairs: &[(String, String)],
    body: Option<&str>,
    opts: &OutputOptions,
) -> Result<String> {
    if opts.list_fields {
        return Ok(
            "`lith api` 为直通接口，返回服务端原始 JSON，可使用 `--fields` 按返回结构动态投影。"
                .into(),
        );
    }
    let params: Vec<(&str, String)> = query_pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    let val = client.raw_request(method, path, &params, body)?;
    let mut json_opts = opts.clone();
    json_opts.json = true;
    render_projected(&val, &API_SPEC, &json_opts)
}
