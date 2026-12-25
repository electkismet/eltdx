from threading import Barrier
from types import SimpleNamespace

import pytest

from eltdx import TdxClient
from eltdx.api._scheduling import f10_workers
from eltdx.f10 import F10Client, parse_tqlex_response


def test_stock_topics_fetches_independent_sources_concurrently_and_keeps_merge_order():
    arrived = Barrier(2)

    class ConcurrentF10(F10Client):
        def _post(self, entry, body):
            arrived.wait(timeout=2)
            if body["Params"][0] == "rdtcgn":
                columns, rows = ["t001", "t002"], [["1", "first"]]
            else:
                columns, rows = ["id", "ztmc"], [[2, "second"]]
            return parse_tqlex_response(entry, body, {
                "ErrorCode": 0,
                "ResultSets": [{"ColName": columns, "Content": rows}],
            })

    with TdxClient.in_memory() as client:
        client.f10 = ConcurrentF10(max_concurrency=2)
        response = client.helpers.stock_topics("sz000034")
        assert [topic.topic_id for topic in response.topics] == ["1", "2"]
        assert [topic.topic_name for topic in response.topics] == ["first", "second"]


@pytest.mark.parametrize("f10", [
    SimpleNamespace(),
    SimpleNamespace(max_concurrency=True),
    SimpleNamespace(max_concurrency=0),
    SimpleNamespace(max_concurrency="4"),
])
def test_custom_f10_without_explicit_capacity_keeps_serial_callbacks(f10):
    assert f10_workers(SimpleNamespace(f10=f10)) == 1


def test_theme_queries_overlap_with_configured_f10_and_preserve_input_ties():
    arrived = Barrier(3)
    codes = ["sh600000", "sz000001", "sz000002"]

    def topics(code):
        arrived.wait(timeout=2)
        return SimpleNamespace(topics=[SimpleNamespace(topic_id="shared", topic_name="shared")])

    with TdxClient.in_memory() as client:
        client.f10 = F10Client(max_concurrency=3)
        client.helpers.limit_ladder = lambda *args, **kwargs: SimpleNamespace(
            trade_date="day",
            rows=[SimpleNamespace(full_code=code, ladder_level=2, seal_amount=1.0) for code in codes],
        )
        client.helpers.stock_topics = topics
        response = client.helpers.theme_strength_rank(codes, count=1)
        assert len(response.rows) == 1
        assert response.rows[0].limit_up_count == 3
        assert response.rows[0].leader_code == codes[0]
