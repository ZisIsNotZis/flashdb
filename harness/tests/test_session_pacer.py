import json
import threading

import pytest

from flashdb_harness.session_pacer import Limits, run


def test_dispatch_continues_while_a_commit_is_blocked():
    release, started, dispatched = threading.Event(), threading.Event(), threading.Event()
    seen, holder = [], []

    def requests():
        for n in range(8):
            if n == 7:
                dispatched.set()
            yield {"n": n}

    def execute(batch):
        if not seen:
            started.set()
            assert release.wait(30)
        seen.extend(item["n"] for item in batch)
        return batch

    thread = threading.Thread(target=lambda: holder.append(run(
        [0] * 8, requests(), execute, limits=Limits(batch=1, outstanding=8), abort=release.set)))
    thread.start()
    try:
        assert started.wait(30)
        assert dispatched.wait(30), "commit blocked the arrival scheduler"
    finally:
        release.set()
        thread.join(30)
    assert not thread.is_alive()
    result, = holder
    assert result["completed"] == result["accepted"] == result["offered"] == 8
    assert result["rejected"] == 0 and result["failure"] is None
    assert seen == list(range(8))


def test_pending_limits_include_the_running_request_and_rejections_are_accounted():
    release, dispatched = threading.Event(), threading.Event()
    result_holder = []
    payload = {"value": "payload"}
    charge = len(json.dumps(payload, separators=(",", ":")).encode())

    def requests():
        for n in range(8):
            if n == 7:
                dispatched.set()
            yield payload

    def execute(batch):
        assert release.wait(30)
        return batch

    limits = Limits(batch=1, outstanding=2, request_bytes=charge, pending_bytes=charge * 2)
    thread = threading.Thread(target=lambda: result_holder.append(run(
        [0] * 8, requests(), execute, limits=limits, abort=release.set)))
    thread.start()
    try:
        assert dispatched.wait(30)
    finally:
        release.set()
        thread.join(30)
    result, = result_holder
    assert result["peak_outstanding"] <= 2
    assert result["peak_pending_bytes"] <= charge * 2
    assert result["rejected"] >= 5
    assert result["completed"] + result["rejected"] == result["offered"] == 8
    assert result["unacknowledged"] == 0 and result["failure"] is None


def test_worker_errors_cannot_be_reported_as_successful_missing_work():
    def fail(batch):
        raise OSError("commit failed")

    result = run([0], [{}], fail, abort=lambda: None)
    assert result["completed"] == 0 and result["unacknowledged"] == 1
    assert result["failure"] == "OSError: commit failed"


def test_drain_timeout_interrupts_only_the_owned_adapter():
    released = threading.Event()

    def execute(batch):
        assert released.wait(30)
        raise OSError("cancelled")

    result = run([0], [{}], execute, limits=Limits(drain_seconds=.01), abort=released.set)
    assert released.is_set()
    assert result["failure"] is not None
    assert result["completed"] == 0 and result["unacknowledged"] == 1


def test_singleton_does_not_wait_for_a_future_batch_member_and_shape_errors_fail():
    result = run([0], [{"n": 1}], lambda batch: batch, abort=lambda: None)
    assert result["max_group"] == result["completed"] == 1
    wrong = run([0], [{}], lambda batch: [], abort=lambda: None)
    assert "different number of outcomes" in wrong["failure"]
    assert wrong["completed"] == 0


def test_schedule_and_frame_bounds_are_validated():
    with pytest.raises(ValueError):
        run([1, 0], [{}, {}], lambda batch: batch, abort=lambda: None)
    result = run([0], [{"large": "x" * 20}], lambda batch: batch,
                 limits=Limits(request_bytes=8), abort=lambda: None)
    assert "frame bound" in result["failure"]
    assert result["accepted"] == 0
