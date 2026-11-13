"""One bounded open-loop client for whole-intent native and SQL adapters.

Arrival scheduling is independent of execution. Limits include the running group;
overload is an explicit rejection, never an unbounded list or a delayed arrival.
This module does not decide whether the host or a particular comparison is valid.
"""
from __future__ import annotations

from collections import deque
from dataclasses import dataclass
import json
import math
import threading
import time
from typing import Callable, Iterable, Sequence


@dataclass(frozen=True)
class Limits:
    batch: int = 16
    outstanding: int = 256
    pending_bytes: int = 8 * 1024 * 1024
    request_bytes: int = 4 * 1024 * 1024
    drain_seconds: float = 30

    def validate(self):
        if not (1 <= self.batch <= self.outstanding <= 4096):
            raise ValueError("require 1 <= batch <= outstanding <= 4096")
        if not (1 <= self.request_bytes <= self.pending_bytes <= 64 * 1024 * 1024):
            raise ValueError("invalid pending byte budget")
        if not 0 < self.drain_seconds <= 300:
            raise ValueError("invalid drain timeout")


def _distribution(values):
    if not values:
        return {"count": 0, "p50": None, "p95": None, "p99": None, "max": None}
    values = sorted(values)
    return {"count": len(values), **{
        name: values[max(0, math.ceil(len(values) * q) - 1)]
        for name, q in (("p50", .5), ("p95", .95), ("p99", .99), ("max", 1))}}


def _wait_due(t0, due, stopped):
    # On Windows Event.wait uses a different timer path from Python's high-
    # resolution sleep. It produced a measured ~15 ms arrival quantisation.
    # Short sleeps retain cancellation without changing the machine timer period.
    target = t0 + due * 1000
    while not stopped.is_set():
        remaining = (target - time.perf_counter_ns()) / 1_000_000_000
        if remaining <= 0:
            return True
        time.sleep(min(remaining, .05))
    return False


def run(due_us: Sequence[float], requests: Iterable[dict],
        execute_batch: Callable[[list[dict]], list], *, limits=Limits(),
        abort: Callable[[], None], on_results: Callable[[list[int], list], None] | None = None):
    """Acknowledge a ready group only after execute_batch returns all outcomes.

    No fill delay is added. execute_batch must preserve order, report one result
    per input, and include its durability barrier. abort must interrupt this arm's
    own operation if its drain timeout expires. Callback/adapter failures fail the
    arm; they are not converted into successful zero-counter observations.
    """
    limits.validate()
    if not 1 <= len(due_us) <= 100_000 or any(
            not math.isfinite(d) or d < 0 or (i and d < due_us[i - 1])
            for i, d in enumerate(due_us)):
        raise ValueError("require 1..100000 finite ordered nonnegative due instants")
    stream = iter(requests)
    condition = threading.Condition()
    stopped = threading.Event()
    worker_ready = threading.Event()
    ready = deque()
    all_arrived = False
    outstanding = pending_bytes = 0
    offered = accepted = rejected = completed = groups = 0
    peak_outstanding = peak_pending_bytes = max_group = 0
    failure = None
    dispatch_lag, queue_wait, latency, group_service = [], [], [], []
    t0 = 0

    def now():
        return (time.perf_counter_ns() - t0) / 1000

    def worker():
        nonlocal outstanding, pending_bytes, completed, groups, max_group, failure
        try:
            worker_ready.set()
            while True:
                with condition:
                    condition.wait_for(lambda: ready or all_arrived or stopped.is_set())
                    if stopped.is_set() or not ready:
                        return
                    group = [ready.popleft() for _ in range(min(limits.batch, len(ready)))]
                start = now()
                results = execute_batch([item[3] for item in group])
                if len(results) != len(group):
                    raise ValueError("adapter returned a different number of outcomes")
                done = now()
                if on_results:
                    on_results([item[0] for item in group], results)
                with condition:
                    for index, dispatched, charge, _ in group:
                        queue_wait.append(start - dispatched)
                        latency.append(done - due_us[index])
                        pending_bytes -= charge
                    outstanding -= len(group)
                    completed += len(group)
                    groups += 1
                    max_group = max(max_group, len(group))
                    group_service.append(done - start)
        except BaseException as error:
            with condition:
                failure = f"{type(error).__name__}: {error}"
                stopped.set()
                condition.notify_all()

    thread = threading.Thread(target=worker, name="whole-intent-worker", daemon=True)
    thread.start()
    if not worker_ready.wait(30):
        stopped.set()
        with condition:
            condition.notify_all()
        raise TimeoutError("client worker did not start")
    t0 = time.perf_counter_ns()
    producer_error = None
    try:
        for index, due in enumerate(due_us):
            if not _wait_due(t0, due, stopped):
                break
            payload = next(stream)
            charge = len(json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8"))
            if charge > limits.request_bytes:
                raise ValueError("request exceeds the declared frame bound")
            dispatched = now()
            with condition:
                offered += 1
                dispatch_lag.append(dispatched - due)
                if outstanding == limits.outstanding or pending_bytes + charge > limits.pending_bytes:
                    rejected += 1
                    continue
                ready.append((index, dispatched, charge, payload))
                accepted += 1
                outstanding += 1
                pending_bytes += charge
                peak_outstanding = max(peak_outstanding, outstanding)
                peak_pending_bytes = max(peak_pending_bytes, pending_bytes)
                condition.notify()
    except BaseException as error:
        producer_error = f"{type(error).__name__}: {error}"
        stopped.set()
    finally:
        with condition:
            all_arrived = True
            condition.notify_all()
        thread.join(limits.drain_seconds)
        if thread.is_alive():
            stopped.set()
            abort()
            with condition:
                condition.notify_all()
            thread.join(5)
            if thread.is_alive():
                raise TimeoutError("owned adapter did not stop after abort")
            failure = failure or "drain timeout; operation aborted"
    return {
        "offered": offered, "accepted": accepted, "completed": completed,
        "rejected": rejected, "not_offered": len(due_us) - offered,
        "unacknowledged": accepted - completed, "failure": producer_error or failure,
        "elapsed_us": now(), "last_due_us": due_us[-1], "groups": groups,
        "max_group": max_group, "peak_outstanding": peak_outstanding,
        "peak_pending_bytes": peak_pending_bytes,
        "limits": vars(limits), "dispatch_lag_us": _distribution(dispatch_lag),
        "queue_wait_us": _distribution(queue_wait), "latency_us": _distribution(latency),
        "group_service_us": _distribution(group_service),
    }
