// SPDX-License-Identifier: CC0-1.0

//! A detached task that outlives the call that started it — native and `wasm32` need a
//! different primitive for that.
//!
//! Native: `tokio::spawn` detaches a future onto the shared runtime; the task is a normal
//! OS-thread-pool-scheduled future with no relationship to any Component Model call at all,
//! because there is no Component Model boundary in a single native process.
//!
//! `wasm32`: a bare `tokio::spawn`'d future (even on the current-thread runtime every
//! `wasi:http` handler already runs on) is invisible to the host's own async-task
//! bookkeeping — from the Component Model's point of view nothing started it, so when it
//! later makes an outgoing call of its own (`ctx.callback()`, to another sibling
//! component), that call has no task to belong to and traps (`cannot enter component
//! instance` / `unreachable`). [`wstd::runtime::spawn`] (backed by [`wasip3::spawn_local`],
//! Component Model async's own "run this after the export's return value is produced"
//! primitive) fixes THAT trap, but only lets the task outlive the triggering request up to
//! the point the HOST considers the exporting `handle` call finished — past that, the next
//! unrelated incoming request's own export call starts with task state this detached task
//! is still holding, and `wit_bindgen`'s bookkeeping (which assumes one export's task state
//! is fully torn down before the next begins) asserts (`task_state::get().is_null()`). A
//! task meant to keep running across MULTIPLE future client calls — what every current
//! caller of this function asks for — cannot be expressed as a Component Model subtask at
//! all on this target, detached or not.
//!
//! So on `wasm32` this does not spawn anything: the future is dropped unpolled. Every
//! current caller already has a documented, correct fallback for that — this module exists
//! so a client that reads a stack/change set/detection's progress sees exactly what it would
//! have seen had THIS task run and gotten there first
//! ([`super::stack_progress`], [`super::provider_driver::drive_landed_answer`],
//! [`super::stack_set_events::settle_when_due`], [`super::drift_events::settle_when_due`]
//! each materialise through the same `settle`/`advance_stabilisations_in` path a read goes
//! through); the ONLY loss is the proactive EventBridge push a client that never reads again
//! would otherwise still have gotten. [`super::private_macro::start`] is the one caller
//! withOUT a read-side equivalent for the actual work (invoking a registered macro's
//! function) — that macro answer is lost on `wasm32`, but the change set it was computing
//! still resolves, once `MACRO_ANSWER_DEADLINE` passes, to the same "never answered" failure
//! its own deadline settles on any target when the task genuinely never got to run.

#[cfg(not(target_family = "wasm"))]
pub(super) fn spawn_detached(future: impl ::std::future::Future<Output = ()> + Send + 'static) {
    ::tokio::spawn(future);
}

#[cfg(target_family = "wasm")]
pub(super) fn spawn_detached(_future: impl ::std::future::Future<Output = ()> + 'static) {}

/// [`tokio::time::sleep`] needs an active Tokio runtime polling it; a future spawned with
/// [`spawn_detached`] on `wasm32` is polled by `wasip3`'s own executor instead, which
/// cannot drive a Tokio timer. Every sleep inside a [`spawn_detached`] future must go
/// through this instead of `tokio::time::sleep` directly.
#[cfg(not(target_family = "wasm"))]
pub(super) async fn sleep(duration: ::std::time::Duration) {
    ::tokio::time::sleep(duration).await;
}

#[cfg(target_family = "wasm")]
pub(super) async fn sleep(duration: ::std::time::Duration) {
    ::wstd::task::sleep(duration.into()).await;
}

/// [`tokio::time::timeout`] needs the same active Tokio runtime [`sleep`] does; use this
/// instead everywhere a call is raced against a deadline.
#[cfg(not(target_family = "wasm"))]
pub(super) async fn timeout<F: ::std::future::Future>(
    duration: ::std::time::Duration,
    future: F,
) -> Result<F::Output, ()> {
    ::tokio::time::timeout(duration, future).await.map_err(|_elapsed| ())
}

#[cfg(target_family = "wasm")]
pub(super) async fn timeout<F: ::std::future::Future>(
    duration: ::std::time::Duration,
    future: F,
) -> Result<F::Output, ()> {
    use ::wstd::future::FutureExt as _;
    let deadline: ::wstd::time::Duration = duration.into();
    future.timeout(deadline).await.map_err(|_elapsed| ())
}

/// One in-process call's task, held so that dropping this guard CANCELS it.
///
/// A plain detached task (native: a dropped [`tokio::task::JoinHandle`]; `wasm32`: a
/// [`wstd::runtime::spawn`] task with [`detach`](wstd::runtime::Task::detach) called) keeps
/// running after the caller that wanted its answer goes away — a disconnected client, a
/// ceiling that ran out, a cancelled operation. Keeping the handle here and never detaching it
/// makes the task's lifetime the caller's: whatever drops the awaiting future stops the work
/// it set off instead of leaving it running (and spawning further levels of its own).
#[cfg(not(target_family = "wasm"))]
pub(super) struct SpawnedCall<T>(::tokio::task::JoinHandle<T>);

#[cfg(not(target_family = "wasm"))]
impl<T: Send + 'static> SpawnedCall<T> {
    pub(super) fn new(future: impl ::std::future::Future<Output = T> + Send + 'static) -> Self {
        Self(::tokio::spawn(future))
    }

    /// What the task answered, or `Err` where it was cancelled or panicked — a panic in
    /// another service's handler is that service's own fault and is not swallowed, it is
    /// reported as the failure of this call.
    pub(super) async fn answered(&mut self) -> Result<T, String> {
        (&mut self.0).await.map_err(|error| error.to_string())
    }
}

#[cfg(not(target_family = "wasm"))]
impl<T> Drop for SpawnedCall<T> {
    fn drop(&mut self) {
        // A task that has already answered is finished, and aborting a finished task does
        // nothing — so this is the cancellation path only.
        self.0.abort();
    }
}

#[cfg(target_family = "wasm")]
pub(super) struct SpawnedCall<T: 'static>(Option<::wstd::runtime::Task<T>>);

#[cfg(target_family = "wasm")]
impl<T: 'static> SpawnedCall<T> {
    pub(super) fn new(future: impl ::std::future::Future<Output = T> + 'static) -> Self {
        Self(Some(::wstd::runtime::spawn(future)))
    }

    /// What the task answered. [`async_task::Task`] cancels on drop by itself (it is never
    /// [`detach`](wstd::runtime::Task::detach)ed here), so there is no cancelled/panicked
    /// case to report distinctly on this target — a panic aborts the whole component anyway,
    /// since `wasm32` builds this crate with `panic = "abort"`.
    pub(super) async fn answered(&mut self) -> Result<T, String> {
        Ok(self
            .0
            .take()
            .expect("answered called more than once on the same SpawnedCall")
            .await)
    }
}
