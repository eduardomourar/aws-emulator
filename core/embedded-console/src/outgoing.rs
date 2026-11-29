// SPDX-License-Identifier: CC0-1.0

//! Calls another `wasi:http` component over `wasi:http/outgoing-handler` — the
//! same boundary this component would cross to reach a real network peer.
//!
//! Built on `wstd::http::Client`, now that everything is genuinely WASI-0.3
//! native end to end. An earlier revision of this file stayed on raw
//! `wit-bindgen` bindings against WASI 0.2.12 because `wstd::http::Client`'s
//! `p2` code path awaits a WASI pollable through `wstd`'s own reactor, which
//! only makes progress when `wstd`'s own `block_on` loop regains control — a
//! caller nested inside a foreign (tokio) runtime would deadlock. `wstd`'s
//! `p3` code path (`target_env = "p3"`) has no such reactor: `Client::send`
//! there is a bare `wasip3::http::client::send(request).await` on the raw
//! async-generated import, which integrates with any standard Rust executor's
//! ordinary `Future`/`Waker` polling — no separate loop to stall on. That
//! removes the original reason to avoid it.
//!
//! This is also why [`call_component`] is now `async fn`: WASI 0.3's
//! `client.send` has no synchronous/blocking variant at the WIT level (`send:
//! async func(...)`), so there is no way to keep this function's old
//! synchronous signature without reintroducing a blocking shim — which is
//! exactly the `wit_bindgen`-task-state conflict this rewrite is for.

/// Sends `request` to `authority` over `wasi:http/outgoing-handler`, plain HTTP
/// (no TLS termination to forward through). Under a browser host, `authority`
/// names no real host and the host's own JS glue decides which component
/// answers it; under a native host (`wasmtime serve`), `authority` is a real
/// loopback `host:port` and this is a genuine network call to the sibling
/// component listening there.
pub async fn call_component(
    authority: &str,
    request: http::Request<bytes::Bytes>,
) -> http::Response<bytes::Bytes> {
    let (mut parts, body) = request.into_parts();
    parts.uri = {
        let mut builder = http::Uri::builder().scheme("http").authority(authority);
        if let Some(path_and_query) = parts.uri.path_and_query() {
            builder = builder.path_and_query(path_and_query.clone());
        }
        builder.build().expect("a well-formed outgoing request URI")
    };
    // The request's `Host` header still names whatever authority its ORIGINAL sender
    // signed for (the front door's address for a client request `embedded-router`
    // forwards, or a real AWS hostname for a request an in-guest AWS SDK client built for
    // `ctx.callback()`) -- never this sibling's loopback authority, since nothing upstream
    // of this call knew about it. Replacing it here keeps the header consistent with the
    // URI above: without this, the peer's own `wasi:http` request validation rejects the
    // request as cross-origin, which is exactly the confused-deputy case that check exists
    // to catch, just not one that applies to a call this function itself is issuing.
    parts.headers.insert(
        http::header::HOST,
        http::HeaderValue::from_str(authority).expect("a loopback authority is a valid header value"),
    );
    let wstd_request = wstd::http::Request::from_parts(parts, wstd::http::body::Body::from(body.to_vec()));

    // A transport failure here — the sibling this authority names isn't running, under a
    // native multi-process topology, or the browser's own dispatch bridge has no component
    // mounted for it — is this emulator's own topology being incomplete, not anything the
    // CALLER did wrong: the caller signed a perfectly good request for a service this
    // deployment just doesn't have running right now. Answering with a synthesized gateway
    // error (that the caller's own retry/error handling can see and act on) keeps that
    // distinct from this component's own trap, which would otherwise look identical to a
    // bug in the request itself.
    let response = match wstd::http::Client::new().send(wstd_request).await {
        Ok(response) => response,
        Err(error) => return unreachable_sibling_response(authority, &error.to_string()),
    };

    let (parts, body) = response.into_parts();
    let body_bytes = {
        use wstd::http::BodyExt;
        match body.into_boxed_body().collect().await {
            Ok(collected) => collected.to_bytes(),
            Err(error) => return unreachable_sibling_response(authority, &error.to_string()),
        }
    };
    http::Response::from_parts(parts, body_bytes)
}

/// The answer for a sibling this emulator's own topology has no running component behind:
/// a 502, the status an HTTP gateway gives for an upstream it could not reach, carrying the
/// same `__type`/`message` shape every service's own refusal does so a caller's existing
/// error handling for an AWS-shaped error recognizes this as one too.
fn unreachable_sibling_response(authority: &str, reason: &str) -> http::Response<bytes::Bytes> {
    http::Response::builder()
        .status(502)
        .header("content-type", "application/json")
        .body(bytes::Bytes::from(format!(
            r#"{{"__type":"InternalFailure","message":"the service behind {authority} could not be reached: {reason}"}}"#
        )))
        .expect("a well-formed response")
}
