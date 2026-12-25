//! Python history orchestration with original callbacks, objects and slicing.
//! The independent Rust service supplies strict typed queries separately.
use crate::helper_f10::builtin;
use eltdx::__python_compat::{LegacyServicePool, LegacyServiceTask};
use eltdx::f10::collection::{
    history_parameters, reverse_then_window, MONEY_FLOW_HISTORY_SELECTOR,
};
use eltdx_runtime::engine::SIGNAL_POLL_INTERVAL;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PySlice, PyTuple};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[pyfunction]
pub fn money_flow_history<'py>(
    py: Python<'py>,
    api: Bound<'py, PyAny>,
    code: Bound<'py, PyAny>,
    days: Bound<'py, PyAny>,
    start: Bound<'py, PyAny>,
    count: Bound<'py, PyAny>,
    include_raw: Bound<'py, PyAny>,
    scope: Bound<'py, PyDict>,
) -> PyResult<Py<PyAny>> {
    // Attribute lookup precedes argument conversion, just as for obj.params(...).
    let params = api.call_method0("_resolve_f10")?.getattr("params")?;
    let entry = builtin(&scope, "F10_HISTORY_ENTRY")?;
    let selector = MONEY_FLOW_HISTORY_SELECTOR.into_pyobject(py)?.into_any();
    let first_code = builtin(&scope, "split_code")?
        .call1((&code,))?
        .get_item(2)?;
    let day_text = builtin(&scope, "str")?.call1((&days,))?;
    let last_code = builtin(&scope, "split_code")?
        .call1((&code,))?
        .get_item(2)?;
    let mut arguments = vec![entry];
    arguments.extend(history_parameters(
        selector, first_code, day_text, last_code,
    ));
    let response = params.call1(PyTuple::new(py, arguments)?)?;
    finish_response(
        py,
        &code,
        &days,
        &start,
        &count,
        &include_raw,
        &scope,
        response,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish_response(
    py: Python<'_>,
    code: &Bound<'_, PyAny>,
    days: &Bound<'_, PyAny>,
    start: &Bound<'_, PyAny>,
    count: &Bound<'_, PyAny>,
    include_raw: &Bound<'_, PyAny>,
    scope: &Bound<'_, PyDict>,
    response: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    let window = reverse_then_window(
        || {
            // LOAD_GLOBAL tuple precedes LOAD_GLOBAL reversed and the rows property.
            // Materialize all reversed rows even for an empty/outside window.
            let tuple = builtin(scope, "tuple")?;
            let reversed = builtin(scope, "reversed")?;
            tuple.call1((reversed.call1((response.getattr("rows")?,))?,))
        },
        |rows| {
            let stop = if count.is_none() {
                py.None().into_bound(py)
            } else {
                py.import("operator")?
                    .getattr("add")?
                    .call1((&start, &count))?
            };
            // A slice expression uses the actual type, not a module's `slice` name.
            let slice = py.get_type::<PySlice>().call1((&start, stop, py.None()))?;
            rows.get_item(slice)
        },
    )?;
    let payload = if include_raw.is_truthy()? {
        let dumps = builtin(scope, "json")?.getattr("dumps")?;
        let raw = response.getattr("raw")?;
        let kwargs = PyDict::new(py);
        kwargs.set_item("ensure_ascii", false)?;
        kwargs.set_item("separators", (",", ":"))?;
        dumps
            .call((raw,), Some(&kwargs))?
            .call_method1("encode", ("utf-8",))?
    } else {
        PyBytes::new(py, b"").into_any()
    };
    let constructor = builtin(scope, "FundFlowRangeSeries")?;
    let kwargs = PyDict::new(py);
    kwargs.set_item("code", code)?;
    kwargs.set_item("days", days)?;
    let single_code = builtin(scope, "split_code")?.call1((&code,))?.get_item(2)?;
    kwargs.set_item("codes", PyTuple::new(py, [single_code])?)?;
    kwargs.set_item("rows", window)?;
    kwargs.set_item("raw_payload", payload)?;
    Ok(constructor.call((), Some(&kwargs))?.unbind())
}

struct HistoryArguments {
    post: Py<PyAny>,
    days: Py<PyAny>,
    start: Py<PyAny>,
    count: Py<PyAny>,
    include_raw: Py<PyAny>,
    scope: Py<PyDict>,
}

impl HistoryArguments {
    fn query(&self, py: Python<'_>, code: String) -> PyResult<Py<PyAny>> {
        let scope = self.scope.bind(py);
        let code = code.into_pyobject(py)?.into_any();
        let entry = builtin(scope, "F10_HISTORY_ENTRY")?;
        let selector = MONEY_FLOW_HISTORY_SELECTOR.into_pyobject(py)?.into_any();
        let first_code = builtin(scope, "split_code")?.call1((&code,))?.get_item(2)?;
        let day_text = builtin(scope, "str")?.call1((self.days.bind(py),))?;
        let last_code = builtin(scope, "split_code")?.call1((&code,))?.get_item(2)?;
        let body = PyDict::new(py);
        body.set_item(
            "Params",
            PyList::new(
                py,
                history_parameters(selector, first_code, day_text, last_code),
            )?,
        )?;
        let response = self.post.bind(py).call1((entry, body))?;
        finish_response(
            py,
            &code,
            self.days.bind(py),
            self.start.bind(py),
            self.count.bind(py),
            self.include_raw.bind(py),
            scope,
            response,
        )
    }
}

enum HistoryFailure {
    Python(PyErr),
    Service(eltdx::Error),
}

fn service_error(py: Python<'_>, error: eltdx::Error) -> PyErr {
    if error.kind() == eltdx::ErrorKind::InvalidArgument {
        return pyo3::exceptions::PyValueError::new_err(error.message().to_owned());
    }
    let message = if error.kind() == eltdx::ErrorKind::Closed {
        "F10 client is closed"
    } else {
        error.message()
    };
    match py
        .import("eltdx.exceptions")
        .and_then(|module| module.getattr("TransportError"))
        .and_then(|kind| kind.call1((message,)))
    {
        Ok(value) => PyErr::from_value(value),
        Err(error) => error,
    }
}

struct HistoryBatch {
    pool: Arc<LegacyServicePool>,
    inputs: std::iter::Enumerate<std::vec::IntoIter<String>>,
    outputs: Vec<Option<Py<PyAny>>>,
    active: Vec<(usize, LegacyServiceTask<PyResult<Py<PyAny>>>)>,
    maximum: usize,
    arguments: Arc<HistoryArguments>,
    failure: Option<(usize, HistoryFailure)>,
    cancelled: bool,
    ready: mpsc::Sender<()>,
    notifications: mpsc::Receiver<()>,
}

impl HistoryBatch {
    fn advance(&mut self, timeout: Duration) -> bool {
        let entry = Instant::now();
        loop {
            while self.notifications.try_recv().is_ok() {}
            self.poll_active();
            while self.active.len() < self.maximum && self.failure.is_none() && !self.cancelled {
                self.poll_active();
                if self.failure.is_some() {
                    break;
                }
                let Some((index, code)) = self.inputs.next() else {
                    break;
                };
                let arguments = Arc::clone(&self.arguments);
                let mut pending = self
                    .pool
                    .start(move || Ok(Python::attach(|py| arguments.query(py, code))));
                pending.notify_when_ready(self.ready.clone());
                self.active.push((index, pending));
                if entry.elapsed() >= timeout {
                    self.poll_active();
                    return self.is_finished();
                }
            }
            if self.is_finished() {
                return true;
            }
            let remaining = timeout.saturating_sub(entry.elapsed());
            if remaining.is_zero() {
                return false;
            }
            let _ = self.notifications.recv_timeout(remaining);
        }
    }

    fn poll_active(&mut self) {
        for (index, mut pending) in std::mem::take(&mut self.active) {
            let failure = match pending.poll() {
                Ok(Some(Ok(Ok(output)))) => {
                    self.outputs[index] = Some(output);
                    continue;
                }
                Ok(Some(Ok(Err(error)))) => HistoryFailure::Python(error),
                Ok(Some(Err(error))) | Err(error) => HistoryFailure::Service(error),
                Ok(None) => {
                    self.active.push((index, pending));
                    continue;
                }
            };
            if self
                .failure
                .as_ref()
                .is_none_or(|(previous, _)| index < *previous)
            {
                self.failure = Some((index, failure));
            }
        }
    }

    fn cancel(&mut self) {
        self.cancelled = true;
        self.active
            .retain_mut(|(_, pending)| !pending.cancel_queued());
    }

    fn is_finished(&self) -> bool {
        self.active.is_empty()
            && (self.cancelled || self.failure.is_some() || self.inputs.len() == 0)
    }
}

#[pyclass(module = "eltdx._native", frozen)]
pub struct NativeHistoryBatch {
    pool: Arc<LegacyServicePool>,
    capacity: usize,
}

#[pymethods]
impl NativeHistoryBatch {
    #[new]
    fn new(py: Python<'_>, capacity: usize) -> PyResult<Self> {
        let pool = LegacyServicePool::new(capacity).map_err(|error| service_error(py, error))?;
        Ok(Self {
            pool: Arc::new(pool),
            capacity,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        py: Python<'_>,
        f10: Bound<'_, PyAny>,
        codes: Vec<String>,
        days: Bound<'_, PyAny>,
        start: Bound<'_, PyAny>,
        count: Bound<'_, PyAny>,
        include_raw: Bound<'_, PyAny>,
        workers: usize,
        scope: Bound<'_, PyDict>,
    ) -> PyResult<Py<PyAny>> {
        if workers == 0 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "workers must be a positive integer",
            ));
        }
        let (ready, notifications) = mpsc::channel();
        let mut batch = HistoryBatch {
            pool: Arc::clone(&self.pool),
            inputs: codes.clone().into_iter().enumerate(),
            outputs: std::iter::repeat_with(|| None).take(codes.len()).collect(),
            active: Vec::new(),
            maximum: workers.min(self.capacity).min(codes.len()).max(1),
            arguments: Arc::new(HistoryArguments {
                post: f10.getattr("_post")?.unbind(),
                days: days.unbind(),
                start: start.unbind(),
                count: count.unbind(),
                include_raw: include_raw.unbind(),
                scope: scope.unbind(),
            }),
            failure: None,
            cancelled: false,
            ready,
            notifications,
        };
        loop {
            let finished = py.detach(|| batch.advance(SIGNAL_POLL_INTERVAL));
            if let Err(signal_error) = py.check_signals() {
                py.detach(|| {
                    batch.cancel();
                    while !batch.advance(SIGNAL_POLL_INTERVAL) {}
                });
                return Err(signal_error);
            }
            if finished {
                break;
            }
        }
        if let Some((_, failure)) = batch.failure {
            return Err(match failure {
                HistoryFailure::Python(error) => error,
                HistoryFailure::Service(error) => service_error(py, error),
            });
        }
        let result = PyDict::new(py);
        for (code, output) in codes.into_iter().zip(batch.outputs) {
            let output = output.ok_or_else(|| {
                pyo3::exceptions::PyRuntimeError::new_err("native history batch result is missing")
            })?;
            result.set_item(code, output)?;
        }
        Ok(result.into_any().unbind())
    }

    fn close(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| {
            self.pool
                .close_until(Instant::now() + Duration::from_secs(1))
        })
        .map_err(|error| service_error(py, error))
    }
}
