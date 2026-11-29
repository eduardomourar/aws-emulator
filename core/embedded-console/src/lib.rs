// SPDX-License-Identifier: CC0-1.0

//! Shared `wasm32-wasip2` component plumbing for every `embedded-*` crate.
//!
//! A pure library (`rlib` only — see `Cargo.toml`), depended on by every
//! `embedded-*` crate so none of them hand-rolls its own `wit-bindgen`/`wstd`
//! glue: [`serving::handle_with`] and [`serving::runtime`] for the
//! `wasi:http/incoming-handler` (server) side, [`outgoing::call_component`]
//! for the `wasi:http/outgoing-handler` (client) side — calling another
//! component the same way this component would reach a real network peer.
//! `embedded-router` (the single front door across every sibling component;
//! see its own module docs) is built on this same pair of primitives, just
//! with no local service of its own to dispatch to first.

#[cfg(target_family = "wasm")]
pub mod outgoing;
#[cfg(target_family = "wasm")]
pub use outgoing::call_component;

#[cfg(target_family = "wasm")]
mod serving;
#[cfg(target_family = "wasm")]
pub use serving::{handle_with, runtime};

#[cfg(target_family = "wasm")]
pub mod sibling;

/// Defines `build_router` and, for `wasm32-wasip2`, the `wasi:http/proxy`
/// component export, for an `embedded-*` crate that registers a single
/// service with no extra internal-only routes. Falls back to
/// [`sibling::SiblingDispatch`] for a request no locally registered service
/// claims, so a cross-service callback (`ctx.callback()`) reaches the right
/// sibling component over `wasi:http/outgoing-handler`.
///
/// `embedded-iam`, `embedded-secretsmanager` and `embedded-router` each need
/// extra internal-only routes, so they keep their own hand-written
/// `build_router`/`wasi_http` instead of using this macro.
#[macro_export]
macro_rules! embedded_service {
    ($service:path) => {
        pub use engine::InMemoryEngine;

        pub fn build_router(engine: std::sync::Arc<InMemoryEngine>) -> smithy_server_runtime::MultiServiceRouter {
            use $service as EmbeddedServiceImpl;

            let mut router = smithy_server_runtime::MultiServiceRouter::new();
            router.register_service(EmbeddedServiceImpl::new(engine));
            #[cfg(target_family = "wasm")]
            router.set_external_dispatch(std::sync::Arc::new($crate::sibling::SiblingDispatch));
            router
        }

        #[cfg(target_family = "wasm")]
        mod wasi_http {
            use std::sync::OnceLock;

            use $crate::{handle_with, runtime};
            use wstd::http::body::Body;
            use wstd::http::{Error, Request, Response};

            fn router() -> &'static smithy_server_runtime::MultiServiceRouter {
                static ROUTER: OnceLock<smithy_server_runtime::MultiServiceRouter> = OnceLock::new();
                ROUTER.get_or_init(|| super::build_router(std::sync::Arc::new(super::InMemoryEngine::new())))
            }

            #[wstd::http_server]
            async fn main(request: Request<Body>) -> Result<Response<Body>, Error> {
                handle_with(request, |mut req| async move {
                    $crate::sibling::restore_recursion_depth(&mut req, router());
                    runtime().block_on(router().dispatch(req))
                })
                .await
            }
        }
    };
}
