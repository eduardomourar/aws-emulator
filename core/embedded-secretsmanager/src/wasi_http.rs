// SPDX-License-Identifier: CC0-1.0

//! `wasi:http/proxy` component export: bridges the WASI HTTP guest ABI to
//! [`crate::build_router`]'s [`smithy_server_runtime::MultiServiceRouter`].
//!
//! A request this router has no local service for (KMS, called by Secrets
//! Manager's envelope crypto) falls back to `wasi:http/outgoing-handler` — a
//! real outbound HTTP call, the same boundary this component would cross to
//! reach any other network peer — via [`embedded_console::sibling::SiblingDispatch`],
//! the same fallback every other `embedded-*` component uses.
//!
//! This crate's authorization fallback (`authorization.rs`'s `caller()`, in
//! the Secrets Manager service crate) ALSO calls out, to IAM, but DIRECTLY —
//! via `embedded_console::call_component`, bypassing this router's own
//! dispatch/`ExternalDispatch` fallback entirely, since it isn't answering a
//! request the local router tried to route; it's the service crate reaching
//! out on its own, mid-operation. Both call sites share the one
//! `call_component` helper from `aws-emulator-embedded-console`.

use std::sync::OnceLock;

use embedded_console::sibling::SiblingDispatch;
use embedded_console::{handle_with, runtime};

fn router() -> &'static smithy_server_runtime::MultiServiceRouter {
    static ROUTER: OnceLock<smithy_server_runtime::MultiServiceRouter> = OnceLock::new();
    ROUTER.get_or_init(|| {
        let mut router = crate::build_router(std::sync::Arc::new(crate::InMemoryEngine::new()));
        router.set_external_dispatch(std::sync::Arc::new(SiblingDispatch));
        router
    })
}

#[wstd::http_server]
async fn main(
    request: wstd::http::Request<wstd::http::body::Body>,
) -> Result<wstd::http::Response<wstd::http::body::Body>, wstd::http::Error> {
    handle_with(request, |mut req| async move {
        embedded_console::sibling::restore_recursion_depth(&mut req, router());
        runtime().block_on(router().dispatch(req))
    })
    .await
}
