---
hide:
  - navigation
---

[← 返回接口目录](../index.md){ .interface-detail-back }

# MAC 单日分时

获取某交易日的分时曲线及日内汇总。

| 客户端 | 端口 | 协议 / 实现 | 返回类型 |
| --- | --- | --- | --- |
| MacClient | 7709 | 0x122D | `MacTickChart` |

## 调用签名

```text
MacClient.get_tick_chart(market: int, code: str, date: int | None=None) -> MacTickChart
MacClient.get_stock_minute_time(market: int, code: str, date: int | None=None) -> MacTickChart
```

## 参数

| 参数 | 类型 | 默认值 | 含义 |
| --- | --- | --- | --- |
| `market` | `int` | 必填 | MAC 市场编号；A 股常用 0=深、1=沪。板块等品种请沿用枚举/列表返回的市场号，不与 ExMarket 混用。 |
| `code` | `str` | 必填 | 服务器证券/合约/指标代码；保留前导零，大小写遵循标的列表。A 股传六位裸代码。 |
| `date` | `int \| None` | `None` | YYYYMMDD 整数；默认 None 时请求最新/当前交易日数据。按服务器实际留存范围返回。 |

## 使用示例

示例代码用于展示调用方式。

```python
from eltdx.mac import MacClient

with MacClient() as client:
    result = client.get_tick_chart(0, "000001", date=20261029)
    print(result)
```

## 分页、单位与限制

get_stock_minute_time 是完全相同的别名，date 仍为 YYYYMMDD 整数。单次请求，无自动历史日循环。charts 是分时采样点，不是成交明细；曲线成交量不能直接解释为交易所逐笔成交量。日内时间没有日期和时区，调用方保留查询日期。

分时点的 `MacTick.vol` 保留服务端 32 位无符号整数原值。联网交叉核对中，普通股票样本按手计。上证指数、深证成指、沪深 300 的分时值对应金额除以 100，无法据此得到真实分钟成交量。外层 `MacTickChart.vol` 为服务端汇总原值，查询历史日期时也需单独核对口径。

### 历史汇总值

普通股票的整日汇总可能包含 15:00 后的固定价格成交，分时曲线只覆盖常规交易时段。平安银行两个历史日期样本的差额分别为 1093 手和 508 手，均与历史成交明细中 `status_raw=5` 的盘后成交量完全一致。

上述三个指数的历史单日分时样本中，外层 `vol` 等于分时金额原值之和的低 32 位，大于 `2**32-1` 时会回绕。这一数值已经出现在服务端原始回包中。查询指定日期的整日成交量使用日 K 线的 `vol`，指数分时点的 `vol` 按本页金额口径解释。

## 返回字段

### MacTickChart

| 字段 | Python 类型 | 含义与口径 |
| --- | --- | --- |
| `market` | `int` | 市场编号，按当前协议的市场表解释。 |
| `code` | `str` | 证券/合约代码字符串，保留前导零。 |
| `name` | `str` | 名称文本；GoodsItem 的特殊语义见该模型。 |
| `pre_close` | `float` | 前收/前参考值；基金及宏观指标按各自业务口径。 |
| `open` | `float` | 开盘/周期起值。 |
| `high` | `float` | 区间最高值。 |
| `low` | `float` | 区间最低值。 |
| `close` | `float` | 最新/周期结束值；宏观为报告值、基金可能为净值。 |
| `vol` | `int` | 服务端数量原值；不同市场和品种的数量单位需单独核对。 |
| `amount` | `float` | 服务端金额字段；EX K 线的特殊映射见对应页面。 |
| `turnover` | `float` | 服务端换手字段，保留原值。 |
| `avg` | `float` | 服务端平均价。 |
| `charts` | `list[MacTick]` | 曲线列表；单日为 MacTick，多日为 MacMultiTickDay。 |

### MacTick

| 字段 | Python 类型 | 含义与口径 |
| --- | --- | --- |
| `time` | `time` | 当日时间，无日期与时区；MacSymbolInfo 为完整 datetime。 |
| `price` | `float` | 当前解析得到的价格；EX 成交 price 是整数原值，MAC price 是浮点值。 |
| `avg` | `float` | 服务端平均价。 |
| `vol` | `int` | 服务端数量原值；不同市场和品种的数量单位需单独核对。 |
| `momentum` | `float` | 服务端涨跌/动量字段，未作统一百分比换算。 |


## 来源与相关文档

签名与行为依据当前仓库 `src/eltdx/mac/client.py` 及对应命令解析器；本页未标注实测的市场覆盖不作线上成功承诺。

- [完整接口索引](README.md)
- [枚举与字段位图](枚举与字段位图.md)
- [返回模型](返回模型.md)
- [主机能力与通道概览](../EXTENDED_MARKET.md)
