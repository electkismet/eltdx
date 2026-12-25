use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eltdx::__python_compat::{
    legacy_capital_collect, legacy_finance_recover, LegacyBarSeries, LegacyBarTime,
    LegacyCapitalCollection, LegacyCapitalPage, LegacyCapitalSource, LegacyExecutor,
    LegacyFinanceError, LegacyFinancePage, LegacyFinanceSource, LegacyOperation,
    LegacySecurityPage, LegacyServiceTask, LegacyTradeRead,
};
use eltdx::types::HqMarket;
use eltdx::{CancellationToken, Error, ErrorKind, RawPolicy};
use eltdx_protocol::commands::corporate::{CapitalChangesRequest, FinanceBatchRequest};
use eltdx_protocol::unit::Market;
use eltdx_protocol::{CommandRequest, CommandResponse, ProtocolError};
use eltdx_runtime::engine::SIGNAL_POLL_INTERVAL;
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use crate::{error, request, response};

pub(crate) struct Options {
    pub workers: usize,
    pub collect: bool,
    pub opening: bool,
    pub maximum_pages: Option<usize>,
    pub bar_time: LegacyBarTime,
    pub bulk: bool,
}

#[derive(Clone, Copy)]
enum Kind {
    Bars,
    Minutes,
    Trades,
    TradeRead,
    Corporate,
    CapitalCollect,
    FinanceCollect,
    MoneyFlow,
    Quotes,
    SecurityPages,
}

enum Input {
    Request(CommandRequest),
    Minutes {
        request: CommandRequest,
        markets: Vec<HqMarket>,
    },
    SecurityPages {
        market: HqMarket,
        page_size: usize,
    },
}

enum Output {
    Response(CommandResponse),
    Bars(LegacyBarSeries),
    TradeRead(Box<LegacyTradeRead>),
    SecurityPages(Vec<LegacySecurityPage>),
    CapitalPages(Vec<CommandResponse>),
    Finance {
        pages: Vec<CommandResponse>,
        missing: Vec<String>,
        recovered: bool,
    },
}

impl Kind {
    fn parse(value: &str) -> PyResult<Self> {
        match value {
            "bars" => Ok(Self::Bars),
            "minutes" => Ok(Self::Minutes),
            "trades" => Ok(Self::Trades),
            "trade_read" => Ok(Self::TradeRead),
            "corporate" => Ok(Self::Corporate),
            "capital_collect" => Ok(Self::CapitalCollect),
            "finance_collect" => Ok(Self::FinanceCollect),
            "money_flow" => Ok(Self::MoneyFlow),
            "quotes" => Ok(Self::Quotes),
            "security_pages" => Ok(Self::SecurityPages),
            _ => Err(PyValueError::new_err(format!(
                "unsupported native batch kind: {value:?}"
            ))),
        }
    }

    fn prepare(self, py: Python<'_>, command: u16, payload: &Bound<'_, PyAny>) -> PyResult<Input> {
        let payload = payload.cast::<PyDict>()?;
        let request = request::from_python(py, command, Some(payload))?;
        match (self, &request) {
            (Self::Bars, CommandRequest::Klines(_) | CommandRequest::DelistedKlines(_))
            | (
                Self::TradeRead,
                CommandRequest::TodayTicks(_) | CommandRequest::HistoricalTicks(_),
            )
            | (Self::CapitalCollect, CommandRequest::CapitalChanges(_))
            | (Self::FinanceCollect, CommandRequest::FinanceBatch(_)) => {
                Ok(Input::Request(request))
            }
            (Self::Bars, _) => Err(PyValueError::new_err("native bars require an OHLC command")),
            (Self::TradeRead, _) => Err(PyValueError::new_err("native trade read requires ticks")),
            (Self::CapitalCollect, _) => Err(PyValueError::new_err(
                "native capital collect requires capital changes",
            )),
            (Self::FinanceCollect, _) => Err(PyValueError::new_err(
                "native finance collect requires finance batch",
            )),
            (Self::Minutes, _) => {
                let original_code = payload
                    .get_item("code")?
                    .ok_or_else(|| PyValueError::new_err("minute code is required"))?
                    .extract::<String>()?;
                let priced = match &request {
                    CommandRequest::TodayIntraday(_)
                    | CommandRequest::HistoricalIntraday(_)
                    | CommandRequest::RecentIntraday(_) => true,
                    CommandRequest::IntradayAux(_) | CommandRequest::Sparkline(_) => false,
                    _ => {
                        return Err(PyValueError::new_err(
                            "native minutes require a minute-domain command",
                        ))
                    }
                };
                Ok(Input::Minutes {
                    request,
                    markets: if priced {
                        minute_markets(&original_code)
                    } else {
                        Vec::new()
                    },
                })
            }
            (Self::SecurityPages, CommandRequest::SecurityList(query)) => {
                let page_size = payload
                    .get_item("page_size")?
                    .map(|value| value.extract::<usize>())
                    .transpose()?
                    .unwrap_or(usize::from(query.limit));
                Ok(Input::SecurityPages {
                    market: match query.market {
                        Market::Shanghai => HqMarket::Shanghai,
                        Market::Shenzhen => HqMarket::Shenzhen,
                        Market::Beijing => HqMarket::Beijing,
                    },
                    page_size,
                })
            }
            (Self::SecurityPages, _) => Err(PyValueError::new_err(
                "native security pages require a security-list command",
            )),
            _ => Ok(Input::Request(request)),
        }
    }

    fn execute(
        self,
        executor: &LegacyExecutor,
        namespace: &str,
        input: Input,
        options: &Options,
        token: CancellationToken,
    ) -> eltdx::Result<Output> {
        let operation =
            executor.begin_operation(self.operation_name(), self.raw(&input), Some(token))?;
        let output = match (self, input) {
            (Self::Bars, Input::Request(request)) => Output::Bars(operation.bars(
                request,
                options.collect,
                options.maximum_pages,
                options.bar_time.clone(),
            )?),
            (Self::Minutes, Input::Minutes { request, markets }) => {
                if !markets.is_empty() {
                    operation.prepare_hq_metadata(namespace, &markets)?;
                }
                Output::Response(operation.minutes(request)?)
            }
            (Self::TradeRead, Input::Request(request)) => {
                Output::TradeRead(Box::new(operation.trade_read(
                    request,
                    options.collect,
                    options.opening,
                    options.maximum_pages,
                )?))
            }
            (Self::Trades, Input::Request(request)) => Output::Response(operation.trades(request)?),
            (Self::Corporate, Input::Request(request)) => {
                Output::Response(operation.corporate(request)?)
            }
            (Self::MoneyFlow, Input::Request(request)) => {
                Output::Response(operation.money_flow(request)?)
            }
            (Self::Quotes, Input::Request(request)) => {
                Output::Response(operation.quotes(request, None)?)
            }
            (Self::SecurityPages, Input::SecurityPages { market, page_size }) => {
                Output::SecurityPages(operation.security_pages(namespace, market, page_size)?)
            }
            (Self::CapitalCollect, Input::Request(CommandRequest::CapitalChanges(request))) => {
                let mut source = CapitalSource {
                    operation: &operation,
                    request,
                };
                match legacy_capital_collect(source.request.codes().len(), &mut source)? {
                    LegacyCapitalCollection::Pages(pages) => Output::CapitalPages(pages),
                    LegacyCapitalCollection::Custom(page) => Output::CapitalPages(vec![page]),
                }
            }
            (Self::FinanceCollect, Input::Request(CommandRequest::FinanceBatch(request))) => {
                let indices = (0..request.codes().len()).collect::<Vec<_>>();
                let mut source = FinanceSource {
                    operation: &operation,
                    request,
                    missing: Vec::new(),
                };
                let result = legacy_finance_recover(&indices, &mut source)?;
                Output::Finance {
                    pages: result.responses,
                    missing: source.missing,
                    recovered: result.recovered,
                }
            }
            _ => {
                return Err(Error::new(
                    ErrorKind::Internal,
                    "native batch input does not match its kind",
                ))
            }
        };
        operation.finish()?;
        Ok(output)
    }

    fn operation_name(self) -> &'static str {
        match self {
            Self::Bars => "python_bars",
            Self::Minutes => "python_minutes",
            Self::Trades => "python_trades",
            Self::TradeRead => "python_trade_read",
            Self::Corporate | Self::CapitalCollect | Self::FinanceCollect => "python_corporate",
            Self::MoneyFlow => "python_money_flow",
            Self::Quotes => "python_quotes",
            Self::SecurityPages => "python_codes_all",
        }
    }

    fn raw(self, input: &Input) -> RawPolicy {
        let retain = match (self, input) {
            (Self::Bars, Input::Request(CommandRequest::Klines(request))) => request.include_raw,
            (Self::Bars, Input::Request(CommandRequest::DelistedKlines(request))) => {
                request.include_raw
            }
            (Self::TradeRead, Input::Request(CommandRequest::TodayTicks(request))) => {
                request.include_raw
            }
            (Self::TradeRead, Input::Request(CommandRequest::HistoricalTicks(request))) => {
                request.include_raw
            }
            (Self::Minutes, Input::Minutes { request, .. }) => match request {
                CommandRequest::TodayIntraday(request) => request.include_raw,
                CommandRequest::HistoricalIntraday(request) => request.include_raw,
                CommandRequest::RecentIntraday(request) => request.include_raw,
                CommandRequest::IntradayAux(request) => request.include_raw,
                CommandRequest::Sparkline(request) => request.include_raw,
                _ => false,
            },
            (Self::SecurityPages, _) => false,
            _ => true,
        };
        if retain {
            RawPolicy::RetainPayload
        } else {
            RawPolicy::Omit
        }
    }
}

struct CapitalSource<'operation> {
    operation: &'operation LegacyOperation,
    request: CapitalChangesRequest,
}

impl LegacyCapitalSource for CapitalSource<'_> {
    type Response = CommandResponse;
    type Error = Error;

    fn fetch(&mut self, start: usize) -> eltdx::Result<LegacyCapitalPage<CommandResponse>> {
        let request = CapitalChangesRequest::with_include_raw_batch(
            self.request.codes()[start..].to_vec(),
            self.request.include_raw,
        )
        .map_err(protocol_error)?;
        let response = self
            .operation
            .corporate(CommandRequest::CapitalChanges(request))?;
        let CommandResponse::CapitalChanges(page) = &response else {
            return Err(self.protocol_error("native capital collect returned noncapital data"));
        };
        let count = page.blocks.len();
        Ok(LegacyCapitalPage::Blocks { response, count })
    }

    fn matches(
        &mut self,
        response: &CommandResponse,
        start: usize,
        count: usize,
    ) -> eltdx::Result<bool> {
        let CommandResponse::CapitalChanges(page) = response else {
            return Ok(false);
        };
        let Some(expected) = self.request.codes().get(start..start.saturating_add(count)) else {
            return Ok(false);
        };
        Ok(page.blocks.iter().zip(expected).all(|(block, code)| {
            block.market_id == code.market().id() && block.code == code.number()
        }))
    }

    fn accept(&mut self, _response: &CommandResponse) -> eltdx::Result<()> {
        Ok(())
    }

    fn protocol_error(&self, message: &str) -> Error {
        Error::new(ErrorKind::Protocol, message).with_context("python_kind", "RuntimeError")
    }
}

struct FinanceSource<'operation> {
    operation: &'operation LegacyOperation,
    request: FinanceBatchRequest,
    missing: Vec<String>,
}

impl LegacyFinanceSource for FinanceSource<'_> {
    type Response = CommandResponse;
    type Error = Error;

    fn fetch(&mut self, indices: &[usize]) -> eltdx::Result<LegacyFinancePage<CommandResponse>> {
        let codes = indices
            .iter()
            .map(|&index| self.request.codes()[index].clone())
            .collect();
        let request = FinanceBatchRequest::with_include_raw(codes, self.request.include_raw())
            .map_err(protocol_error)?;
        let response = self
            .operation
            .corporate(CommandRequest::FinanceBatch(request))?;
        let CommandResponse::FinanceBatch(page) = &response else {
            return Err(self.protocol_error("native finance collect returned nonfinance data"));
        };
        let count = page.records.len();
        Ok(LegacyFinancePage::Rows { response, count })
    }

    fn classify(&self, error: &Error) -> eltdx::Result<LegacyFinanceError> {
        Ok(if error.kind() == ErrorKind::Protocol {
            LegacyFinanceError::from_message(error.message())
        } else {
            LegacyFinanceError {
                retryable: false,
                absent: false,
            }
        })
    }

    fn missing(&mut self, index: usize) -> eltdx::Result<()> {
        self.missing.push(self.request.codes()[index].full_code());
        Ok(())
    }

    fn protocol_error(&self, message: &str) -> Error {
        Error::new(ErrorKind::Protocol, message)
    }
}

fn protocol_error(error: ProtocolError) -> Error {
    Error::new(ErrorKind::InvalidArgument, error.to_string()).with_source(error)
}

fn minute_markets(value: &str) -> Vec<HqMarket> {
    let code = value.trim().to_ascii_lowercase();
    let market = if code.starts_with("sh") {
        Some(HqMarket::Shanghai)
    } else if code.starts_with("sz") {
        Some(HqMarket::Shenzhen)
    } else if code.starts_with("bj") {
        Some(HqMarket::Beijing)
    } else if code.len() == 6 && code.bytes().all(|byte| byte.is_ascii_digit()) {
        let first = code.as_bytes().first().copied();
        if code.starts_with("92") || first == Some(b'8') {
            Some(HqMarket::Beijing)
        } else if matches!(first, Some(b'6' | b'9'))
            || ["110", "113", "118"]
                .iter()
                .any(|prefix| code.starts_with(prefix))
        {
            Some(HqMarket::Shanghai)
        } else if matches!(first, Some(b'0' | b'1' | b'2' | b'3')) {
            Some(HqMarket::Shenzhen)
        } else {
            None
        }
    } else {
        None
    };
    let mut markets = market.map_or_else(
        || vec![HqMarket::Shanghai, HqMarket::Shenzhen, HqMarket::Beijing],
        |market| vec![market],
    );
    markets.sort_by_key(|market| market.code());
    markets
}

#[derive(Debug)]
enum Failure {
    Preparation(usize),
    Sdk(Error),
}

struct Batch<Input, Output, Task> {
    executor: LegacyExecutor,
    inputs: std::iter::Enumerate<std::vec::IntoIter<Result<Input, usize>>>,
    outputs: Vec<Option<Output>>,
    active: Vec<(usize, LegacyServiceTask<Output>)>,
    maximum: usize,
    task: Arc<Task>,
    token: CancellationToken,
    cancelled: bool,
    failure: Option<(usize, Failure)>,
    unconfirmed: Option<(usize, Error)>,
    ready: mpsc::Sender<()>,
    notifications: mpsc::Receiver<()>,
}

impl<Input, Output, Task> Batch<Input, Output, Task>
where
    Input: Send + 'static,
    Output: Send + 'static,
    Task: Fn(Input, CancellationToken) -> eltdx::Result<Output> + Send + Sync + 'static,
{
    fn new(
        executor: LegacyExecutor,
        inputs: Vec<Result<Input, usize>>,
        maximum: usize,
        task: Task,
    ) -> Self {
        let (ready, notifications) = mpsc::channel();
        let outputs = std::iter::repeat_with(|| None).take(inputs.len()).collect();
        Self {
            executor,
            inputs: inputs.into_iter().enumerate(),
            outputs,
            active: Vec::new(),
            maximum: maximum.max(1),
            task: Arc::new(task),
            token: CancellationToken::default(),
            cancelled: false,
            failure: None,
            unconfirmed: None,
            ready,
            notifications,
        }
    }

    fn advance(&mut self, timeout: Duration) -> bool {
        let entry = Instant::now();
        loop {
            while self.notifications.try_recv().is_ok() {}
            self.poll_active();
            while self.active.len() < self.maximum && self.failure.is_none() && !self.cancelled {
                self.poll_active();
                if self.failure.is_some() || self.cancelled {
                    break;
                }
                let Some((index, input)) = self.inputs.next() else {
                    break;
                };
                let input = match input {
                    Ok(input) => input,
                    Err(index) => {
                        self.fail(index, Failure::Preparation(index));
                        break;
                    }
                };
                let task = Arc::clone(&self.task);
                let token = self.token.clone();
                match self.executor.start_service(move || task(input, token)) {
                    Ok(mut pending) => {
                        pending.notify_when_ready(self.ready.clone());
                        self.active.push((index, pending));
                    }
                    Err(error) => self.fail(index, Failure::Sdk(error)),
                }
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
        let active = std::mem::take(&mut self.active);
        for (index, mut pending) in active {
            match pending.poll() {
                Ok(Some(Ok(output))) => self.outputs[index] = Some(output),
                Ok(Some(Err(error))) | Err(error) => self.fail(index, Failure::Sdk(error)),
                Ok(None) => self.active.push((index, pending)),
            }
        }
        if self.token.is_cancelled() {
            self.cancel();
        }
    }

    fn fail(&mut self, index: usize, failure: Failure) {
        if let Failure::Sdk(error) = &failure {
            if error.kind() == ErrorKind::CancelUnconfirmed
                && self
                    .unconfirmed
                    .as_ref()
                    .is_none_or(|(previous, _)| index < *previous)
            {
                self.unconfirmed = Some((index, error.clone()));
            }
            if matches!(
                error.kind(),
                ErrorKind::Closed | ErrorKind::Cancelled | ErrorKind::CancelUnconfirmed
            ) {
                self.token.cancel();
            }
        }
        if self
            .failure
            .as_ref()
            .is_none_or(|(previous, _)| index < *previous)
        {
            self.failure = Some((index, failure));
        }
    }

    fn cancel(&mut self) {
        self.token.cancel();
        self.cancelled = true;
        self.active
            .retain_mut(|(_, pending)| !pending.cancel_queued());
    }

    fn is_finished(&self) -> bool {
        self.active.is_empty()
            && (self.cancelled || self.failure.is_some() || self.inputs.len() == 0)
    }

    fn finish(self) -> Result<Vec<Output>, Failure> {
        if let Some((_, error)) = self.unconfirmed {
            return Err(Failure::Sdk(error));
        }
        if let Some((_, failure)) = self.failure {
            return Err(failure);
        }
        if self.cancelled {
            return Err(Failure::Sdk(Error::new(
                ErrorKind::Cancelled,
                "native batch cancelled",
            )));
        }
        self.outputs
            .into_iter()
            .map(|output| {
                output.ok_or_else(|| {
                    Failure::Sdk(Error::new(
                        ErrorKind::Internal,
                        "native batch result is missing",
                    ))
                })
            })
            .collect()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    py: Python<'_>,
    executor: LegacyExecutor,
    namespace: String,
    kind: &str,
    command: u16,
    payloads: &Bound<'_, PyList>,
    options: Options,
    pool_size: usize,
) -> PyResult<Vec<Py<PyAny>>> {
    let kind = Kind::parse(kind)?;
    if options.workers == 0 {
        return Err(PyValueError::new_err("workers must be a positive integer"));
    }
    let mut errors = Vec::with_capacity(payloads.len());
    let mut inputs = Vec::with_capacity(payloads.len());
    for (index, payload) in payloads.iter().enumerate() {
        if index % 256 == 0 {
            py.check_signals()?;
        }
        match kind.prepare(py, command, &payload) {
            Ok(input) => {
                inputs.push(Ok(input));
                errors.push(None);
            }
            Err(error) => {
                inputs.push(Err(index));
                errors.push(Some(error));
            }
        }
    }
    let maximum = options.workers.min(pool_size).min(inputs.len()).max(1);
    let bulk = options.bulk;
    let worker_executor = executor.clone();
    let mut batch = Batch::new(executor, inputs, maximum, move |input, token| {
        kind.execute(&worker_executor, &namespace, input, &options, token)
    });
    loop {
        let finished = py.detach(|| batch.advance(SIGNAL_POLL_INTERVAL));
        if let Err(signal_error) = py.check_signals() {
            py.detach(|| {
                batch.cancel();
                while !batch.advance(SIGNAL_POLL_INTERVAL) {}
            });
            if let Some((_, cleanup_error)) = batch.unconfirmed {
                let cleanup_error = error::from_sdk(py, cleanup_error);
                cleanup_error.set_cause(py, Some(signal_error));
                return Err(cleanup_error);
            }
            return Err(signal_error);
        }
        if finished {
            break;
        }
    }
    let outputs = batch.finish().map_err(|failure| match failure {
        Failure::Preparation(index) => errors[index].take().unwrap_or_else(|| {
            PyRuntimeError::new_err("native batch preparation error is missing")
        }),
        Failure::Sdk(sdk_error) => {
            if sdk_error
                .context()
                .iter()
                .any(|(key, value)| key == "python_kind" && value == "RuntimeError")
            {
                PyRuntimeError::new_err(sdk_error.message().to_owned())
            } else {
                error::from_sdk(py, sdk_error)
            }
        }
    })?;
    outputs
        .into_iter()
        .map(|output| match output {
            Output::Response(response) => response::to_python(py, response),
            Output::Bars(series) => response::legacy_bar_series_to_python(py, &series),
            Output::TradeRead(value) => response::legacy_trade_read_to_python(py, &value, bulk),
            Output::SecurityPages(pages) => {
                let pages = pages
                    .into_iter()
                    .map(|page| response::to_python(py, CommandResponse::SecurityList(page.rows)))
                    .collect::<PyResult<Vec<_>>>()?;
                Ok(PyList::new(py, pages)?.into_any().unbind())
            }
            Output::CapitalPages(pages) => {
                let pages = pages
                    .into_iter()
                    .map(|page| response::to_python(py, page))
                    .collect::<PyResult<Vec<_>>>()?;
                Ok(PyList::new(py, pages)?.into_any().unbind())
            }
            Output::Finance {
                pages,
                missing,
                recovered,
            } => {
                let pages = pages
                    .into_iter()
                    .map(|page| response::to_python(py, page))
                    .collect::<PyResult<Vec<_>>>()?;
                Ok((pages, missing, recovered)
                    .into_pyobject(py)?
                    .into_any()
                    .unbind())
            }
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    use std::thread;

    use eltdx_runtime::{Engine, EngineConfig, EngineConfigOptions};

    fn executor() -> LegacyExecutor {
        let config = EngineConfig::new(
            vec!["127.0.0.1:1".into()],
            0.1,
            EngineConfigOptions {
                pool_size: 2,
                runtime_workers: Some(1),
                server_count: 1,
                max_connections_per_host: None,
                connect_concurrency: None,
                connect_concurrency_per_host: None,
                global_raw_bytes: None,
                global_decoded_bytes: None,
                heartbeat_interval: None,
                max_pending_requests: 8,
                push_queue_size: 16,
                push_queue_bytes: 8_192,
            },
        )
        .unwrap();
        LegacyExecutor::new(
            Engine::new(config).unwrap(),
            Duration::from_millis(100),
            Duration::from_secs(1),
            Duration::from_millis(100),
        )
        .unwrap()
    }

    fn complete<Input, Output, Task>(
        mut batch: Batch<Input, Output, Task>,
    ) -> Result<Vec<Output>, Failure>
    where
        Input: Send + 'static,
        Output: Send + 'static,
        Task: Fn(Input, CancellationToken) -> eltdx::Result<Output> + Send + Sync + 'static,
    {
        let entry = Instant::now();
        while !batch.advance(SIGNAL_POLL_INTERVAL) {
            assert!(entry.elapsed() < Duration::from_secs(2));
        }
        batch.finish()
    }

    #[test]
    fn slow_first_item_keeps_rolling_and_owner_workers_are_reused() {
        let executor = executor();
        let (release, released) = mpsc::channel();
        let released = Mutex::new(released);
        let first = complete(Batch::new(
            executor.clone(),
            (0usize..12).map(Ok).collect(),
            2,
            move |index, _| {
                if index == 0 {
                    released
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(1))
                        .unwrap();
                } else if index == 2 {
                    release.send(()).unwrap();
                }
                Ok((index, thread::current().id()))
            },
        ))
        .unwrap();
        assert_eq!(
            first.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            (0..12).collect::<Vec<_>>()
        );
        let second = complete(Batch::new(
            executor.clone(),
            vec![Ok(0usize); 12],
            2,
            |_, _| Ok(thread::current().id()),
        ))
        .unwrap();
        let workers = first
            .into_iter()
            .map(|(_, worker)| worker)
            .chain(second)
            .collect::<HashSet<_>>();
        assert_eq!(workers.len(), 2);
        executor.close().unwrap();
    }

    #[test]
    fn ordinary_errors_stop_admission_wait_for_started_work_and_keep_input_order() {
        let executor = executor();
        let started = Arc::new(AtomicUsize::new(0));
        let called = Arc::clone(&started);
        let (release, released) = mpsc::channel();
        let released = Mutex::new(released);
        let result = complete(Batch::new(
            executor.clone(),
            (0usize..12).map(Ok).collect(),
            2,
            move |index, _| {
                called.fetch_add(1, Ordering::SeqCst);
                if index == 0 {
                    released
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(1))
                        .unwrap();
                } else {
                    release.send(()).unwrap();
                }
                Err::<usize, _>(Error::new(ErrorKind::Protocol, format!("item-{index}")))
            },
        ));
        let Failure::Sdk(error) = result.unwrap_err() else {
            panic!("expected SDK error")
        };
        assert_eq!(error.message(), "item-0");
        assert_eq!(started.load(Ordering::SeqCst), 2);
        executor.close().unwrap();
    }

    #[test]
    fn later_preparation_errors_preserve_an_earlier_service_error() {
        let executor = executor();
        let result = complete(Batch::new(
            executor.clone(),
            vec![Ok(0usize), Err(1), Err(2)],
            2,
            |_, _| Err::<usize, _>(Error::new(ErrorKind::Protocol, "first service")),
        ));
        let Failure::Sdk(error) = result.unwrap_err() else {
            panic!("expected SDK error")
        };
        assert_eq!(error.message(), "first service");
        executor.close().unwrap();
    }

    #[test]
    fn first_preparation_error_prevents_later_work() {
        let executor = executor();
        let started = Arc::new(AtomicUsize::new(0));
        let called = Arc::clone(&started);
        let result = complete(Batch::new(
            executor.clone(),
            vec![Err(0), Ok(1usize), Err(2)],
            2,
            move |value, _| {
                called.fetch_add(1, Ordering::SeqCst);
                Ok(value)
            },
        ));
        assert!(matches!(result, Err(Failure::Preparation(0))));
        assert_eq!(started.load(Ordering::SeqCst), 0);
        executor.close().unwrap();
    }

    #[test]
    fn cancellation_waits_for_running_services_and_stops_replenishment() {
        let executor = executor();
        let started = Arc::new(AtomicUsize::new(0));
        let retired = Arc::new(AtomicUsize::new(0));
        let called = Arc::clone(&started);
        let completed = Arc::clone(&retired);
        let mut batch = Batch::new(
            executor.clone(),
            (0usize..100).map(Ok).collect(),
            2,
            move |_, token| {
                called.fetch_add(1, Ordering::SeqCst);
                while !token.is_cancelled() {
                    thread::sleep(Duration::from_millis(1));
                }
                completed.fetch_add(1, Ordering::SeqCst);
                Err::<usize, _>(Error::new(ErrorKind::Cancelled, "cancelled service"))
            },
        );
        let entry = Instant::now();
        while started.load(Ordering::SeqCst) < 2 {
            assert!(!batch.advance(Duration::from_millis(1)));
            assert!(entry.elapsed() < Duration::from_secs(1));
        }
        batch.cancel();
        let Failure::Sdk(error) = complete(batch).unwrap_err() else {
            panic!("expected SDK error")
        };
        assert_eq!(error.kind(), ErrorKind::Cancelled);
        assert_eq!(started.load(Ordering::SeqCst), 2);
        assert_eq!(retired.load(Ordering::SeqCst), 2);
        executor.close().unwrap();
    }

    #[test]
    fn unconfirmed_retirement_takes_priority_over_an_earlier_ordinary_error() {
        let executor = executor();
        let (release, released) = mpsc::channel();
        let released = Mutex::new(released);
        let result = complete(Batch::new(
            executor.clone(),
            vec![Ok(0usize), Ok(1usize), Ok(2usize)],
            2,
            move |index, _| {
                let kind = if index == 0 {
                    released
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(1))
                        .unwrap();
                    ErrorKind::Protocol
                } else {
                    release.send(()).unwrap();
                    ErrorKind::CancelUnconfirmed
                };
                Err::<usize, _>(Error::new(kind, format!("item-{index}")))
            },
        ));
        let Failure::Sdk(error) = result.unwrap_err() else {
            panic!("expected SDK error")
        };
        assert_eq!(error.kind(), ErrorKind::CancelUnconfirmed);
        assert_eq!(error.message(), "item-1");
        executor.close().unwrap();
    }

    #[test]
    fn minute_metadata_market_uses_the_original_python_code() {
        assert_eq!(minute_markets("019001"), vec![HqMarket::Shenzhen]);
        assert_eq!(minute_markets("sh019001"), vec![HqMarket::Shanghai]);
        assert_eq!(minute_markets("bj920001"), vec![HqMarket::Beijing]);
    }

    #[test]
    fn cancellation_of_queued_items_does_not_wait_for_another_batch() {
        let executor = executor();
        let (release, released) = mpsc::channel();
        let released = Arc::new(Mutex::new(released));
        let (started, running) = mpsc::channel();
        let mut blocked = Vec::new();
        for _ in 0..2 {
            let released = Arc::clone(&released);
            let started = started.clone();
            let mut pending = executor
                .start_service(move || {
                    started.send(()).unwrap();
                    released
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(1))
                        .unwrap();
                    Ok(())
                })
                .unwrap();
            assert!(pending.poll().unwrap().is_none());
            running.recv_timeout(Duration::from_secs(1)).unwrap();
            blocked.push(pending);
        }
        let called = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&called);
        let mut batch = Batch::new(
            executor.clone(),
            (0usize..32).map(Ok).collect(),
            2,
            move |value, _| {
                observed.fetch_add(1, Ordering::SeqCst);
                Ok(value)
            },
        );
        assert!(!batch.advance(Duration::from_millis(1)));
        batch.cancel();
        let result = complete(batch);
        let uncalled = called.load(Ordering::SeqCst);
        for _ in 0..2 {
            release.send(()).unwrap();
        }
        for mut pending in blocked {
            pending
                .wait_timeout(Duration::from_secs(1))
                .unwrap()
                .unwrap()
                .unwrap();
        }
        assert!(matches!(result, Err(Failure::Sdk(error)) if error.kind() == ErrorKind::Cancelled));
        assert_eq!(uncalled, 0);
        assert_eq!(called.load(Ordering::SeqCst), 0);
        executor.close().unwrap();
    }
}
