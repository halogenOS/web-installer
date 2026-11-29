// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use js_sys::Promise;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::{Closure, wasm_bindgen};
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen]
extern "C" {
    #[derive(Clone)]
    pub(crate) type AbortController;

    #[wasm_bindgen(constructor)]
    pub(crate) fn new() -> AbortController;

    #[wasm_bindgen(method, getter)]
    pub(crate) fn signal(this: &AbortController) -> JsValue;

    #[wasm_bindgen(method)]
    fn abort(this: &AbortController);

    #[wasm_bindgen(method, js_name = abort)]
    pub(crate) fn abort_with(this: &AbortController, reason: &JsValue);
}

pub(crate) struct CpuJobRun {
    outcome: JsFuture,
    abort: AbortController,
    _report_while_the_job_runs: Closure<dyn Fn(JsValue)>,
}

impl CpuJobRun {
    pub(crate) fn new(
        outcome: Promise,
        abort: AbortController,
        report: Closure<dyn Fn(JsValue)>,
    ) -> Self {
        Self {
            outcome: JsFuture::from(outcome),
            abort,
            _report_while_the_job_runs: report,
        }
    }
}

impl Future for CpuJobRun {
    type Output = Result<JsValue, JsValue>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.get_mut().outcome).poll(context)
    }
}

impl Drop for CpuJobRun {
    fn drop(&mut self) {
        self.abort.abort();
    }
}
