---
hide:
  - navigation
---

[← 返回 Rust 接口目录](../index.md?lang=rust){ .interface-detail-back }

# 每日涨跌停价

## 作用

按不复权日线、当日权息、上市日期和对应交易日的市场规则计算涨跌停价格。

## 示例

在 `Cargo.toml` 中添加 `eltdx = "=3.4.0-beta.10"`。

```rust
use eltdx::{OperationOptions, Result, TdxClient};
use eltdx::types::{DailyLimitsQuery, SecuritySelection, TradingDate};
use std::time::Duration;

fn main() -> Result<()> {
    let query = DailyLimitsQuery::new(TradingDate::new(2026, 11, 27)?)
        .with_selection(SecuritySelection::Explicit(vec!["sh600000".parse()?]))?;
    let client = TdxClient::builder().build()?;
    let options = OperationOptions::default().with_timeout(Duration::from_secs(60));
    let result = client.helpers().daily_price_limits(&query, &options);
    let closed = client.close();
    for row in result?.rows().iter().take(5) {
        println!("{} 涨停 {:?} 跌停 {:?}", row.id(), row.upper(), row.lower());
    }
    closed
}
```

## 参数

创建查询时填写交易日期，示例日期应替换为需要查询的交易日。默认全部 A 股，可用 `with_selection` 指定证券。

`options` 控制本次操作，示例使用默认值。查询对象的 `with_...` 方法返回错误时，使用 `?` 将错误交给调用方处理。

## 返回

每行可用 `upper()`、`lower()` 查看涨停价和跌停价，用 `status()`、`rule()` 查看计算状态和规则。价格可能缺失。请求失败时通过 `Result` 返回错误。



价格缺失时可结合 `status()`、`reference()` 和 `reference_date()` 判断参考价及计算状态。

`name()` 返回证券目录中的当前名称。`reference_source()` 标明参考价来源，`kline_unadjusted` 表示取自未复权日线，`kline_unadjusted+capital_changes` 表示又应用了当日除权调整。

## 价格规则

测试分支已接入带生效日期的 A 股规则。沪深主板通常为 10%，创业板和科创板为 20%，北交所为 30%。主板风险警示股票从 2026 年 7 月 6 日起采用 10%。更早日期的主板以及 2020 年 8 月 24 日以前的创业板需要当天的证券名称，才能区分风险警示状态。[上交所交易规则修订通知](https://www.sse.com.cn/lawandrules/sselawsrules2025/stocks/exchange/c/c_20260424_10816482.shtml) · [深交所交易规则修订通知](https://www.szse.cn/lawrules/rule/trade/current/t20260424_620190.html)

注册制沪深新股上市前 5 个交易日、北交所新股上市首日返回 `NoPriceLimit`。本接口读取财务数据中的上市日期，并用交易日历计算上市天数。上市日期缺失或超出日历覆盖时，按普通已上市股票计算，并把这一假设记录到诊断信息中。[北交所交易规则](https://www.bse.cn/jygl_list/200010919.html)

价格以 0.01 元为最小单位四舍五入，涨跌幅金额至少为一个价格单位。除权参考价保留小数精度后参与计算。原始 `f32` 参考价先恢复其最短十进制表示，避免 `10.15` 的浮点尾差把 10% 涨停价算成 `11.16`，正确结果为 `11.17`。[深交所交易规则第 3.3.19、4.4.3 条](https://docs.static.szse.cn/www/lawrules/rule/trade/current/W020260424690713155663.pdf)

`Normal` 表示已算出上下限，`MissingReference` 表示缺少可用前收盘价，`UnknownRule` 表示现有信息不足以选择规则。未覆盖的证券代码、可识别的退市整理证券、旧制度下的新股首日和缺少当日风险警示状态的历史查询会保留 `UnknownRule`。

证券目录提供当前名称。历史查询不会用当前名称推定过去的风险警示状态。已知历史名称和上市交易天数时，可直接调用 `eltdx::price_limits::evaluate_with_context`，传入证券、日期、参考价、当日名称和上市交易天数。上市首日填写 `Some(1)`。

[查看方法和返回类型](https://electkismet.github.io/eltdx/rust-api/3.4.0-beta.10/eltdx/helpers/struct.HelperService.html#method.daily_price_limits)
