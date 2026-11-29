"""MAC-EX 命令共用 MAC 的编码和解码实现。

扩展市场缩略采样使用 0x254D，A 股缩略采样使用 0x0FD1。
其余共享命令通过再导出保持请求布局一致。
"""

from __future__ import annotations

from eltdx.mac.bitmap import FieldBit
from eltdx.mac.commands import (
    _ExChartSamplingCmd as ChartSamplingCmd,
    GoodsListCmd,
    SymbolBarCmd,
    SymbolQuotesCmd,
    SymbolTickChartCmd,
    SymbolTransactionCmd,
)
from eltdx.mac.enums import Adjust, Period

#: :meth:`eltdx.ex.MacExClient.goods_quotes` 的默认请求字段。
#:
#: 与 :data:`eltdx.mac.bitmap.PresetField.COMMON`（34 个字段）不同：MAC-EX 的
#: 批量报价历史上只请求 7 个基础字段，这里保持字节稳定（勿改顺序/成员）。
DEFAULT_QUOTE_FIELDS: tuple[FieldBit, ...] = (
    FieldBit.PRE_CLOSE,
    FieldBit.OPEN,
    FieldBit.HIGH,
    FieldBit.LOW,
    FieldBit.CLOSE,
    FieldBit.VOL,
    FieldBit.AMOUNT,
)

__all__ = [
    "DEFAULT_QUOTE_FIELDS",
    "Adjust",
    "ChartSamplingCmd",
    "GoodsListCmd",
    "Period",
    "SymbolBarCmd",
    "SymbolQuotesCmd",
    "SymbolTickChartCmd",
    "SymbolTransactionCmd",
]
