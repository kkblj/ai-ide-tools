use super::truncate_chars;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

/// JSON-RPC 请求 id：initialize=1, session/load=2, session/set_model=3, session/prompt=4
const INIT_ID: u64 = 1;
const LOAD_ID: u64 = 2;
const SET_MODEL_ID: u64 = 3;
const PROMPT_ID: u64 = 4;

/// 归一化模型名用于比对：小写且只保留字母数字（hy4free ↔ hy4-free）。
fn normalized_model_name(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AcpMode {
    /// 轻量模型探测：允许收到确认与首个文本块后即结束，不强制等完整长流。
    Probe,
    /// 完整对话/测智：必须等终态 `stopReason` 或流自然结束，绝不在首个 chunk 后截断。
    Chat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptResult {
    Pending,
    Acknowledged,
    Finished,
}

pub(super) struct AcpOutcome {
    pub(super) text: String,
    pub(super) error: Option<String>,
    prompt_result: PromptResult,
    /// 本次探测请求的模型名（用于和 prompt 结果 usage.model 比对，防 set_model 失效）
    pub(super) expected_model: String,
    /// 探测模式严格校验 usage.model 与 expected_model 一致；测智聊天模式仅记录实际模型，避免别名（如 hy4std→hy4、auto→hy4-flash-free）误报。
    strict_model_match: bool,
    /// 已在 SSE/POST 中收到对应的 JSON-RPC 响应 id（用于 202 异步握手同步）
    received_ids: HashSet<u64>,
    /// 服务端主动发来的 JSON-RPC 请求（如 session/request_permission），需自动应答以防挂死
    pending_server_requests: Vec<(Value, String)>,
    /// prompt 终态结果里的 usage（若存在）
    pub(super) usage: Option<Value>,
    /// prompt 终态结果里实际运行的模型名（若存在）
    pub(super) response_model: Option<String>,
}

impl AcpOutcome {
    pub(super) fn new(expected_model: &str) -> Self {
        Self {
            text: String::new(),
            error: None,
            prompt_result: PromptResult::Pending,
            expected_model: expected_model.to_string(),
            strict_model_match: true,
            received_ids: HashSet::new(),
            pending_server_requests: Vec::new(),
            usage: None,
            response_model: None,
        }
    }

    pub(super) fn for_mode(expected_model: &str, mode: AcpMode) -> Self {
        let mut out = Self::new(expected_model);
        out.strict_model_match = mode == AcpMode::Probe;
        out
    }

    pub(super) fn has_prompt_result(&self) -> bool {
        self.prompt_result != PromptResult::Pending
    }
}

/// 读取 ACP SSE 流：累积 agent_message_chunk 的文本，捕获错误事件与限流文案。
/// 统一的限流文案判定（服务端文案可能只有 "429 超出频率限制"，不含 quota 等字样）。
pub(super) fn looks_rate_limited(text: &str) -> bool {
    let low = text.to_lowercase();
    text.contains("上限")
        || text.contains("限流")
        || text.contains("额度")
        || text.contains("频率限制")
        || text.contains("使用量已超出")
        || text.contains("429")
        || low.contains("quota")
        || low.contains("rate limit")
        || low.contains("exceed")
        || low.contains("too many")
}

fn parse_acp_error_value(value: &Value, raw_payload: &str) -> Option<String> {
    // 优先取客户端同款的错误展示文案（嵌套 JSON 字符串）。
    if let Some(raw) = value
        .get("result")
        .and_then(|r| r.get("_meta"))
        .and_then(|m| m.get("codebuddy.ai/errorMessage"))
        .and_then(|v| v.as_str())
    {
        let cleaned = serde_json::from_str::<Value>(raw)
            .ok()
            .and_then(|inner| {
                inner
                    .get("message")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| raw.to_string());
        return Some(cleaned);
    }
    if let Some(err) = value.get("error").filter(|v| !v.is_null()) {
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or(raw_payload)
            .to_string();
        return Some(msg);
    }
    // 业务错误码：code != 0 且带 message/msg
    let code = match value.get("code") {
        None | Some(Value::Null) => 0,
        Some(code) => match code
            .as_i64()
            .or_else(|| code.as_str().and_then(|code| code.parse().ok()))
        {
            Some(code) => code,
            None => return Some("WORKBUDDY_PROBE_INVALID_RESPONSE".into()),
        },
    };
    let msg = value
        .get("message")
        .or_else(|| value.get("msg"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if code != 0 {
        return Some(format!("code={code} {msg}"));
    }
    None
}

/// 扫描 ACP POST 响应（JSON 或 SSE 行）里的错误/限流文案。
/// 限流通常在 `session/prompt` 的响应里，包在
/// `result._meta["codebuddy.ai/errorMessage"]` 的嵌套 JSON 字符串中。
pub(super) fn parse_acp_post_error(body: &str) -> Option<String> {
    let trimmed = body.trim();
    if !trimmed.is_empty() {
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            return parse_acp_error_value(&value, trimmed);
        }
    }
    for line in body.lines() {
        let payload = line.strip_prefix("data:").unwrap_or(line).trim();
        if payload.is_empty() || payload.starts_with(':') || payload == "[DONE]" {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(payload) {
            if let Some(err) = parse_acp_error_value(&value, payload) {
                return Some(err);
            }
        }
    }
    None
}

fn same_origin(expected: &reqwest::Url, actual: &reqwest::Url) -> bool {
    actual.scheme() == expected.scheme()
        && actual.host() == expected.host()
        && actual.port_or_known_default() == expected.port_or_known_default()
}

pub(super) async fn read_acp_reply(
    client: &reqwest::Client,
    api_url: &str,
    session_token: &str,
    session_id: &str,
    model: &str,
    prompt: &str,
    enterprise_id: Option<&str>,
    timeout_secs: u64,
) -> AcpOutcome {
    read_acp_reply_streaming(
        client,
        api_url,
        session_token,
        session_id,
        model,
        prompt,
        enterprise_id,
        timeout_secs,
        AcpMode::Probe,
        None,
    )
    .await
}

fn flush_server_requests(
    client: &reqwest::Client,
    acp_url: &str,
    post_headers: &reqwest::header::HeaderMap,
    outcome: &mut AcpOutcome,
) {
    for (req_id, method) in std::mem::take(&mut outcome.pending_server_requests) {
        let payload = if method == "session/request_permission" {
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "outcome": { "outcome": "cancelled" } }
            })
        } else {
            json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Unsupported client method: {method}") }
            })
        };
        let client = client.clone();
        let url = acp_url.to_string();
        let headers = post_headers.clone();
        tokio::spawn(async move {
            let _ = client
                .post(&url)
                .headers(headers)
                .timeout(Duration::from_secs(10))
                .json(&payload)
                .send()
                .await;
        });
    }
}

fn feed_and_emit(
    decoder: &mut ReplyDecoder,
    bytes: &[u8],
    end: bool,
    session_id: &str,
    outcome: &mut AcpOutcome,
    on_delta: Option<&(dyn Fn(String) + Send + Sync)>,
) -> Result<bool, String> {
    let prev_len = outcome.text.len();
    decoder.feed(bytes, end, session_id, outcome)?;
    let grew = outcome.text.len() > prev_len;
    if grew {
        if let Some(cb) = on_delta {
            cb(outcome.text[prev_len..].to_string());
        }
    }
    Ok(grew)
}

pub(super) async fn read_acp_reply_streaming(
    client: &reqwest::Client,
    api_url: &str,
    session_token: &str,
    session_id: &str,
    model: &str,
    prompt: &str,
    enterprise_id: Option<&str>,
    timeout_secs: u64,
    mode: AcpMode,
    on_delta: Option<&(dyn Fn(String) + Send + Sync)>,
) -> AcpOutcome {
    use futures_util::StreamExt;

    let mut outcome = AcpOutcome::for_mode(model, mode);

    let mut headers = reqwest::header::HeaderMap::new();
    if let Ok(value) = format!("Bearer {}", session_token).parse() {
        headers.insert("Authorization", value);
    }
    headers.insert(
        "Accept",
        reqwest::header::HeaderValue::from_static("text/event-stream"),
    );
    if let Some(eid) = enterprise_id {
        if let Ok(value) = eid.parse() {
            headers.insert("X-Enterprise-Id", value);
        }
    }

    let base = api_url.trim_end_matches('/').to_string();
    let mut attempts: Vec<(String, bool)> = Vec::new();
    if base.ends_with("/acp") {
        attempts.push((base.clone(), false));
    }
    attempts.push((format!("{}/acp", base), false));
    attempts.push((format!("{}/acp/bootstrap", base), true));

    let deadline = Duration::from_secs(timeout_secs);
    let idle_limit = match mode {
        AcpMode::Probe => Duration::from_secs(90),
        AcpMode::Chat => Duration::from_secs(120),
    };

    let read_future = async {
        let mut resp = None;
        let mut last_err = String::new();
        for (url, is_post) in attempts {
            let request = if is_post {
                client
                    .post(&url)
                    .headers(headers.clone())
                    .header("Content-Type", "application/json")
                    .body("{}")
            } else {
                client.get(&url).headers(headers.clone())
            };
            match request.send().await {
                Ok(r) => {
                    let status = r.status().as_u16();
                    if (200..300).contains(&status) {
                        resp = Some((url, r));
                        break;
                    }
                    if status == 404 || status == 405 {
                        last_err = format!("{} -> HTTP {}", url, status);
                        continue;
                    }
                    let body = r.text().await.unwrap_or_default();
                    outcome.error = Some(format!(
                        "ACP HTTP {}: {}",
                        status,
                        truncate_chars(&body, 300)
                    ));
                    return;
                }
                Err(e) => {
                    last_err = format!("ACP: {}", e.without_url());
                }
            }
        }
        let Some((initial_url, resp)) = resp else {
            outcome.error = Some(format!("ACP: {last_err}"));
            return;
        };

        let Ok(expected_url) = reqwest::Url::parse(&initial_url) else {
            outcome.error = Some("ACP: WORKBUDDY_PROBE_INVALID_URL".into());
            return;
        };
        if !same_origin(&expected_url, resp.url()) {
            outcome.error = Some("ACP: unexpected cross-origin redirect".into());
            return;
        }

        // ACP 连接 ID：后续 JSON-RPC 请求要带上。
        let connection_id = resp
            .headers()
            .get("Acp-Connection-Id")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string());
        let acp_url = resp.url().to_string();

        let mut post_headers = headers.clone();
        post_headers.insert("Content-Type", "application/json".parse().unwrap());
        post_headers.insert(
            "Accept",
            "application/json, text/event-stream".parse().unwrap(),
        );
        if let Some(cid) = &connection_id {
            if let Ok(v) = cid.parse() {
                post_headers.insert("Acp-Connection-Id", v);
            }
        }

        // Concurrently consume GET /acp while sending setup RPCs and session/prompt.
        // Real WorkBuddy ACP returns 200 text/event-stream on POST session/prompt and
        // holds it open until end_turn while streaming session/update over GET /acp;
        // blocking on POST before reading GET deadlocks the TCP receive buffer on large outputs.
        let mut get_stream = resp.bytes_stream();
        let mut get_decoder = ReplyDecoder::default();
        let mut get_open = true;

        let setup_calls: [(&'static str, u64, Value); 3] = [
            (
                "initialize",
                INIT_ID,
                json!({ "protocolVersion": 1, "clientCapabilities": {} }),
            ),
            (
                "session/load",
                LOAD_ID,
                json!({ "sessionId": session_id, "cwd": "/", "mcpServers": [] }),
            ),
            (
                "session/set_model",
                SET_MODEL_ID,
                json!({ "sessionId": session_id, "modelId": model }),
            ),
        ];

        for (method, id, params) in setup_calls {
            let body = json!({
                "jsonrpc": "2.0", "id": id, "method": method, "params": params
            });
            let post_fut = async {
                match client
                    .post(&acp_url)
                    .headers(post_headers.clone())
                    .timeout(Duration::from_secs(30))
                    .json(&body)
                    .send()
                    .await
                {
                    Ok(r) => {
                        let status = r.status().as_u16();
                        let response_text = match r.text().await {
                            Ok(text) => text,
                            Err(e) if !(200..300).contains(&status) => {
                                return Err(format!("{method} HTTP {status}: {}", e.without_url()));
                            }
                            Err(e) => return Err(format!("{method}: {}", e.without_url())),
                        };
                        if !(200..300).contains(&status) {
                            return Err(format!(
                                "{} HTTP {}: {}",
                                method,
                                status,
                                truncate_chars(&response_text, 200)
                            ));
                        }
                        Ok((status, response_text))
                    }
                    Err(e) => Err(format!("{method}: {}", e.without_url())),
                }
            };
            tokio::pin!(post_fut);

            let (status, post_body) = loop {
                tokio::select! {
                    biased;
                    res = &mut post_fut => match res {
                        Ok(pair) => break pair,
                        Err(error) => {
                            outcome.error = Some(error);
                            return;
                        }
                    },
                    next = get_stream.next(), if get_open => match next {
                        Some(Ok(bytes)) => {
                            if let Err(error) = feed_and_emit(
                                &mut get_decoder,
                                &bytes,
                                false,
                                session_id,
                                &mut outcome,
                                on_delta,
                            ) {
                                outcome.error = Some(error);
                                return;
                            }
                            flush_server_requests(client, &acp_url, &post_headers, &mut outcome);
                            if outcome.error.is_some() {
                                return;
                            }
                        }
                        Some(Err(error)) => {
                            outcome.error = Some(error.without_url().to_string());
                            return;
                        }
                        None => {
                            get_open = false;
                            if let Err(error) = feed_and_emit(
                                &mut get_decoder,
                                &[],
                                true,
                                session_id,
                                &mut outcome,
                                on_delta,
                            ) {
                                outcome.error = Some(error);
                                return;
                            }
                            if outcome.error.is_some() {
                                return;
                            }
                        }
                    }
                }
            };

            let prev_len = outcome.text.len();
            if let Err(error) = ReplyDecoder::decode_post(&post_body, session_id, &mut outcome) {
                outcome.error = Some(format!("{method}: {error}"));
                return;
            }
            if outcome.text.len() > prev_len {
                if let Some(cb) = on_delta {
                    cb(outcome.text[prev_len..].to_string());
                }
            }
            flush_server_requests(client, &acp_url, &post_headers, &mut outcome);
            if outcome.error.is_some() {
                return;
            }

            // 202 Accepted delivers the JSON-RPC response asynchronously on GET /acp.
            // Wait briefly for the ack so session/load & session/set_model take effect before prompt.
            if status == 202
                && post_body.trim().is_empty()
                && !outcome.received_ids.contains(&id)
                && get_open
            {
                let wait_until = tokio::time::Instant::now() + Duration::from_secs(10);
                while get_open && !outcome.received_ids.contains(&id) && outcome.error.is_none() {
                    let rem = wait_until.saturating_duration_since(tokio::time::Instant::now());
                    if rem.is_zero() {
                        break;
                    }
                    match tokio::time::timeout(rem, get_stream.next()).await {
                        Ok(Some(Ok(bytes))) => {
                            if let Err(error) = feed_and_emit(
                                &mut get_decoder,
                                &bytes,
                                false,
                                session_id,
                                &mut outcome,
                                on_delta,
                            ) {
                                outcome.error = Some(error);
                                return;
                            }
                            flush_server_requests(client, &acp_url, &post_headers, &mut outcome);
                        }
                        Ok(Some(Err(error))) => {
                            outcome.error = Some(error.without_url().to_string());
                            return;
                        }
                        Ok(None) => {
                            get_open = false;
                            let _ = feed_and_emit(
                                &mut get_decoder,
                                &[],
                                true,
                                session_id,
                                &mut outcome,
                                on_delta,
                            );
                        }
                        Err(_) => break,
                    }
                }
                if outcome.error.is_some() {
                    return;
                }
            }
        }

        // Send session/prompt while concurrently draining GET /acp.
        let prompt_body = json!({
            "jsonrpc": "2.0",
            "id": PROMPT_ID,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [{ "type": "text", "text": prompt }]
            }
        });
        let post_send = client
            .post(&acp_url)
            .headers(post_headers.clone())
            .json(&prompt_body)
            .send();
        tokio::pin!(post_send);

        let mut last_activity = tokio::time::Instant::now();
        let post_resp = loop {
            let rem = idle_limit.saturating_sub(last_activity.elapsed());
            if rem.is_zero() {
                outcome.error = Some(format!(
                    "WORKBUDDY_PROBE_TIMEOUT: {} 秒内未收到数据",
                    idle_limit.as_secs()
                ));
                return;
            }
            tokio::select! {
                biased;
                res = &mut post_send => match res {
                    Ok(r) => break r,
                    Err(error) => {
                        outcome.error = Some(format!("session/prompt: {}", error.without_url()));
                        return;
                    }
                },
                next = get_stream.next(), if get_open => match next {
                    Some(Ok(bytes)) => {
                        last_activity = tokio::time::Instant::now();
                        if let Err(error) = feed_and_emit(
                            &mut get_decoder,
                            &bytes,
                            false,
                            session_id,
                            &mut outcome,
                            on_delta,
                        ) {
                            outcome.error = Some(error);
                            return;
                        }
                        flush_server_requests(client, &acp_url, &post_headers, &mut outcome);
                        if outcome.error.is_some() {
                            return;
                        }
                    }
                    Some(Err(error)) => {
                        outcome.error = Some(error.without_url().to_string());
                        return;
                    }
                    None => {
                        get_open = false;
                        if let Err(error) = feed_and_emit(
                            &mut get_decoder,
                            &[],
                            true,
                            session_id,
                            &mut outcome,
                            on_delta,
                        ) {
                            outcome.error = Some(error);
                            return;
                        }
                        if outcome.error.is_some() {
                            return;
                        }
                    }
                },
                _ = tokio::time::sleep(rem) => {
                    outcome.error = Some(format!(
                        "WORKBUDDY_PROBE_TIMEOUT: {} 秒内未收到数据",
                        idle_limit.as_secs()
                    ));
                    return;
                }
            }
        };

        let post_status = post_resp.status().as_u16();
        if !(200..300).contains(&post_status) {
            let response_text = post_resp.text().await.unwrap_or_default();
            outcome.error = Some(format!(
                "session/prompt HTTP {}: {}",
                post_status,
                truncate_chars(&response_text, 200)
            ));
            return;
        }

        let post_is_json = post_resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));

        last_activity = tokio::time::Instant::now();
        let mut post_open = !post_is_json;
        let mut post_had_text = false;
        let mut post_decoder = ReplyDecoder::default();
        let mut post_stream = if post_is_json {
            let body_fut = post_resp.text();
            tokio::pin!(body_fut);
            let body = loop {
                let rem = idle_limit.saturating_sub(last_activity.elapsed());
                if rem.is_zero() {
                    outcome.error = Some(format!(
                        "WORKBUDDY_PROBE_TIMEOUT: {} 秒内未收到数据",
                        idle_limit.as_secs()
                    ));
                    return;
                }
                tokio::select! {
                    biased;
                    res = &mut body_fut => match res {
                        Ok(text) => break text,
                        Err(e) => {
                            outcome.error = Some(format!("session/prompt: {}", e.without_url()));
                            return;
                        }
                    },
                    next = get_stream.next(), if get_open => match next {
                        Some(Ok(bytes)) => {
                            last_activity = tokio::time::Instant::now();
                            if let Err(error) = feed_and_emit(
                                &mut get_decoder,
                                &bytes,
                                false,
                                session_id,
                                &mut outcome,
                                on_delta,
                            ) {
                                outcome.error = Some(error);
                                return;
                            }
                            flush_server_requests(client, &acp_url, &post_headers, &mut outcome);
                            if outcome.error.is_some() {
                                return;
                            }
                        }
                        Some(Err(error)) => {
                            outcome.error = Some(error.without_url().to_string());
                            return;
                        }
                        None => {
                            get_open = false;
                            if let Err(error) = feed_and_emit(
                                &mut get_decoder,
                                &[],
                                true,
                                session_id,
                                &mut outcome,
                                on_delta,
                            ) {
                                outcome.error = Some(error);
                                return;
                            }
                            if outcome.error.is_some() {
                                return;
                            }
                        }
                    },
                    _ = tokio::time::sleep(rem) => {
                        outcome.error = Some(format!(
                            "WORKBUDDY_PROBE_TIMEOUT: {} 秒内未收到数据",
                            idle_limit.as_secs()
                        ));
                        return;
                    }
                }
            };
            let prev_len = outcome.text.len();
            if let Err(error) = ReplyDecoder::decode_post(&body, session_id, &mut outcome) {
                outcome.error = Some(format!("session/prompt: {error}"));
                return;
            }
            if outcome.text.len() > prev_len {
                post_had_text = true;
                if let Some(cb) = on_delta {
                    cb(outcome.text[prev_len..].to_string());
                }
            }
            flush_server_requests(client, &acp_url, &post_headers, &mut outcome);
            None
        } else {
            Some(post_resp.bytes_stream())
        };

        last_activity = tokio::time::Instant::now();

        // Read BOTH GET /acp and POST session/prompt streams concurrently until turn finishes.
        while outcome.error.is_none()
            && outcome.prompt_result != PromptResult::Finished
            && !(mode == AcpMode::Probe
                && outcome.has_prompt_result()
                && !outcome.text.trim().is_empty())
            && (post_open || get_open)
        {
            if !post_open && post_had_text && !outcome.text.trim().is_empty() {
                break;
            }
            let rem = idle_limit.saturating_sub(last_activity.elapsed());
            if rem.is_zero() {
                outcome.error = Some(format!(
                    "WORKBUDDY_PROBE_TIMEOUT: {} 秒内未收到数据",
                    idle_limit.as_secs()
                ));
                break;
            }
            tokio::select! {
                next = get_stream.next(), if get_open => match next {
                    Some(Ok(bytes)) => {
                        last_activity = tokio::time::Instant::now();
                        if let Err(error) = feed_and_emit(
                            &mut get_decoder,
                            &bytes,
                            false,
                            session_id,
                            &mut outcome,
                            on_delta,
                        ) {
                            outcome.error = Some(error);
                        }
                        flush_server_requests(client, &acp_url, &post_headers, &mut outcome);
                    }
                    Some(Err(error)) => {
                        outcome.error = Some(error.without_url().to_string());
                    }
                    None => {
                        get_open = false;
                        if let Err(error) = feed_and_emit(
                            &mut get_decoder,
                            &[],
                            true,
                            session_id,
                            &mut outcome,
                            on_delta,
                        ) {
                            outcome.error = Some(error);
                        }
                    }
                },
                next = async {
                    match post_stream.as_mut() {
                        Some(stream) => stream.next().await,
                        None => None,
                    }
                }, if post_open => match next {
                    Some(Ok(bytes)) => {
                        last_activity = tokio::time::Instant::now();
                        match feed_and_emit(
                            &mut post_decoder,
                            &bytes,
                            false,
                            session_id,
                            &mut outcome,
                            on_delta,
                        ) {
                            Ok(grew) => {
                                if grew {
                                    post_had_text = true;
                                }
                            }
                            Err(error) => {
                                outcome.error = Some(format!("session/prompt: {error}"));
                            }
                        }
                        flush_server_requests(client, &acp_url, &post_headers, &mut outcome);
                    }
                    Some(Err(error)) => {
                        outcome.error = Some(format!("session/prompt: {}", error.without_url()));
                    }
                    None => {
                        post_open = false;
                        match feed_and_emit(
                            &mut post_decoder,
                            &[],
                            true,
                            session_id,
                            &mut outcome,
                            on_delta,
                        ) {
                            Ok(grew) => {
                                if grew {
                                    post_had_text = true;
                                }
                            }
                            Err(error) => {
                                outcome.error = Some(format!("session/prompt: {error}"));
                            }
                        }
                    }
                },
                _ = tokio::time::sleep(rem) => {
                    outcome.error = Some(format!(
                        "WORKBUDDY_PROBE_TIMEOUT: {} 秒内未收到数据",
                        idle_limit.as_secs()
                    ));
                    break;
                }
            }
        }

        // Drain any trailing GET /acp events in flight right after Finished (e.g. when stopReason
        // arrived on POST session/prompt milliseconds before the final agent_message_chunk on GET).
        if outcome.error.is_none() && outcome.prompt_result == PromptResult::Finished && get_open {
            let drain_cap = tokio::time::Instant::now()
                + match mode {
                    AcpMode::Probe => Duration::from_millis(500),
                    AcpMode::Chat => Duration::from_secs(3),
                };
            while get_open && outcome.error.is_none() {
                let cap_rem = drain_cap.saturating_duration_since(tokio::time::Instant::now());
                if cap_rem.is_zero() {
                    break;
                }
                let step_wait = match (mode, outcome.text.trim().is_empty()) {
                    (AcpMode::Probe, true) => Duration::from_millis(150),
                    (AcpMode::Probe, false) => Duration::from_millis(50),
                    (AcpMode::Chat, true) => Duration::from_millis(600),
                    (AcpMode::Chat, false) => Duration::from_millis(250),
                }
                .min(cap_rem);
                match tokio::time::timeout(step_wait, get_stream.next()).await {
                    Ok(Some(Ok(bytes))) => {
                        if let Err(error) = feed_and_emit(
                            &mut get_decoder,
                            &bytes,
                            false,
                            session_id,
                            &mut outcome,
                            on_delta,
                        ) {
                            outcome.error = Some(error);
                        }
                    }
                    Ok(Some(Err(_))) | Ok(None) => {
                        get_open = false;
                        let _ = feed_and_emit(
                            &mut get_decoder,
                            &[],
                            true,
                            session_id,
                            &mut outcome,
                            on_delta,
                        );
                    }
                    Err(_) => break,
                }
            }
        }
    };

    if tokio::time::timeout(deadline, read_future).await.is_err() && outcome.error.is_none() {
        if mode == AcpMode::Chat || !outcome.has_prompt_result() {
            outcome.error = Some("WORKBUDDY_PROBE_TIMEOUT".into());
        }
    }
    if !session_token.is_empty() {
        if let Some(error) = &mut outcome.error {
            *error = error.replace(session_token, "<redacted>");
        }
    }
    outcome
}

#[derive(Default)]
struct ReplyDecoder {
    buffer: Vec<u8>,
    data: Vec<String>,
}

impl ReplyDecoder {
    fn decode_post(body: &str, session: &str, outcome: &mut AcpOutcome) -> Result<(), String> {
        let body = body.trim();
        if body.is_empty() {
            return Ok(());
        }
        if let Ok(value) = serde_json::from_str::<Value>(body) {
            Self::update(&value, session, outcome);
            return Ok(());
        }
        Self::default().feed(body.as_bytes(), true, session, outcome)
    }

    fn feed(
        &mut self,
        bytes: &[u8],
        end: bool,
        session: &str,
        outcome: &mut AcpOutcome,
    ) -> Result<(), String> {
        // A minimal probe has no legitimate unbounded SSE event. Keep raw bytes
        // until the complete line arrives, including a split UTF-8 code point.
        const MAX_EVENT_BYTES: usize = 4 * 1024 * 1024;
        if self.buffer.len().saturating_add(bytes.len()) > MAX_EVENT_BYTES {
            return Err("WORKBUDDY_PROBE_INVALID_RESPONSE".into());
        }
        self.buffer.extend_from_slice(bytes);
        if end
            && !self.buffer.ends_with(
                b"
",
            )
        {
            self.buffer.push(b'\n');
        }
        while let Some(pos) = self.buffer.iter().position(|b| *b == b'\n') {
            let line = self.buffer.drain(..=pos).collect::<Vec<_>>();
            let text = std::str::from_utf8(&line)
                .map_err(|_| "WORKBUDDY_PROBE_INVALID_RESPONSE")?
                .trim_end_matches(['\r', '\n']);
            if text.is_empty() {
                self.flush(session, outcome)?;
            } else if let Some(data) = text.strip_prefix("data:") {
                if self.data.iter().map(String::len).sum::<usize>() + data.len() > MAX_EVENT_BYTES {
                    return Err("WORKBUDDY_PROBE_INVALID_RESPONSE".into());
                }
                self.data
                    .push(data.strip_prefix(' ').unwrap_or(data).to_string());
            } else if text.starts_with('{') {
                let value =
                    serde_json::from_str(text).map_err(|_| "WORKBUDDY_PROBE_INVALID_RESPONSE")?;
                Self::update(&value, session, outcome);
            }
        }
        if end {
            self.flush(session, outcome)?;
        }
        Ok(())
    }

    fn flush(&mut self, session: &str, outcome: &mut AcpOutcome) -> Result<(), String> {
        let data = std::mem::take(&mut self.data).join(
            "
",
        );
        if data.is_empty() || data == "[DONE]" {
            return Ok(());
        }
        let value = serde_json::from_str(&data).map_err(|_| "WORKBUDDY_PROBE_INVALID_RESPONSE")?;
        Self::update(&value, session, outcome);
        Ok(())
    }

    fn update(value: &Value, session: &str, outcome: &mut AcpOutcome) {
        let has_error = value.get("error").is_some_and(|v| !v.is_null());
        if value
            .pointer("/params/sessionId")
            .and_then(Value::as_str)
            .is_some_and(|id| id != session)
        {
            return;
        }
        // 服务端主动发起的 JSON-RPC 请求（例如 session/request_permission）：
        // 若客户端不回复，云端沙箱 Agent 会永久挂起直至超时。
        if value.get("id").is_some()
            && value.get("method").and_then(Value::as_str).is_some()
            && value.get("result").is_none()
            && !has_error
        {
            if let Some(method) = value.get("method").and_then(Value::as_str) {
                outcome
                    .pending_server_requests
                    .push((value["id"].clone(), method.to_string()));
            }
            return;
        }
        // JSON-RPC 错误直接失败，prompt 的终态结果用于校验实际模型。
        // id 可能是数字或字符串，两种都接受。
        if value.get("id").is_some() && (value.get("result").is_some() || has_error) {
            let id = match &value["id"] {
                Value::Number(number) => number.as_u64(),
                Value::String(text) => text.parse::<u64>().ok(),
                _ => None,
            };
            if let Some(id) = id {
                outcome.received_ids.insert(id);
            }
            if has_error {
                let message = parse_acp_post_error(&value.to_string())
                    .or_else(|| value["error"]["message"].as_str().map(str::to_string))
                    .unwrap_or_else(|| "WORKBUDDY_PROBE_REJECTED".into());
                outcome.error = Some(message);
                return;
            }
            // 结果内嵌的限流/错误信息（如 result._meta["codebuddy.ai/errorMessage"]）
            if let Some(err) = parse_acp_post_error(&value.to_string()) {
                outcome.error = Some(err);
                return;
            }
            if id == Some(PROMPT_ID) {
                if value
                    .pointer("/result/stopReason")
                    .and_then(Value::as_str)
                    .is_some()
                {
                    outcome.prompt_result = PromptResult::Finished;
                } else if outcome.prompt_result == PromptResult::Pending {
                    // Some backends send a bare acknowledgement before the text update.
                    outcome.prompt_result = PromptResult::Acknowledged;
                }
                if let Some(usage) = value.pointer("/result/usage").filter(|u| u.is_object()) {
                    outcome.usage = Some(usage.clone());
                }
                // 服务端在 usage.model 里报告实际执行的模型。
                // set_model 若被静默忽略，探测模式会暴露成「跑了别的模型」。
                let ran = value
                    .pointer("/result/usage/model")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !ran.is_empty() {
                    outcome.response_model = Some(ran.to_string());
                }
                if outcome.strict_model_match && !ran.is_empty() && !outcome.expected_model.is_empty() {
                    let (ran_n, want_n) = (
                        normalized_model_name(ran),
                        normalized_model_name(&outcome.expected_model),
                    );
                    if !ran_n.is_empty() && !want_n.is_empty() && ran_n != want_n {
                        outcome.error =
                            Some(format!("WORKBUDDY_PROBE_MODEL_MISMATCH (server ran {ran})"));
                    }
                }
            }
            return;
        }
        if let Some(error) = parse_acp_post_error(&value.to_string()) {
            outcome.error = Some(error);
            return;
        }
        let Some(update) = value
            .pointer("/params/update")
            .or_else(|| value.get("update"))
        else {
            return;
        };
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk" | "agentMessageChunk" | "agent_message") => {
                match &update["content"] {
                    Value::Object(obj) => {
                        if obj.get("type").and_then(Value::as_str) == Some("text") {
                            if let Some(text) = obj.get("text").and_then(Value::as_str) {
                                outcome.text.push_str(text);
                            }
                        }
                    }
                    Value::Array(parts) => {
                        for part in parts {
                            if part.get("type").and_then(Value::as_str) == Some("text") {
                                if let Some(text) = part.get("text").and_then(Value::as_str) {
                                    outcome.text.push_str(text);
                                }
                            }
                        }
                    }
                    Value::String(text) => {
                        outcome.text.push_str(text);
                    }
                    _ => {
                        if let Some(text) = update.get("text").and_then(Value::as_str) {
                            outcome.text.push_str(text);
                        }
                    }
                }
            }
            Some("error") => {
                outcome.error = Some(
                    update["message"]
                        .as_str()
                        .unwrap_or("WORKBUDDY_PROBE_REJECTED")
                        .to_string(),
                )
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn probe_accepts_empty_handshake_responses_and_checks_prompt_result() {
        use axum::{body::Body, http::header::CONTENT_TYPE, response::IntoResponse, routing::get};
        use futures_util::StreamExt;
        use std::sync::{Arc, Mutex};

        let success =
            r#"{"id":4,"result":{"stopReason":"end_turn","usage":{"model":"probe-model"}}}"#;
        for (text_before_result, prompt_result, expected_error) in [
            (false, success, None),
            (true, success, None),
            (
                true,
                r#"{"id":4,"result":{"stopReason":"end_turn","usage":{"model":"different"}}}"#,
                Some("WORKBUDDY_PROBE_MODEL_MISMATCH"),
            ),
            (
                true,
                r#"{"id":4,"error":{"code":-32000,"message":"429 quota exhausted"}}"#,
                Some("429 quota exhausted"),
            ),
        ] {
            let prompt_sent = Arc::new(tokio::sync::Notify::new());
            let stream_ready = Arc::clone(&prompt_sent);
            let calls = Arc::new(Mutex::new(Vec::new()));
            let posted_calls = Arc::clone(&calls);
            let app = axum::Router::new().route(
                "/acp",
                get(move || {
                    let stream_ready = Arc::clone(&stream_ready);
                    async move {
                        let text = "data: {\"params\":{\"sessionId\":\"probe-session\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"OK\"}}}}\n\n";
                        let updates = futures_util::stream::once(async move {
                            stream_ready.notified().await;
                            Ok::<_, std::io::Error>(if text_before_result { text } else { "" }.to_string())
                        }).chain(futures_util::stream::once(async move {
                            Ok(format!("data: {prompt_result}\n\n"))
                        }));
                        ([(CONTENT_TYPE, "text/event-stream")], Body::from_stream(updates)).into_response()
                    }
                }).post(move |axum::Json(request): axum::Json<Value>| {
                    let method = request["method"].as_str().unwrap();
                    posted_calls.lock().unwrap().push(method.to_string());
                    if method == "session/prompt" {
                        prompt_sent.notify_one();
                    }
                    async { axum::http::StatusCode::OK }
                }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
            let client = reqwest::Client::builder().no_proxy().build().unwrap();
            let result = read_acp_reply(
                &client,
                &url,
                "synthetic-token",
                "probe-session",
                "probe-model",
                "Reply with OK.",
                None,
                2,
            )
            .await;
            server.abort();
            assert_eq!(
                *calls.lock().unwrap(),
                [
                    "initialize",
                    "session/load",
                    "session/set_model",
                    "session/prompt"
                ]
            );
            if let Some(expected) = expected_error {
                assert!(
                    result
                        .error
                        .as_deref()
                        .is_some_and(|error| error.contains(expected)),
                    "{:?}",
                    result.error
                );
            } else {
                assert!(result.error.is_none(), "{:?}", result.error);
                assert!(result.has_prompt_result());
                assert_eq!(result.text, if text_before_result { "OK" } else { "" });
            }
        }
    }

    #[test]
    fn reply_decoder_handles_split_utf8_multiline_events_and_ignores_other_sessions() {
        let text = "data: {\"params\":{\"sessionId\":\"chosen\",\ndata: \"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"可用\"}}}}\n\n";
        let bytes = text.as_bytes();
        let split = bytes.iter().position(|byte| *byte >= 128).unwrap() + 1;
        let mut result = AcpOutcome::new("chosen");
        let mut decoder = ReplyDecoder::default();
        decoder
            .feed(&bytes[..split], false, "chosen", &mut result)
            .unwrap();
        decoder
            .feed(&bytes[split..], false, "chosen", &mut result)
            .unwrap();
        assert_eq!(result.text, "可用");
        let mut other = AcpOutcome::new("chosen");
        ReplyDecoder::default()
            .feed(bytes, true, "other", &mut other)
            .unwrap();
        assert!(other.text.is_empty());
    }

    #[test]
    fn quota_requires_error_evidence() {
        assert!(parse_acp_post_error(r#"{"id":3,"result":{"model":"quota-model"}}"#).is_none());
        let body = r#"{"id":4,"result":{"_meta":{"codebuddy.ai/errorMessage":"{\"message\":\"quota exhausted\"}"}}}"#;
        assert!(parse_acp_post_error(body).is_some());
    }

    #[test]
    fn prompt_result_reports_usage_model_and_flags_mismatch() {
        // 真实后端形态：POST 空响应体，SSE 流只推 id=4 的最终 result（含 usage.model）
        let mut outcome = AcpOutcome::new("hy4free");
        ReplyDecoder::default()
            .feed(
                br#"data: {"jsonrpc":"2.0","id":4,"result":{"_meta":{"traceparent":"00-x"},"stopReason":"end_turn","usage":{"model":"hy4-free","outputTokens":18}}}"#,
                true,
                "s1",
                &mut outcome,
            )
            .unwrap();
        assert!(outcome.error.is_none(), "alias naming must not fail");
        assert!(outcome.has_prompt_result());

        let mut mismatch = AcpOutcome::new("deepseek-v4.1-flash");
        ReplyDecoder::default()
            .feed(
                br#"data: {"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn","usage":{"model":"hy3","outputTokens":5}}}"#,
                true,
                "s1",
                &mut mismatch,
            )
            .unwrap();
        assert!(mismatch
            .error
            .unwrap_or_default()
            .starts_with("WORKBUDDY_PROBE_MODEL_MISMATCH"));
    }

    #[test]
    fn prompt_error_response_surfaces_message() {
        let payload = r#"data: {"jsonrpc":"2.0","id":4,"error":{"code":-32000,"message":"您的使用量已超出频率限制，将在 2026-11-13T18:00:00+08:00 重置"}}"#;
        let mut outcome = AcpOutcome::new("hy4free");
        ReplyDecoder::default()
            .feed(payload.as_bytes(), true, "s1", &mut outcome)
            .unwrap();
        let message = outcome.error.unwrap_or_default();
        assert!(message.contains("频率限制"));
    }

    #[tokio::test]
    async fn chat_mode_drains_large_get_stream_concurrently_while_post_prompt_stays_open() {
        use axum::{
            body::Body,
            http::{header::CONTENT_TYPE, StatusCode},
            response::IntoResponse,
            routing::get,
        };
        use std::sync::{Arc, Mutex};

        // Simulates real WorkBuddy cloud ACP:
        // - initialize / session/load / session/set_model return 202 empty and reply on GET /acp
        // - POST session/prompt returns 200 text/event-stream and blocks until GET /acp finishes
        //   streaming >512 KB of thought + message chunks, then emits id=4 stopReason=end_turn
        //   with alias model "hy4" for requested "hy4std".
        let (get_tx, get_rx) = tokio::sync::mpsc::channel::<String>(8);
        let get_rx = Arc::new(Mutex::new(Some(get_rx)));
        let get_tx_post = get_tx.clone();
        let deltas = Arc::new(Mutex::new(Vec::<String>::new()));

        let app = axum::Router::new().route(
            "/acp",
            get(move || {
                let rx = get_rx.lock().unwrap().take().unwrap();
                async move {
                    let stream = futures_util::stream::unfold(rx, |mut rx| async {
                        let msg = rx.recv().await?;
                        Some((Ok::<_, std::io::Error>(msg), rx))
                    });
                    (
                        [
                            (CONTENT_TYPE, "text/event-stream"),
                            (
                                axum::http::header::HeaderName::from_static("acp-connection-id"),
                                "conn-large-1",
                            ),
                        ],
                        Body::from_stream(stream),
                    )
                        .into_response()
                }
            })
            .post(move |axum::Json(request): axum::Json<Value>| {
                let tx = get_tx_post.clone();
                async move {
                    let method = request["method"].as_str().unwrap_or("").to_string();
                    let id = request["id"].as_u64().unwrap_or(0);
                    if matches!(method.as_str(), "initialize" | "session/load" | "session/set_model") {
                        let ack = json!({"jsonrpc":"2.0","id":id,"result":{}});
                        let _ = tx.send(format!("event: message\ndata: {ack}\n\n")).await;
                        return StatusCode::ACCEPTED.into_response();
                    }
                    if method == "session/prompt" {
                        let (post_tx, post_rx) = tokio::sync::mpsc::channel::<String>(4);
                        tokio::spawn(async move {
                            // SSE comment padding just like Tencent WorkBuddy gateway
                            let _ = post_tx.send(format!(": {}\n\n", " ".repeat(2048))).await;
                            // Push >512 KB across GET /acp using a bounded channel (8 slots):
                            // if client does NOT drain GET /acp concurrently, tx.send().await deadlocks!
                            let thought_pad = "t".repeat(1200);
                            for idx in 0..450 {
                                let evt = json!({
                                    "jsonrpc": "2.0",
                                    "method": "session/update",
                                    "params": {
                                        "sessionId": "s-large",
                                        "update": {
                                            "sessionUpdate": "agent_thought_chunk",
                                            "content": { "type": "text", "text": format!("{idx}:{thought_pad}") }
                                        }
                                    }
                                });
                                let _ = tx.send(format!("event: message\ndata: {evt}\n\n")).await;
                            }
                            for part in ["<!DOCTYPE html><html>", "<body><svg>", "</svg></body></html>"] {
                                let evt = json!({
                                    "jsonrpc": "2.0",
                                    "method": "session/update",
                                    "params": {
                                        "sessionId": "s-large",
                                        "update": {
                                            "sessionUpdate": "agent_message_chunk",
                                            "content": { "type": "text", "text": part }
                                        }
                                    }
                                });
                                let _ = tx.send(format!("event: message\ndata: {evt}\n\n")).await;
                            }
                            let done = json!({
                                "jsonrpc": "2.0",
                                "id": 4,
                                "result": {
                                    "stopReason": "end_turn",
                                    "usage": { "model": "hy4", "inputTokens": 42, "outputTokens": 128, "totalTokens": 170 }
                                }
                            });
                            let _ = post_tx.send(format!("event: message\ndata: {done}\n\n")).await;
                        });
                        let stream = futures_util::stream::unfold(post_rx, |mut rx| async {
                            let msg = rx.recv().await?;
                            Some((Ok::<_, std::io::Error>(msg), rx))
                        });
                        return ([(CONTENT_TYPE, "text/event-stream")], Body::from_stream(stream))
                            .into_response();
                    }
                    StatusCode::OK.into_response()
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let deltas_cb = Arc::clone(&deltas);
        let cb = move |chunk: String| {
            deltas_cb.lock().unwrap().push(chunk);
        };
        let outcome = tokio::time::timeout(
            Duration::from_secs(10),
            read_acp_reply_streaming(
                &client,
                &url,
                "synthetic-token",
                "s-large",
                "hy4std",
                "Draw pelican",
                None,
                10,
                AcpMode::Chat,
                Some(&cb),
            ),
        )
        .await
        .expect("must not deadlock when GET /acp exceeds socket buffer while POST is open");
        server.abort();

        assert!(outcome.error.is_none(), "unexpected error: {:?}", outcome.error);
        assert_eq!(outcome.text, "<!DOCTYPE html><html><body><svg></svg></body></html>");
        assert_eq!(deltas.lock().unwrap().join(""), outcome.text);
        assert_eq!(outcome.response_model.as_deref(), Some("hy4"));
        assert_eq!(
            outcome.usage.as_ref().and_then(|u| u.get("totalTokens")).and_then(Value::as_u64),
            Some(170)
        );
    }

    #[tokio::test]
    async fn chat_mode_auto_cancels_permission_requests_and_does_not_truncate_after_ack() {
        use axum::{
            body::Body,
            http::{header::CONTENT_TYPE, StatusCode},
            response::IntoResponse,
            routing::get,
        };
        use std::sync::{Arc, Mutex};

        let (get_tx, get_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let get_rx = Arc::new(Mutex::new(Some(get_rx)));
        let perm_replied = Arc::new(tokio::sync::Notify::new());
        let perm_replied_post = Arc::clone(&perm_replied);
        let get_tx_post = get_tx.clone();

        let app = axum::Router::new().route(
            "/acp",
            get(move || {
                let rx = get_rx.lock().unwrap().take().unwrap();
                async move {
                    let stream = futures_util::stream::unfold(rx, |mut rx| async {
                        let msg = rx.recv().await?;
                        Some((Ok::<_, std::io::Error>(msg), rx))
                    });
                    ([(CONTENT_TYPE, "text/event-stream")], Body::from_stream(stream)).into_response()
                }
            })
            .post(move |axum::Json(request): axum::Json<Value>| {
                let tx = get_tx_post.clone();
                let perm_replied = Arc::clone(&perm_replied_post);
                async move {
                    // Client reply to server-to-client session/request_permission (id=99)
                    if request.get("id").and_then(Value::as_u64) == Some(99)
                        && request.get("result").is_some()
                    {
                        perm_replied.notify_one();
                        return StatusCode::OK.into_response();
                    }
                    let method = request["method"].as_str().unwrap_or("");
                    if method == "session/prompt" {
                        tokio::spawn(async move {
                            // 1. Bare acknowledgement (no stopReason)
                            let _ = tx.send("data: {\"jsonrpc\":\"2.0\",\"id\":4,\"result\":{}}\n\n".into());
                            // 2. First text chunk
                            let _ = tx.send("data: {\"params\":{\"sessionId\":\"s-perm\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"part1-\"}}}}\n\n".into());
                            // 3. Server asks permission before continuing
                            let _ = tx.send("data: {\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"session/request_permission\",\"params\":{\"sessionId\":\"s-perm\"}}\n\n".into());
                            perm_replied.notified().await;
                            // 4. Second text chunk + terminal stopReason
                            let _ = tx.send("data: {\"params\":{\"sessionId\":\"s-perm\",\"update\":{\"sessionUpdate\":\"agent_message_chunk\",\"content\":{\"type\":\"text\",\"text\":\"part2\"}}}}\n\n".into());
                            let _ = tx.send("data: {\"jsonrpc\":\"2.0\",\"id\":4,\"result\":{\"stopReason\":\"end_turn\"}}\n\n".into());
                        });
                    }
                    StatusCode::OK.into_response()
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let outcome = tokio::time::timeout(
            Duration::from_secs(5),
            read_acp_reply_streaming(
                &client,
                &url,
                "synthetic-token",
                "s-perm",
                "hy4std",
                "prompt",
                None,
                5,
                AcpMode::Chat,
                None,
            ),
        )
        .await
        .expect("permission callback must unblock agent");
        server.abort();

        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        assert_eq!(outcome.text, "part1-part2");
    }

    #[test]
    fn finished_prompt_result_is_not_downgraded_by_late_ack() {
        let mut outcome = AcpOutcome::new("probe-model");
        ReplyDecoder::decode_post(
            r#"{"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}"#,
            "s1",
            &mut outcome,
        )
        .unwrap();
        assert_eq!(outcome.prompt_result, PromptResult::Finished);

        ReplyDecoder::decode_post(r#"{"jsonrpc":"2.0","id":4,"result":{}}"#, "s1", &mut outcome)
            .unwrap();
        assert_eq!(outcome.prompt_result, PromptResult::Finished);
    }

    #[test]
    fn parse_acp_post_error_handles_multiline_json_and_null_fields() {
        let multiline = "{\n  \"id\": 4,\n  \"error\": {\n    \"message\": \"quota limit\"\n  }\n}";
        assert_eq!(
            parse_acp_post_error(multiline).as_deref(),
            Some("quota limit")
        );
        assert!(parse_acp_post_error(
            r#"{"jsonrpc":"2.0","id":4,"error":null,"code":null,"result":{"stopReason":"end_turn"}}"#
        )
        .is_none());
    }

    #[test]
    fn reply_decoder_checks_all_response_ids_and_filters_foreign_sessions() {
        let mut outcome = AcpOutcome::new("probe-model");
        ReplyDecoder::decode_post(
            r#"{"jsonrpc":"2.0","id":99,"method":"session/request_permission","params":{"sessionId":"other"}}"#,
            "s1",
            &mut outcome,
        )
        .unwrap();
        assert!(outcome.pending_server_requests.is_empty());

        ReplyDecoder::decode_post(
            r#"{"jsonrpc":"2.0","code":500,"message":"other error","params":{"sessionId":"other"}}"#,
            "s1",
            &mut outcome,
        )
        .unwrap();
        assert!(outcome.error.is_none());

        ReplyDecoder::decode_post(
            r#"{"jsonrpc":"2.0","id":3,"result":{"_meta":{"codebuddy.ai/errorMessage":"{\"message\":\"model unavailable\"}"}}}"#,
            "s1",
            &mut outcome,
        )
        .unwrap();
        assert_eq!(outcome.error.as_deref(), Some("model unavailable"));
    }

    #[test]
    fn same_origin_rejects_scheme_downgrade_or_host_or_port_change() {
        let base = reqwest::Url::parse("https://acp.example.test/acp").unwrap();
        assert!(same_origin(
            &base,
            &reqwest::Url::parse("https://acp.example.test:443/acp/v2").unwrap()
        ));
        assert!(!same_origin(
            &base,
            &reqwest::Url::parse("http://acp.example.test/acp").unwrap()
        ));
        assert!(!same_origin(
            &base,
            &reqwest::Url::parse("https://other.example.test/acp").unwrap()
        ));
        assert!(!same_origin(
            &base,
            &reqwest::Url::parse("https://acp.example.test:8443/acp").unwrap()
        ));
    }
}
