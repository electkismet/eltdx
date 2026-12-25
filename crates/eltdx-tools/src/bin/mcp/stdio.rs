use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::Instant;

use eltdx::CancellationToken;
use serde_json::Value;

use super::rpc_error;

pub(super) struct RequestContext {
    pub(super) entered: Instant,
    pub(super) cancellation: CancellationToken,
}

impl Default for RequestContext {
    fn default() -> Self {
        Self {
            entered: Instant::now(),
            cancellation: CancellationToken::default(),
        }
    }
}

struct Completion<'scope> {
    active: &'scope Mutex<HashMap<String, CancellationToken>>,
    key: String,
}

impl Drop for Completion<'_> {
    fn drop(&mut self) {
        self.active
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&self.key);
    }
}

struct Job<'scope> {
    request: Value,
    context: RequestContext,
    _completion: Completion<'scope>,
}

fn write_response(output: &Mutex<impl Write>, response: &Value) -> io::Result<()> {
    let mut output = output
        .lock()
        .map_err(|error| io::Error::other(format!("MCP output unavailable: {error}")))?;
    serde_json::to_writer(&mut *output, response)?;
    writeln!(output)?;
    output.flush()
}

pub(super) fn run<Reader, Writer, Handler>(
    input: Reader,
    output: Writer,
    maximum: usize,
    handler: Handler,
) -> io::Result<()>
where
    Reader: BufRead,
    Writer: Write + Send,
    Handler: Fn(&Value, &RequestContext) -> Option<Value> + Sync,
{
    let output = Mutex::new(output);
    let active = Mutex::new(HashMap::<String, CancellationToken>::new());
    let (submitter, receiver) = mpsc::sync_channel::<Job>(maximum);
    let receiver = Mutex::new(receiver);
    thread::scope(|scope| {
        let workers = (0..maximum)
            .map(|_| {
                scope.spawn(|| -> io::Result<()> {
                    loop {
                        let job = receiver
                            .lock()
                            .map_err(|error| io::Error::other(format!("{error}")))?
                            .recv();
                        let Ok(job) = job else {
                            return Ok(());
                        };
                        let response =
                            catch_unwind(AssertUnwindSafe(|| handler(&job.request, &job.context)))
                                .unwrap_or_else(|_| {
                                    Some(rpc_error(
                                        job.request["id"].clone(),
                                        -32603,
                                        "Tool worker panicked",
                                    ))
                                });
                        if let Some(response) = response {
                            write_response(&output, &response)?;
                        }
                    }
                })
            })
            .collect::<Vec<_>>();
        let read_result = (|| -> io::Result<()> {
            for line in input.lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                let request = match serde_json::from_str::<Value>(&line) {
                    Ok(request) => request,
                    Err(_) => {
                        write_response(&output, &rpc_error(Value::Null, -32700, "Parse error"))?;
                        continue;
                    }
                };
                let context = RequestContext::default();
                if request["jsonrpc"] == "2.0"
                    && request["method"] == "notifications/cancelled"
                    && request.get("id").is_none()
                {
                    let key = request["params"]["requestId"].to_string();
                    if let Some(token) = active
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .get(&key)
                    {
                        token.cancel();
                    }
                    continue;
                }
                let id = request.get("id");
                let dispatch = request["jsonrpc"] == "2.0"
                    && request["method"] == "tools/call"
                    && id.is_some_and(|id| id.is_string() || id.is_number())
                    && request["params"]["name"] != "eltdx_docs_index";
                if dispatch {
                    let key = request["id"].to_string();
                    let mut requests = active.lock().unwrap_or_else(|poison| poison.into_inner());
                    let error = if requests.contains_key(&key) {
                        Some(rpc_error(
                            request["id"].clone(),
                            -32600,
                            "Request id is already active",
                        ))
                    } else if requests.len() >= maximum {
                        Some(rpc_error(
                            request["id"].clone(),
                            -32000,
                            "Maximum concurrent requests reached",
                        ))
                    } else {
                        requests.insert(key.clone(), context.cancellation.clone());
                        None
                    };
                    drop(requests);
                    if let Some(error) = error {
                        write_response(&output, &error)?;
                        continue;
                    }
                    submitter
                        .send(Job {
                            request,
                            context,
                            _completion: Completion {
                                active: &active,
                                key,
                            },
                        })
                        .map_err(|_| io::Error::other("MCP workers stopped"))?;
                } else if let Some(response) = handler(&request, &context) {
                    write_response(&output, &response)?;
                }
            }
            Ok(())
        })();
        drop(submitter);
        if read_result.is_err() {
            for token in active
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .values()
            {
                token.cancel();
            }
        }
        let mut failure = None;
        for worker in workers {
            let result = worker
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("MCP worker panicked")));
            if let Err(error) = result {
                failure.get_or_insert(error);
            }
        }
        read_result?;
        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn saturation_preserves_control_and_cancellation() -> io::Result<()> {
        let input = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "slow"}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "slow"}}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "slow"}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}),
            json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}),
        ]
        .map(|request| format!("{request}\n"))
        .concat();
        let calls = AtomicUsize::new(0);
        let mut output = Vec::new();
        run(input.as_bytes(), &mut output, 1, |request, context| {
            if request["method"] == "tools/call" {
                calls.fetch_add(1, Ordering::SeqCst);
                let deadline = Instant::now() + Duration::from_secs(2);
                while !context.cancellation.is_cancelled() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(1));
                }
                return Some(
                    json!({"id": request["id"], "cancelled": context.cancellation.is_cancelled()}),
                );
            }
            Some(json!({"id": request["id"], "result": {}}))
        })?;
        let responses = output
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice::<Value>)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(responses
            .iter()
            .any(|response| response["id"] == 2 && response["error"]["code"] == -32000));
        assert!(responses
            .iter()
            .any(|response| response["id"] == 1 && response["error"]["code"] == -32600));
        assert!(responses
            .iter()
            .any(|response| response["id"] == 3 && response["result"] == json!({})));
        assert_eq!(
            responses.last().map(|response| &response["cancelled"]),
            Some(&json!(true))
        );
        Ok(())
    }

    #[test]
    fn tool_workers_overlap_and_eof_waits_for_completion() -> io::Result<()> {
        let input = [1, 2]
            .map(|id| {
                format!(
                    "{}\n",
                    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call"})
                )
            })
            .concat();
        let entered = AtomicUsize::new(0);
        let mut output = Vec::new();
        run(input.as_bytes(), &mut output, 2, |request, context| {
            entered.fetch_add(1, Ordering::SeqCst);
            let deadline = context.entered + Duration::from_secs(2);
            while entered.load(Ordering::SeqCst) < 2 && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(1));
            }
            Some(json!({"id": request["id"], "overlap": entered.load(Ordering::SeqCst) == 2}))
        })?;
        let responses = output
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice::<Value>)
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(responses.len(), 2);
        assert!(responses.iter().all(|response| response["overlap"] == true));
        Ok(())
    }
}
