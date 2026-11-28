// SPDX-License-Identifier: CC0-1.0

//! `wasi:http/proxy` component export: the one incoming-handler every console
//! bundle's AWS SDK client is pointed at. Unlike every other `embedded-*`
//! component, this one dispatches nothing itself — [`crate`]'s module docs
//! cover why and how.

use embedded_console::sibling::{authority_for, unknown_service_response};
use embedded_console::{call_component, handle_with};

#[wstd::http_server]
async fn main(
    request: wstd::http::Request<wstd::http::body::Body>,
) -> Result<wstd::http::Response<wstd::http::body::Body>, wstd::http::Error> {
    handle_with(request, |req| async move {
        match authority_for(&req) {
            Some(authority) => call_component(authority, req).await,
            None => unknown_service_response(),
        }
    })
    .await
}
