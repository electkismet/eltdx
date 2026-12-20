//! Bounded MAC-EX batches on the existing extension session and bar decoder.
use super::ex_query::BarsQuery;
use super::{Bar, MacExClient};
use crate::{Error, ErrorKind, OperationOptions, Result, TimeoutPhase};
use std::num::NonZeroUsize;

impl MacExClient {
    /// Fetch bars concurrently using at most max_workers independent connections.
    /// Connections rotate the configured endpoint order and are reused within a
    /// batch. Results retain input order and duplicate occurrences. Each query
    /// returns its own error while other queries continue. Collect the inner
    /// results to obtain strict all-or-error behavior.
    ///
    /// All queries share one operation deadline, cancellation token, byte and
    /// retry allowance. Owner close cancels every batch connection. Global
    /// timeout, cancellation or cleanup failure returns an outer error.
    pub fn bars_batch(
        &self,
        queries: &[BarsQuery],
        max_workers: NonZeroUsize,
        options: &OperationOptions,
    ) -> Result<Vec<Result<Vec<Bar>>>> {
        let context =
            self.inner
                .context(std::time::Instant::now(), "mac-ex.bars_batch", options)?;
        if queries.is_empty() {
            context.finish()?;
            return Ok(Vec::new());
        }
        let workers = max_workers.get().min(queries.len());
        let mut results = std::thread::scope(|scope| {
            let mut tasks = Vec::with_capacity(workers);
            for worker in 0..workers {
                let context = &context;
                let task = std::thread::Builder::new()
                    .name("eltdx-macex-batch".into())
                    .spawn_scoped(scope, move || {
                        let connection = self.inner.batch_connection(worker)?;
                        let mut rows = Vec::new();
                        for index in (worker..queries.len()).step_by(workers) {
                            let result = super::services::bars(
                                &connection.0,
                                context,
                                queries[index].common(),
                                self.config().xdxr_provider.clone(),
                            )
                            .map(|collection| collection.rows);
                            rows.push((index, result));
                        }
                        Ok::<_, Error>(rows)
                    })
                    .map_err(|error| {
                        Error::new(ErrorKind::Internal, "cannot start MAC-EX batch worker")
                            .with_source(error)
                    });
                tasks.push(task);
            }
            // Join every successfully started thread before returning any error.
            let joined = tasks
                .into_iter()
                .map(|task| {
                    task.and_then(|task| {
                        task.join().map_err(|_| {
                            Error::new(ErrorKind::Internal, "MAC-EX batch worker panicked")
                        })?
                    })
                })
                .collect::<Vec<_>>();
            let mut rows = Vec::with_capacity(queries.len());
            for result in joined {
                rows.extend(result?);
            }
            Ok::<_, Error>(rows)
        })?;
        if let Some(error) = results.iter().find_map(|(_, result)| {
            result.as_ref().err().filter(|error| {
                matches!(
                    error.kind(),
                    ErrorKind::CancelUnconfirmed | ErrorKind::CloseTimeout
                )
            })
        }) {
            return Err(error.clone());
        }
        context.check_boundary(TimeoutPhase::Aggregate)?;
        results.sort_unstable_by_key(|(index, _)| *index);
        context.finish()?;
        Ok(results.into_iter().map(|(_, result)| result).collect())
    }
}
