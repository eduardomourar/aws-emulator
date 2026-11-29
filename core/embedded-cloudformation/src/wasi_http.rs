// SPDX-License-Identifier: CC0-1.0

//! `wasi:http/proxy` component export: bridges the WASI HTTP guest ABI to
//! [`crate::build_router`]'s [`smithy_server_runtime::MultiServiceRouter`].
//!
//! A request this router has no local service for falls back to
//! `wasi:http/outgoing-handler` — a real outbound HTTP call — via
//! [`embedded_console::sibling::SiblingDispatch`], the same fallback every other
//! `embedded-*` component uses. SSM, ECR and IAM never take this path: they are
//! registered on this SAME router (see `lib.rs`), so CloudFormation's calls to them are
//! answered in-process instead.

use std::sync::OnceLock;

use embedded_console::handle_with;
use embedded_console::sibling::SiblingDispatch;

fn router() -> &'static smithy_server_runtime::MultiServiceRouter {
    static ROUTER: OnceLock<smithy_server_runtime::MultiServiceRouter> = OnceLock::new();
    ROUTER.get_or_init(|| {
        let mut router = crate::build_router(std::sync::Arc::new(crate::InMemoryEngine::new()));
        router.set_external_dispatch(std::sync::Arc::new(SiblingDispatch));
        router
    })
}

// `router().dispatch(req)` is awaited directly here, not driven through the shared
// `embedded_console::runtime()` tokio `Runtime` every other `embedded-*` component uses:
// CloudFormation's own state no longer uses `tokio::time`/`tokio::spawn` on this target (see
// `state::background_task`), and a `current_thread` runtime's `block_on` idle-parks on a REAL
// OS wait with nothing able to ever wake it the moment nothing it recognizes is pending (see
// `.agents/16`) — exactly what happens once its own sleeps stop registering with tokio's timer
// wheel at all. `main` below is ALREADY an async export the host drives (`#[wstd::http_server]`
// lowers it to `wasi:http/handler#handle`'s own async-lift machinery), so dispatching needs no
// runtime of its own to drive it — wrapping it in `wstd::runtime::block_on` (which sets up a
// SEPARATE top-level async task state) instead panics reentering `wit_bindgen`'s own task
// state from inside an export it already owns.
#[wstd::http_server]
async fn main(
    request: wstd::http::Request<wstd::http::body::Body>,
) -> Result<wstd::http::Response<wstd::http::body::Body>, wstd::http::Error> {
    handle_with(request, |mut req| {
        embedded_console::sibling::restore_recursion_depth(&mut req, router());
        router().dispatch(req)
    })
    .await
}
