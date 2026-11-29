// SPDX-License-Identifier: CC0-1.0

//! CloudFormation in-process emulator, built for `wasm32-wasip3`.
//!
//! Hand-written (not `embedded_console::embedded_service!`-generated) because it mounts
//! CloudFormation alongside SSM, ECR, IAM, S3 and KMS on one shared engine: CloudFormation's
//! provisioning calls each of those via `ctx.callback()` from WITHIN the handler
//! answering the incoming request (not from a detached task), and a wasm component
//! making an outgoing call while still inside its own export traps on this toolchain —
//! see `embedded_components.rs`'s comment on why `cloudformation` is not in
//! `SIMPLE_EMBEDDED_COMPONENTS`. Registering all six on the SAME `MultiServiceRouter`
//! answers those calls in-process, the way the native multi-service build already
//! does, crossing no component boundary (and so hitting no such trap) for them.
//!
//! S3 and KMS are here for the same reason: the CDK bootstrap stack (`CDKToolkit`) — the
//! first stack any `cdk deploy`/`cdk bootstrap` run against this emulator creates — provisions
//! an `AWS::S3::Bucket` (the asset bucket) and an `AWS::KMS::Key`/`AWS::KMS::Alias` (that
//! bucket's encryption key) alongside the `AWS::ECR::Repository`/`AWS::IAM::Role` SSM already
//! covered, so bootstrapping would otherwise cross a component boundary for them too.
//!
//! `SiblingDispatch` is still set as the external-dispatch fallback (see `wasi_http.rs`),
//! for every OTHER resource type CloudFormation provisions.

use std::sync::Arc;

pub use engine::InMemoryEngine;
use smithy_server_runtime::MultiServiceRouter;

pub fn build_router(engine: Arc<InMemoryEngine>) -> MultiServiceRouter {
    let mut router = MultiServiceRouter::new();
    router.register_service(service_com_amazonaws_cloudformation_cloudformation::EmulatedService::new(
        engine.clone(),
    ));
    router.register_service(service_com_amazonaws_ssm_amazonssm::EmulatedService::new(engine.clone()));
    router.register_service(
        service_com_amazonaws_ecr_amazonec2containerregistry_v20150921::EmulatedService::new(engine.clone()),
    );
    router.register_service(service_com_amazonaws_iam_awsidentitymanagementv20100508::EmulatedService::new(
        engine.clone(),
    ));
    router.register_service(service_com_amazonaws_s3_amazons3::EmulatedService::new(engine.clone()));
    router.register_service(service_com_amazonaws_kms_trentservice::EmulatedService::new(engine));
    router
}

#[cfg(target_family = "wasm")]
mod wasi_http;
