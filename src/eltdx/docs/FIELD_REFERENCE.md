# 字段手册

EX / MAC / MAC-EX 的完整返回字段另见 [扩展返回模型](extended/返回模型.md) 和 [字段位图与枚举](extended/枚举与字段位图.md)。这里的标准 7709 单位约定不直接套用到扩展市场。

这份文档解释常用返回模型的字段含义。按调用方法查参数和返回字段时看 [METHOD_REFERENCE.md](METHOD_REFERENCE.md)。底层协议字段和命令号见 [COMMANDS_7709.md](COMMANDS_7709.md)，历史字段对照见 [FIELD_MIGRATION.md](FIELD_MIGRATION.md)。

## 通用约定

| 约定            | 说明                                   |
| ------------- | ------------------------------------ |
| `exchange`    | 市场前缀，常见为 `sh` / `sz` / `bj`          |
| `code`        | 六位代码，例如 `000001`                     |
| `full_code`   | 完整代码，等于 `exchange + code`            |
| `*_raw`       | 协议原始值或原始片段，保留给排查使用                   |
| `record_hex`  | 单条记录原始十六进制                           |
| `raw_payload` | 当前响应 payload 原始 bytes                |
| `*_milli`     | 毫厘价格，通常 `price = price_milli / 1000` |

## 行情时间 {#quote-time}

`QuoteSnapshot`、`LegacyQuote`、`CategoryQuoteRecord` 和 `QuoteRefreshRecord` 提供以下用法。

```python
from datetime import date

print(quote.quote_time)                         # datetime.time，例如 15:32:54.786000
print(quote.quote_datetime(date(2026, 12, 10)))  # 使用该条行情对应的日期
```

`quote_time` 返回 `datetime.time | None`。`quote_datetime(trading_date)` 返回无时区的 `datetime | None`，日期由调用方提供。日期应与行情对应，休市后返回的快照可能属于之前的交易日。原始值无效时这两个结果为 `None`，原始字段继续保留。`to_jsonable()` 和 `to_json()` 输出中同时包含 ISO 格式的 `quote_time`。

这里的日期参数只用于上述四类行情记录。它们目前已解析的时间字段只提供日内时刻。其他接口可以自带完整日期时间，例如 [MAC 个股特征快照](extended/mac-get_symbol_info.md) 的 `time`，由服务器返回的日期和时刻组合得到。握手的 `server_datetime` 表示服务器时间，不能直接视为每只证券的最后行情日期。

`quote_time` 自 Python 正式版 `3.3.9`、测试版 `3.4.0b8` 起可用。从 Python 正式版 `3.3.10`、测试版 `3.4.0b9` 起，直接打印整条行情或行情列表时，`quote_time` 会紧跟原始时间显示，例如 `time_raw=15329131, quote_time='15:32:54.786000'`。单独读取 `quote.quote_time` 返回 `datetime.time`，JSON 输出也包含可读时间。

快照、旧版行情和分类行情的时间通常按 `HHMMmmmm` 解码，末四位表示万分之一分钟。例如 `15329131` 对应 `15:32:54.786000`。分钟位达到 60 时，按兼容编码将小时后的六位作为百万分之一小时处理。刷新和订阅的 `update_time_raw` 使用 `HHMMSS`，例如 `153254` 对应 `15:32:54`。

| 接口范围 | 已提供的日期时间表示 |
| --- | --- |
| 批量快照、完整五档及使用快照的排行/板块辅助接口 | `QuoteSnapshot.quote_time`，原始值为 `time_raw` |
| 旧版批量行情、分类行情 | `quote_time`，原始值为 `server_time_raw` |
| 五档刷新、行情订阅 | `QuoteRefreshRecord.quote_time`，原始值为 `update_time_raw` |
| K 线、退市 K 线、本地 K 线文件 | `time` 或离线模型的年/月/日/时/分分量 |
| 分时、逐笔、竞价 | `time`、`trade_datetime`、`time_label` 或 `time_seconds`，随接口保留其时间精度 |
| 除权、财务、历史资金流、握手和心跳 | 已解析的日期或日期时间，并保留对应原始值 |
| EX K 线、分时和逐笔 | Python 提供年/月/日或时/分/秒分量，Rust 返回 `EventTime` |
| MAC K 线、分时、逐笔和带时间的快照 | Python 返回 `datetime`/`time`，Rust 公共服务返回 `EventTime` |
| 本地股本变迁、历史专业财报 | `record.date` 返回已解析日期，原始整数继续保留 |
| F10、统计资源及日期文本 | 按各接口字段保留日期文本，原始响应与保留字段继续用于排查 |

## SecurityCode

代码表单条记录。

| 字段                     | 含义                                |
| ---------------------- | --------------------------------- |
| `exchange`             | 市场                                |
| `market_id`            | 市场编号，`0=sz`、`1=sh`、`2=bj`         |
| `code`                 | 六位代码                              |
| `name`                 | 名称                                |
| `multiple`             | 协议价格换算相关倍数                        |
| `decimal`              | 小数位                               |
| `previous_close_price` | 昨收参考价                             |
| `volume_ratio_base`    | 量比相关基础值                           |
| `category`             | 派生品种分类，例如 `a_share`、`index`、`etf` |
| `category_reason`      | 分类命中规则说明                          |
| `board`                | 派生板块，例如主板、创业板、科创板、北交所             |
| `board_reason`         | 板块命中规则说明                          |
| `full_code`            | 完整代码属性                            |

## QuoteSnapshot

批量快照返回单条行情。

| 字段                 | 含义          |
| ------------------ | ----------- |
| `last_price`       | 最新价         |
| `pre_close_price`  | 昨收价         |
| `open_price`       | 今开          |
| `time_raw` | 行情时间原始值 |
| `quote_time` | 已解析的行情时刻，只读属性，类型为 `datetime.time`，例如 `15:32:54.786000`，无效原始值返回 `None` |
| `quote_datetime(trading_date)` | 方法，传入行情所属日期后返回 `datetime` 或 `None` |
| `high_price`       | 最高          |
| `low_price`        | 最低          |
| `total_hand`       | 总成交量，单位手    |
| `current_hand`     | 现手          |
| `amount`           | 成交额         |
| `inside_dish`      | 内盘          |
| `outer_disc`       | 外盘          |
| `open_amount_yuan` | 开盘金额，单位元    |
| `buy_levels`       | 买盘档位；`client.helpers.full_quotes()` 返回五档，`get_snapshots()` 返回买一 |
| `sell_levels`      | 卖盘档位；`client.helpers.full_quotes()` 返回五档，`get_snapshots()` 返回卖一 |
| `change`           | 涨跌额，派生字段    |
| `change_pct`       | 涨跌幅百分比，派生字段 |
| `sum_buy_vol`      | 返回的买盘档位挂单量合计，派生字段 |
| `sum_sell_vol`     | 返回的卖盘档位挂单量合计，派生字段 |

## LegacyQuote

`0x053e` 旧版批量行情返回记录。

| 字段 | 含义 |
| --- | --- |
| `last_price` / `pre_close_price` | 最新价 / 昨收价 |
| `open_price` / `high_price` / `low_price` | 今开 / 最高 / 最低 |
| `server_time_raw` | 行情时间原始值 |
| `quote_time` | 已解析的行情时刻，只读属性，类型为 `datetime.time`，例如 `15:32:54.786000`，无效原始值返回 `None` |
| `quote_datetime(trading_date)` | 方法，传入行情所属日期后返回 `datetime` 或 `None` |
| `total_hand` / `current_hand` | 总成交量 / 现手 |
| `amount` / `amount_raw` | 成交额解析值 / 原始值 |
| `inside_dish` / `outer_disc` | 内盘 / 外盘 |
| `buy_levels` / `sell_levels` | 五档买盘 / 五档卖盘 |
| `trading_status_raw` / `trading_status_hex` | 交易状态原始值 / 十六进制文本 |
| `tail_metrics_raw` | 四个尾部指标原始值 |
| `rise_speed_raw` / `active2` | 可选旧版尾部字段 |
| `record_hex` | 单条记录原始十六进制 |

## CategoryQuoteRecord

分类行情列表记录，对应按板块/类别排序拉取。

| 字段                                        | 含义                    |
| ----------------------------------------- | --------------------- |
| `last_price` / `pre_close_price`          | 最新价 / 昨收              |
| `open_price` / `high_price` / `low_price` | 开高低                   |
| `server_time_raw` | 行情时间原始值 |
| `quote_time` | 已解析的行情时刻，只读属性，类型为 `datetime.time`，例如 `15:32:54.786000`，无效原始值返回 `None` |
| `quote_datetime(trading_date)` | 方法，传入行情所属日期后返回 `datetime` 或 `None` |
| `total_hand` / `current_hand`             | 总量 / 现量               |
| `amount`                                  | 成交额                   |
| `inside_dish` / `outer_disc`              | 内外盘                   |
| `bid1` / `ask1`                           | 买一 / 卖一价格             |
| `bid_vol1` / `ask_vol1`                   | 买一 / 卖一量              |
| `rise_speed`                              | 涨速                    |
| `short_turnover`                          | 短周期换手口径字段             |
| `min2_amount`                             | 近 2 分钟金额口径字段          |
| `opening_rush`                            | 开盘冲击口径字段              |
| `vol_rise_speed`                          | 量增速                   |
| `depth`                                   | 深度字段                  |
| `locked_amount`                           | 买一价格 * 买一量 * 100，派生字段 |
| `record_hex`                              | 单条记录原始十六进制            |

## QuoteRefreshRecord

刷新与订阅返回单条行情，完整字段见[行情订阅接口](methods/7709-增量刷新推送队列.md)。

| 字段或方法 | 含义 |
| --- | --- |
| `update_time_raw` | 服务端更新时间原始值，使用 `HHMMSS` 编码，也是续期游标 |
| `quote_time` | 已解析的更新时间，只读属性，类型为 `datetime.time`，例如 `15:32:54`，精度为秒，无效原始值返回 `None` |
| `quote_datetime(trading_date)` | 方法，传入行情所属日期后返回 `datetime` 或 `None` |

## KlineSeries / KlineBar

K 线响应和单根 K 线。

`client.delisted_bars.get()` 返回日线、不复权数据；代码为字符串时返回 `KlineSeries`，为列表或元组时返回 `{标准代码: KlineSeries}`。每个结果的 `volume_raw` / `volume_wire_value` 的单位为股，`volume_lots` 的单位为手，`volume_lots = volume_wire_value / 100`；`time` 以上海时区当天 `00:00` 表示交易日期。详见[退市 K 线接口](methods/7709-退市K线日线接口.md)。

| 字段                                | 含义                        |
| --------------------------------- | ------------------------- |
| `period_name`                     | 周期，例如 `day`、`1m`          |
| `adjust_mode`                     | 复权模式，`none`、`qfq`、`hfq`、`fixed_qfq`、`fixed_hfq`；定点模式需要配合 `anchor_date` |
| `anchor_date`                     | 定点复权日期                    |
| `bars`                            | K 线列表                     |
| `time`                            | K 线时间                     |
| `open` / `high` / `low` / `close` | 开高低收                      |
| `last_close_price_milli`          | 上一根收盘毫厘价                  |
| `volume_lots`                     | 成交量，单位手                   |
| `amount`                          | 成交额                       |
| `up_count` / `down_count`         | 上涨/下跌家数，指数类样本可能有          |
| `raw_payload`                     | 响应 payload                |
| `record_hex`                      | 单条 K 线记录原文                |

普通股票 K 线的 `volume_wire_value` 为股，`volume_lots = volume_wire_value / 100`；已验证的沪市 `110/113/118`、深市 `123/127/128` 可转债原生数量为手，`volume_lots = volume_wire_value`，一手对应 10 张。`volume_raw` 仍是原始压缩字段，不是可直接使用的数量。其他债券品种的单位不能由这些前缀推断。

自动分页聚合的 `KlineSeries.raw_payload` 为空；一页响应不能代表多页合并结果。需要逐页原文时使用手动分页和 `include_raw=True`；逐条 `record_hex` 不变。

## FileContentChunk

`0x06b9` 服务器文件读取结果。

| 字段 | 含义 |
| --- | --- |
| `path` | 服务器文件路径 |
| `offset` | 本次读取偏移 |
| `request_size` | 请求字节数 |
| `chunk_len` | 实际返回字节数 |
| `content` | 文件块原始 bytes |
| `raw_payload` | 原始响应 payload |
| `is_last` | 返回长度小于请求长度时为 `True` |

## MinuteSeries / MinutePoint

分时响应和单点。

| 字段             | 含义           |
| -------------- | ------------ |
| `trading_date` | 交易日          |
| `points`       | 分时点          |
| `prev_close`   | 昨收           |
| `open_price`   | 今开           |
| `index`        | 分时序号         |
| `time_label`   | 时间文本         |
| `price`        | 当日分时价格       |
| `avg_price`    | 均价           |
| `volume`       | 分钟成交量，单位手    |
| `volume_sum`   | 分时成交量合计，派生字段 |

## TradePage / TradeTick

可选批量入口 `history_batch()` / `all_history_batch()` 返回 `TradeBatch`。
`column(name)` 使用与 `TradeTick` 相同的 19 个存储字段名和值类型；不包含 `is_actual_trade` 等计算属性。
`select(indices)` 筛选后仍返回批量字段，`tick(index)` 或 `to_page()` 才生成原有对象。
元数据包含 `exchange`、`market_id`、`code`、`full_code`、`start`、`request_count`、`trading_date`、`price_base_raw_f32`、`raw_payload` 和 `count`。
JSON 导出与转换后的 `TradePage` 结构一致。详见[历史成交批量返回](methods/7709-历史成交明细.md#trade-batch)。

成交明细响应和单条混合事件。`0x0fc5`（当前）与 `0x0fc6`（历史）可能同时返回普通成交、竞价快照、09:25 与 15:00 正式撮合，以及 `status=5` 盘后固定价格成交。

| 字段                  | 含义                            |
| ------------------- | ----------------------------- |
| `trading_date`      | 交易日                           |
| `start`             | 请求起始位置                        |
| `request_count`     | 请求条数                          |
| `ticks`             | 服务器原始混合记录，不丢弃 `status=8` 竞价快照                          |
| `actual_trades`     | 排除 `status=8` 后的真实成交，包含 09:25、15:00 和盘后固定价格成交 |
| `after_hours_trades` | 15:05-15:30、`status=5` 的盘后固定价格成交 |
| `auction_snapshots` | `status=8` 竞价快照                |
| `opening_matches`   | 09:25 正式开盘撮合                  |
| `time_label`        | 时间文本                          |
| `trade_datetime`    | 成交时间                          |
| `price`             | 成交价                           |
| `volume`            | 原始数量字段；真实成交时是成交量，`status=8` 时不赋予竞价数量语义 |
| `order_count`       | 原始笔数字段；`status=8` 时不赋予竞价未匹配量语义 |
| `event_kind`        | `trade`、`auction_snapshot`、`opening_match` |
| `is_auction_snapshot` | 是否为竞价快照                    |
| `is_opening_match`   | 是否为 09:25 正式撮合              |
| `is_trade`           | 是否为普通成交                     |
| `is_actual_trade`    | 是否为真实成交；仅 `status=8` 返回 `False` |
| `is_after_hours_fixed_price` | 是否为 15:05-15:30、`status=5` 的盘后固定价格成交 |
| `auction_matched_volume` | 成交明细不推断竞价数量，固定为 `None` |
| `auction_unmatched_signed_volume` / `auction_unmatched_volume` | 成交明细不推断竞价未匹配量，固定为 `None` |
| `side`              | 方向，`buy` / `sell` / `neutral` |
| `trade_amount_yuan` | `price * volume * 100`；只应对 `is_actual_trade=True` 的记录作为成交额使用 |
| `has_more`          | 单页结果是否可能还有下一页，派生字段                |

分类规则：`status_raw == 8` 为非成交的 `auction_snapshot`；时间为 `09:25` 且不是 `status=8` 为真实的 `opening_match`；15:00 的非 `status=8` 记录是正式收盘撮合；15:05-15:30 的 `status=5` 是盘后固定价格真实成交。成交明细保留竞价快照的原始 `volume` / `order_count`，但不把它们解释为虚拟匹配量或未匹配量；完整竞价数量使用 `client.auctions.series()`。

## AuctionSeries / AuctionPoint

集合竞价过程快照。

| 字段                         | 含义         |
| -------------------------- | ---------- |
| `trading_date`             | 请求的历史日期；当日请求为 `None` |
| `points`                   | 竞价明细记录     |
| `time_label`               | 时间         |
| `price`                    | 竞价价格       |
| `matched_volume`           | 虚拟成交量      |
| `unmatched_volume`         | 未匹配量       |
| `unmatched_direction_raw`  | 未匹配方向原始值   |
| `matched_amount_estimated` | 估算成交额，派生字段 |

## CapitalChangeBlock / CapitalChangeRecord

广义权息 / 股本变迁事件。

### `CapitalChangeBlock`

| 字段 | 含义 |
| --- | --- |
| `exchange` / `market_id` / `code` / `full_code` | 市场和代码 |
| `block_count` | 服务端块数量 |
| `records` / `items` | 事件列表 |
| `count` | 实际记录数 |
| `raw_payload` | 原始 payload |

### `CapitalChangeRecord`

| 字段 | 含义 |
| --- | --- |
| `exchange` / `market_id` / `code` / `full_code` | 市场和代码 |
| `reserved_7` | 保留字节 |
| `date_raw` / `date` | 事件日期原始值 / 日期 |
| `category_raw` / `category` / `category_name` | 事件类别编号 / 类别名称 |
| `c1_raw` / `c2_raw` / `c3_raw` / `c4_raw` | 四个 wire 原始字段 |
| `c1_float` / `c2_float` / `c3_float` / `c4_float` | 四字段按 float32 解释的值 |
| `c1_value` / `c2_value` / `c3_value` / `c4_value` | 按类别解码后的业务值 |
| `c1` / `c2` / `c3` / `c4` | `c1_value` 到 `c4_value` 的简写属性 |
| `time` | 事件日期对应的 15:00 时间 |
| `record_hex` | 单条原始十六进制 |

标签 `1` 中四个业务值依次是每十股现金分红、配股价格、每十股送转数量、每十股配股数量。数量类标签的 `c*_value` 单位统一为股。

`CapitalChangeBatch` 是代码列表查询的返回模型：`blocks` / `items` 是逐股票结果，`count` 是股票块数，`records` 是所有事件记录的扁平视图，`raw_payloads` 保存各协议批次的原始响应。

## 资金流向

`client.money_flow.daily(code)` 传入单只代码时返回 `MoneyFlowBlock`，传入代码列表时返回 `MoneyFlowBatch`；其中每个 `MoneyFlowBlock` 代表一只股票，`block.records` 中的每个 `MoneyFlowDaily` 代表一个交易日。每条记录包含日期、总成交额、主力净额/占比、主买净额/占比、两套超大单/大单/中单/小单净额和 16 个原始分档值。`buckets[0]/[1]` 与 `buckets[4]/[5]` 用于主力净额计算，`buckets[2]/[3]`、`[6]/[7]`、`[10]/[11]`、`[14]/[15]` 用于主买净额计算；`raw` 和 `record_hex` 保留原始数据。完整参数、单位和真实样本见[资金流向日数据](methods/0x0ffc-资金流向日数据接口.md)。

### `MoneyFlowBlock`

| 字段 | 含义 |
| --- | --- |
| `exchange` / `market_id` / `code` / `full_code` | 市场和代码 |
| `records` | 每日资金流向记录 |
| `count` | 日记录数 |
| `main_buy_net_total` / `main_net_total` | 主买 / 主力净额汇总 |
| `main_buy_ratio_total` / `main_ratio_total` | 按总成交额计算的主买 / 主力汇总占比 |

### `MoneyFlowBatch`

| 字段 | 含义 |
| --- | --- |
| `blocks` | 逐股票的 `MoneyFlowBlock` 结果 |
| `count` | 所有股票的日记录总数 |

### `MoneyFlowDaily`

| 字段 | 含义 |
| --- | --- |
| `date_raw` / `date` | 记录日期原值 / 日期 |
| `total_amount` | 当日总成交金额，单位元 |
| `buckets` | 主站返回的 16 个原始分档值 |
| `main_net` / `main_ratio` | 主力净额 / 占比 |
| `main_buy_net` / `main_buy_ratio` | 主买净额 / 占比 |
| `main_buy_super_large_net` / `main_buy_large_net` / `main_buy_medium_net` / `main_buy_small_net` | 主买口径四档净额 |
| `main_super_large_net` / `main_large_net` / `main_medium_net` / `main_small_net` | 主力口径四档净额 |
| `raw` | 21 个原始 `uint32` 字段 |
| `record_hex` | 88 字节日记录的原始十六进制 |

## AdjustmentFactorResponse / AdjustmentFactor

根据权息事件计算的本地前、后复权仿射系数，用于本地计算和审计。

| 字段 | 含义 |
| --- | --- |
| `full_code` | 完整证券代码 |
| `anchor_date` | 用户指定的前复权事件截止自然日期；未指定时为 `None` |
| `start_date` | 用户指定的事件起点；`None` 表示使用全部事件，不会自动推断第一根 K 线日期 |
| `items` / `count` | 事件日期系数 / 数量 |
| `date` / `time` | 除权事件日期 / 当日 15:00 时间 |
| `qfq_scale` / `qfq_offset` | 前复权缩放和偏移 |
| `hfq_scale` / `hfq_offset` | 后复权缩放和偏移 |

价格应用公式为 `round(raw * scale + offset, 2)`。应用到完整 K 线时必须以第一根 K 线日期设置 `start_date`，排除可能存在的上市前事件；正确限定日期后，本地计算与服务端复权仍可能存在差异，已知样本中约为 `0.01～0.02` 元。

代码列表查询返回 `AdjustmentFactorBatch`；`responses` / `items` 是逐股票的 `AdjustmentFactorResponse`，`count` 是股票结果数。

## FinanceRecord

财务基础信息。

| 字段                              | 含义          |
| ------------------------------- | ----------- |
| `updated_date`                  | 财务数据更新日期    |
| `ipo_date`                      | 上市日期        |
| `circulating_shares`            | 流通股本，派生字段   |
| `total_shares`                  | 总股本，派生字段    |
| `total_assets_yuan`             | 总资产，派生字段    |
| `net_profit_yuan`               | 净利润，派生字段    |
| `eps_raw`                       | 每股收益原始值     |
| `province_raw` / `industry_raw` | 地区 / 行业原始编号 |

## SpecialLimitRecord

特殊品种涨跌停限制表。

| 字段                   | 含义     |
| -------------------- | ------ |
| `code` / `full_code` | 代码     |
| `limit_up_price`     | 涨停价    |
| `limit_down_price`   | 跌停价    |
| `record_hex`         | 单条记录原文 |

## WorkdayService

交易日工具。

| 方法                       | 含义               |
| ------------------------ | ---------------- |
| `refresh()`              | 用基准指数日 K 加载真实交易日 |
| `is_workday(date)`       | 判断是否交易日          |
| `previous_workday(date)` | 上一个交易日           |
| `next_workday(date)`     | 下一个交易日           |
| `range(start, end)`      | 交易日区间            |
| `today_is_workday()`     | 今天是否交易日          |

如果 `WorkdayService` 绑定了真实客户端，交易日来自基准指数日 K。对于超过当前 K 线范围的未来日期，`next_workday()` 可能返回 `None`。

## Helper 返回模型

### StockProfileTable / StockProfile

股票信息汇总。

| 字段                                                | 含义            |
| ------------------------------------------------- | ------------- |
| `codes`                                           | 请求代码          |
| `rows`                                            | 股票信息行         |
| `full_code` / `name`                              | 完整代码 / 名称     |
| `category` / `board`                              | 品种分类 / 板块分类   |
| `last_price` / `pre_close_price`                  | 最新价 / 昨收      |
| `change` / `change_pct`                           | 涨跌额 / 涨跌幅     |
| `volume_hand` / `amount`                          | 成交量，单位手 / 成交额 |
| `open_amount_yuan`                                | 开盘金额          |
| `circulating_shares` / `total_shares`             | 流通股本 / 总股本    |
| `turnover_rate`                                   | 本地计算换手率       |
| `circulating_market_value` / `total_market_value` | 流通市值 / 总市值    |
| `security` / `quote` / `finance`                  | 合并前的原始模型对象    |

### StockTopics / StockTopic

个股概念板块。

| 字段                             | 含义           |
| ------------------------------ | ------------ |
| `code`                         | 完整股票代码       |
| `topics`                       | 题材列表         |
| `topic_id` / `topic_name`      | 题材 ID / 题材名称 |
| `relation_level`               | 关联度          |
| `selected_date` / `topic_date` | 入选日期 / 题材日期  |
| `reason`                       | 入选原因         |
| `detail_id`                    | 详情记录 ID      |
| `source`                       | 合并来源         |
| `raw`                          | F10 原始行      |

### TopicStockTable / TopicStock

概念板块成分股。

| 字段                                  | 含义                 |
| ----------------------------------- | ------------------ |
| `seed_code`                         | 查询时使用的种子股票         |
| `topic_id` / `topic_name`           | 题材 ID / 题材名称       |
| `sort_by`                           | 排序字段               |
| `rows`                              | 成分股列表              |
| `rank`                              | 题材内排名              |
| `full_code` / `name`                | 完整代码 / 股票简称        |
| `change_pct`                        | 当日涨跌幅              |
| `change_pct_3d` / `change_pct_5d`   | 近 3 日 / 近 5 日涨跌幅   |
| `change_pct_20d` / `change_pct_60d` | 近 20 日 / 近 60 日涨跌幅 |
| `change_pct_ytd`                    | 年初以来涨跌幅            |
| `trading_date`                      | 统计日期               |
| `raw`                               | F10 原始行            |

### AuctionData

竞价组合结果。

| 字段                      | 含义           |
| ----------------------- | ------------ |
| `code` / `trading_date` | 完整代码 / 交易日   |
| `series`                | 当日或历史 `0x056a` 集合竞价过程快照 |
| `snapshot_0925`         | 09:25 正式撮合记录 |
| `pre_close_price`       | 前收盘参考价；普通日为昨收，除权除息日为调整后的除权参考价 |
| `open_price`            | 开盘价          |
| `open_volume`           | 09:25 成交量    |
| `open_amount`           | 09:25 成交额    |
| `open_change_pct`       | 开盘涨幅         |

### LimitBoardLadder / LimitBoardLadderRow

`client.f10.limit_up_down_list()` 的 7615 涨跌停列表字段。服务端原生字段保留在每行的 `raw` 中；下表是稳定的描述性字段和对应原名。

| 字段 | 原生字段 | 含义 | 单位 |
| --- | --- | --- | --- |
| `trading_date` / `trading_date_value` | `rq` / `rqex` | 展示日期 / `YYYYMMDD` 日期值 | - |
| `board_level` | `lbts` | 涨停股票的实际板位；其他类型服务端为 `0`，`board_level` 规范为 `None` | 板 |
| `highest_board_level` | `zglb` | 当天最高板；服务端逐行重复 | 板 |
| `code` / `market_id` | `ZQDM` / `SC` | 六位证券代码 / 市场号 | - |
| `full_code` / `market` | 派生字段 | 带市场前缀的完整代码 / 市场前缀 | - |
| `name` / `industry` | `ZQJC` / `sshy` | 证券简称 / 所属行业 | - |
| `limit_reason` / `limit_reason_extra` | `ztyy` / `ztyy2` | 第一原因 / 第二原因 | - |
| `seal_amount` / `limit_time` | `fde` / `ztsj` | 对应方向封单额 / 涨跌停时间；`ztlb=1` 为涨停封单，`ztlb=0` 为跌停封单 | 元 / 时分秒 |
| `broken_count` / `limit_type` | `kbcs` / `ztlb` | 炸板次数 / 行类型（`1` 涨停、`3` 炸板、`0` 跌停） | 次 / - |
| `status` / `reason` | 派生字段 | 行类型和页面显示原因 | - |
| `success_rate` | `cgl` | 服务端成功率或晋级相关字段 | 服务端定义 |

### ShortlineIndicatorTable / ShortlineIndicator

短线指标 Helper。完整的统计、竞价、普通流通股本和封单字段定义见[短线指标](helpers/短线指标.md)。

| 字段 | 含义 |
| --- | --- |
| `codes` / `rows` / `count` | 请求代码 / 指标行 / 返回数量 |
| `target_trade_date` | 当前行情对应的目标交易日 |
| `previous_trade_date` | 上一实际交易日 |
| `stats_date` / `stats_source_path` | 统计文件日期 / 来源 |
| `stats_refreshed` | 本次是否重新下载统计文件 |
| `alignment_status` | 同日、上一交易日或个股行无法对齐状态 |
| `limit_status` | 当前封板、触板、未涨停或未知状态 |

下面是短线指标的统计字段和实时派生字段。字段名中的 `Z` 表示 TDX 自由流通口径，不是 Z-score；完整计算公式和日期对齐规则见[短线指标](helpers/短线指标.md)。

| 字段 | 中文名称 | 业务含义 | 单位 |
| --- | --- | --- | --- |
| `beta_60d` | 近 60 日 Beta | 近 60 日股价相对 TDX 资源所用市场基准的波动敏感度 | 无量纲 |
| `pe_ttm` | 滚动市盈率 | 当前估值相对最近 12 个月利润的倍数 | 倍 |
| `free_float_shares` | 流通股本Z | TDX 自由流通口径下可交易的股份数量 | 股 |
| `prev_amount` | 昨成交额 | 上一实际交易日全天成交金额 | 元 |
| `prev_seal_amount` | 昨封单额 | 上一实际交易日记录的涨停封单金额 | 元 |
| `prev2_seal_amount` | 前两日封单额 | 前第二个实际交易日记录的涨停封单金额 | 元 |
| `prev_open_volume_hand` | 昨开盘成交量 | 上一实际交易日 09:25 集合竞价成交量 | 手 |
| `prev_open_amount` | 昨开盘金额 | 上一实际交易日 09:25 集合竞价成交金额 | 元 |
| `limit_stat_days` | 涨停统计窗口 | “几天几板”使用的统计天数 | 天 |
| `limit_up_count_in_stat_days` | 统计期涨停次数 | 统计窗口内记录的涨停次数 | 次 |
| `limit_up_streak_days` | 文件连板天数 | 统计文件日期当时记录的连续涨停天数 | 天 |
| `year_limit_up_days` | 年内涨停天数 | 截至统计文件日期记录的当年累计涨停天数 | 天 |
| `free_float_market_value` | 流通市值Z | 自由流通股本按当前价计算的市值 | 元 |
| `open_turnover_z` | 开盘换手Z | 09:25 竞价成交量占自由流通股本的比例 | % |
| `open_prev_amount_ratio` | 开盘昨比 | 今日竞价成交额占昨日全天成交额的比例 | % |
| `auction_prev_volume_ratio` | 竞价昨比 | 今日竞价成交量相对昨日竞价成交量的倍数 | 倍 |
| `open_prev_seal_ratio` | 开盘昨封比 | 今日竞价成交额占昨日涨停封单额的比例 | % |
| `seal_to_float_ratio` | 封流比 | 当前买一金额占自由流通市值的比例；封单解读需确认当前已封板 | % |
| `seal_prev_ratio` | 封昨比（昨封比） | 当前买一金额相对昨日涨停封单额的倍数；封单解读需确认当前已封板 | 倍 |
| `limit_board_text` | 几天几板 | 统计窗口和窗口内涨停次数组成的文本 | 文本 |
| `ladder_level` | 当前连板高度 | 当前连续封住涨停的板数；未封板时为 `None` | 板 |
| `open_price` | 开盘价 | 当前交易日开盘价 | 元 |
| `pre_close` | 昨收价 | 当前交易日涨跌幅基准 | 元 |
| `open_change_pct` | 开盘涨幅 | 开盘价相对昨收的涨跌幅 | % |
| `open_amount` | 开盘金额 | 09:25 正式撮合金额 | 元 |
| `open_volume_hand` | 开盘成交量 | 09:25 正式撮合成交量 | 手 |
| `open_volume_ratio` | 开盘量比 | 相对近 5 个完整交易日平均每分钟成交量 | 倍 |
| `opening_rush` | 开盘抢筹 | 原生分类行情提供的开盘抢筹值 | % |
| `float_shares` | 普通流通股本 | 财务快照口径的流通股本 | 股 |
| `float_market_value` | 普通流通市值 | 普通流通股本对应的当前市值 | 元 |
| `seal_amount` | 当前买一金额 | 当前买一价乘买一量 | 元 |
| `seal_to_amount_ratio` | 封单成交额比 | 当前买一金额占当日成交额比例 | 倍 |

## 缓存口径

当前客户端只缓存部分 Helper 组合查询内部使用的财务批次、证券表和已验证的短线统计资源。

`client.codes.count()`、`client.codes.all()`、`client.corporate.capital_changes()`、`client.corporate.finance_batch()`、实时快照、分时、成交明细和 K 线均不缓存。

短线统计资源可用 `refresh_stats=True` 强制刷新；清空 Helper 缓存使用 `client.clear_cache()`。

## 可转债分笔数量与价格

沪市 `110/113/118`、深市 `123/127/128` 的 `TradeTick.price_acc_raw` 以千分之一元编码，`price=price_acc_raw/1000`，`price_milli=price_acc_raw`。报价/分时精度元数据与成交协议不同，不能用报价的 `decimal=4` 再除一次分笔价。普通成交的 `volume` 保留原生手数，一手为 10 张；`status_raw=8` 的竞价快照数量不解释成成交量。

`all_today/all_history` 及对应批量接口返回按时间顺序合并的记录，保留页内顺序和 `absolute_index`，`raw_payload` 为空；`today/history` 单页仍可通过 `include_raw=True` 获取原文。完整分页只表示已读到服务端空页，不保证交易所逐笔完整性。
