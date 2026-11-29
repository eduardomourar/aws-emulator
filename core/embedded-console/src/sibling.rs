// SPDX-License-Identifier: CC0-1.0

//! The signing-name-to-loopback-authority table every `embedded-*` component shares to
//! reach a sibling, for the split-process `wasm32-wasip3` world where there is no single
//! shared `engine::InMemoryEngine` for `OperationContext::callback` to call into directly
//! the way the native, single-process router does (see `vendor/engine`'s module docs).
//!
//! [`SiblingDispatch`] is the `smithy_server_runtime::ExternalDispatch` a component's own
//! `MultiServiceRouter` falls back to for a request no locally registered service claims
//! — which covers both an inbound request `embedded-router`'s front door forwards and an
//! in-process cross-service callback (`ctx.callback()`) a handler makes itself: from the
//! router's point of view both are just "a request nothing local claims."

use std::future::Future;
use std::pin::Pin;

/// (SigV4 signing name, loopback authority of the component that answers it). The
/// signing name is a fixed property of each service's AWS SDK client (its default
/// `signingName`), not something a caller configures, so this table only needs to grow
/// when a new service's `embedded-*` component is added. Each port matches the one the
/// sibling component is told to listen on in `src/bin/serve_native.rs`.
pub const AUTHORITY_BY_SERVICE: &[(&str, &str)] = &[
    ("secretsmanager", "127.0.0.1:9401"),
    ("kms", "127.0.0.1:9402"),
    ("sts", "127.0.0.1:9403"),
    ("iam", "127.0.0.1:9404"),
    ("monitoring", "127.0.0.1:9405"),
    ("codebuild", "127.0.0.1:9406"),
    ("cognito-idp", "127.0.0.1:9407"),
    ("dsql", "127.0.0.1:9408"),
    ("payment-cryptography", "127.0.0.1:9409"),
    ("ecr", "127.0.0.1:9410"),
    ("sqs", "127.0.0.1:9411"),
    ("xray", "127.0.0.1:9412"),
    ("kinesis", "127.0.0.1:9413"),
    ("sns", "127.0.0.1:9414"),
    ("acm", "127.0.0.1:9415"),
    ("route53", "127.0.0.1:9416"),
    ("cloudfront", "127.0.0.1:9417"),
    ("s3", "127.0.0.1:9418"),
    ("ses", "127.0.0.1:9419"),
    ("logs", "127.0.0.1:9420"),
    ("es", "127.0.0.1:9421"),
    ("eks", "127.0.0.1:9422"),
    ("elasticloadbalancing", "127.0.0.1:9423"),
    ("dynamodb", "127.0.0.1:9424"),
    ("apigateway", "127.0.0.1:9425"),
    ("ec2", "127.0.0.1:9426"),
    ("lambda", "127.0.0.1:9427"),
    ("states", "127.0.0.1:9428"),
    ("events", "127.0.0.1:9429"),
    ("application-autoscaling", "127.0.0.1:9430"),
    ("cloudformation", "127.0.0.1:9431"),
    ("ssm", "127.0.0.1:9432"),
    ("ecs", "127.0.0.1:9433"),
    ("scheduler", "127.0.0.1:9434"),
    ("appconfig", "127.0.0.1:9435"),
    ("athena", "127.0.0.1:9436"),
    ("sagemaker", "127.0.0.1:9437"),
    ("rds", "127.0.0.1:9438"),
    ("elasticache", "127.0.0.1:9439"),
];

/// The synthetic authority to forward `request` to, read from the SigV4 credential scope
/// in its `Authorization` header
/// (`AWS4-HMAC-SHA256 Credential=<key>/<date>/<region>/<service>/aws4_request, ...`) —
/// the one signal every signed AWS request carries regardless of wire protocol. `None` if
/// the header is missing, malformed, or names a service with no sibling component behind
/// this table.
pub fn authority_for(request: &http::Request<bytes::Bytes>) -> Option<&'static str> {
    let header = request.headers().get(http::header::AUTHORIZATION)?.to_str().ok()?;
    let credential = header.split("Credential=").nth(1)?;
    let scope = credential.split(|c: char| c == ',' || c.is_whitespace()).next()?;
    let service = scope.split('/').nth(3)?;
    AUTHORITY_BY_SERVICE
        .iter()
        .find(|(name, _)| *name == service)
        .map(|(_, authority)| *authority)
}

/// The refusal for a request whose signing name names no sibling component at all.
pub fn unknown_service_response() -> http::Response<bytes::Bytes> {
    http::Response::builder()
        .status(400)
        .header("content-type", "application/json")
        .body(bytes::Bytes::from_static(
            br#"{"__type":"UnknownOperationException","message":"no service behind this front door claims this request"}"#,
        ))
        .expect("a well-formed response")
}

/// Falls back, for any request a component's own router has no local service for, to
/// [`crate::call_component`] against the sibling [`authority_for`] resolves — the
/// split-process analogue of an in-process `ctx.callback()` in the native, single-engine
/// router.
pub struct SiblingDispatch;

/// Restores the [`smithy_server_runtime::CallbackRecursionDepth`] extension
/// [`crate::outgoing::RECURSION_DEPTH_HEADER`] carried across the wire, on an incoming
/// request this component's own `wasi_http` entry point is about to hand `router` —
/// before `router.dispatch` ever sees it, so every handler's `is_in_process_call`-style
/// check (each service's own, over [`smithy_server_runtime::CallbackRecursionDepth`])
/// reads the same thing it would have read staying inside one process the whole way.
///
/// TRUSTED ONLY when it cannot have been forged: either this router verifies no
/// signature at all ([`emulator_server::authentication_enabled`] off, the same mode
/// that leaves every OTHER authorization decision open too), or the request's own
/// `Authorization` names the access key id [`router`]'s own authenticators vend — which
/// a caller cannot do without the matching secret, and `router.dispatch` independently
/// re-verifies the signature against regardless of this function's own say. A caller
/// who merely KNOWS that access key id (any legitimate direct caller of this emulator's
/// published root credentials, by design) still cannot forge a request that verifies as
/// it without the secret, so trusting the header once the claimed identity matches is no
/// weaker than the account-credential check every one of these services already applies
/// before this signal grants anything.
///
/// The header is removed whether or not it is trusted, so it never reaches a handler as
/// an ordinary header a client could instead have sent itself.
pub fn restore_recursion_depth(
    request: &mut http::Request<bytes::Bytes>,
    router: &smithy_server_runtime::MultiServiceRouter,
) {
    let Some(depth) = request
        .headers_mut()
        .remove(crate::outgoing::RECURSION_DEPTH_HEADER)
        .and_then(|value| value.to_str().ok()?.parse::<u8>().ok())
    else {
        return;
    };
    let trusted = !::emulator_server::authentication_enabled()
        || ::emulator_server::sigv4_credential_scope(request.headers()).is_some_and(|scope| {
            router.vended_credentials().iter().any(|vended| match vended {
                ::emulator_server::VendedCredentials::AwsAccessKey { access_key_id, .. } => {
                    *access_key_id == scope.access_key_id
                }
                _ => false,
            })
        });
    if trusted {
        request.extensions_mut().insert(smithy_server_runtime::CallbackRecursionDepth(depth));
    }
}

impl smithy_server_runtime::ExternalDispatch for SiblingDispatch {
    fn dispatch(
        &self,
        request: http::Request<bytes::Bytes>,
    ) -> Pin<Box<dyn Future<Output = http::Response<bytes::Bytes>> + Send + '_>> {
        Box::pin(async move {
            match authority_for(&request) {
                Some(authority) => crate::call_component(authority, request).await,
                None => unknown_service_response(),
            }
        })
    }
}
