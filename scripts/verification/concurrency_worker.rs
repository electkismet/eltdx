use std::error::Error;
use std::time::{Duration, Instant};

use eltdx::f10::{EntryName, F10Client, JsonValue, ParamsQuery};
use eltdx::types::TradeQuery;
use eltdx::{BatchItemState, OperationOptions, SecurityId, TdxClient};
use serde_json::json;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = std::env::args().collect();
    let mode = arguments.get(1).ok_or("missing mode")?;
    let host = arguments.get(2).ok_or("missing host")?;
    let pool: usize = arguments.get(3).ok_or("missing pool")?.parse()?;
    let size: usize = arguments.get(4).ok_or("missing size")?.parse()?;
    let count: usize = arguments.get(5).ok_or("missing count")?.parse()?;
    let options = OperationOptions::default().with_timeout(Duration::from_secs(8));
    let startup = Instant::now();
    if mode == "http" || mode == "http-live" {
        let client = F10Client::builder()
            .with_base_url(host)
            .with_timeout(Duration::from_secs(2))
            .build()?;
        let query = if mode == "http-live" {
            ParamsQuery::new(
                EntryName::new("CWServ.tdxf10_gg_comreq")?,
                vec![
                    JsonValue::String("gpquery".into()),
                    JsonValue::String("600000".into()),
                ],
            )
        } else {
            ParamsQuery::new(
                EntryName::new("CWServ.benchmark")?,
                vec![JsonValue::String("value".into())],
            )
        };
        if !client.params(&query, &options)?.ok() {
            return Err("warmup failed".into());
        }
        let startup_s = startup.elapsed().as_secs_f64();
        let measured = Instant::now();
        let mut data_rows = 0;
        for _request in 0..size {
            let response = client.params(&query, &options)?;
            if !response.ok() {
                return Err("HTTP response failed".into());
            }
            let current_rows: usize = response
                .result_sets()
                .iter()
                .map(|table| table.rows().len())
                .sum();
            if mode == "http-live" && current_rows == 0 {
                return Err("empty live HTTP response".into());
            }
            data_rows += current_rows;
        }
        let elapsed_s = measured.elapsed().as_secs_f64();
        client.close()?;
        println!(
            "{}",
            json!({"startup_s": startup_s, "elapsed_s": elapsed_s, "rows": size, "data_rows": data_rows})
        );
    } else {
        let codes: Vec<String> = if mode == "live" {
            [
                "sh600000", "sh600004", "sh600009", "sh600010", "sh600011", "sh600015", "sh600016",
                "sh600018", "sz000001", "sz000002", "sz000063", "sz000100", "sz000333", "sz000338",
                "sz000651", "sz000858",
            ]
            .iter()
            .take(size)
            .map(|code| (*code).to_owned())
            .collect()
        } else {
            (0..size)
                .map(|index| format!("sh{}", 600001 + index))
                .collect()
        };
        let securities: Vec<SecurityId> = codes
            .iter()
            .map(|code| code.parse())
            .collect::<Result<_, _>>()?;
        let client = TdxClient::builder()
            .endpoints(vec![host.parse()?])
            .pool_size(pool)
            .max_connections(pool)
            .request_timeout(Duration::from_secs(2))
            .heartbeat_interval(None)
            .build()?;
        client.connect(&options)?;
        let query = TradeQuery::new().with_count(count)?;
        client.trades().page_many(&securities, &query, &options)?;
        let startup_s = startup.elapsed().as_secs_f64();
        let measured = Instant::now();
        let result = client.trades().page_many(&securities, &query, &options)?;
        let elapsed_s = measured.elapsed().as_secs_f64();
        if result.len() != size {
            return Err("incorrect result count".into());
        }
        let mut rows = 0;
        for (item, expected) in result.items().iter().zip(&securities) {
            if item.security() != expected {
                return Err("incorrect result order".into());
            }
            match item.state() {
                BatchItemState::Present(page) => {
                    let length = page.ticks().items().len();
                    if length == 0 || length > count || (mode != "live" && length != count) {
                        return Err("incorrect trade row count".into());
                    }
                    rows += length;
                }
                _ => return Err("missing result".into()),
            }
        }
        client.close()?;
        println!(
            "{}",
            json!({"startup_s": startup_s, "elapsed_s": elapsed_s, "rows": rows})
        );
    }
    Ok(())
}
