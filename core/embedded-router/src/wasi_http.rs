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
    handle_with(request, |mut req| async move {
        // This is the one entry point a CLIENT outside the emulator reaches, so a request
        // through here is never the in-process callback `embedded_console::sibling`'s
        // depth header stands for — strip it rather than let a client simply send it
        // itself, the one case `sibling::restore_recursion_depth`'s own trust check does
        // not independently catch (authentication off trusts the header unconditionally).
        req.headers_mut().remove(embedded_console::outgoing::RECURSION_DEPTH_HEADER);
        match authority_for(&req) {
            Some(authority) => call_component(authority, req).await,
            None => unknown_service_response(),
        }
    })
    .await
}
