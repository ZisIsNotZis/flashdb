"""Small native I/O probes after an observed quiet window, never a DB scoreboard.

Run through uv --with psutil==7.2.2. --verify-only tests API/data semantics under
arbitrary load and deliberately emits no timing results. Default execution waits
at most eight hours; it never controls other processes, GPUs or system settings.
"""
import argparse
import ctypes as C
from ctypes import wintypes as W
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import random
import sys
import time

import psutil

ROOT = Path(__file__).resolve().parent
SOURCE_HASH = hashlib.sha256(Path(__file__).read_bytes()).hexdigest()
STATUS = ROOT / 'status.json'
K = C.WinDLL('kernel32', use_last_error=True) if sys.platform == 'win32' else None


def status(**values):
    values.update(pid=os.getpid(), utc=time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()))
    temporary = STATUS.with_suffix('.tmp-' + str(os.getpid()))
    temporary.write_text(json.dumps(values, indent=2), encoding='utf-8')
    os.replace(temporary, STATUS)


def bind(name, restype, *args):
    function = getattr(K, name)
    function.restype, function.argtypes = restype, args
    return function


def checked(ok):
    if not ok:
        raise C.WinError(C.get_last_error())
    return ok


class StorageInfo(C.Structure):
    _fields_ = [(name, W.DWORD) for name in ('logical', 'atomic', 'performance', 'effective', 'flags', 'sector_offset', 'partition_offset')]


def reads(path, size, count, unbuffered, timed, expected):
    create = bind('CreateFileW', W.HANDLE, W.LPCWSTR, W.DWORD, W.DWORD, C.c_void_p, W.DWORD, W.DWORD, W.HANDLE)
    close = bind('CloseHandle', W.BOOL, W.HANDLE)
    info = bind('GetFileInformationByHandleEx', W.BOOL, W.HANDLE, C.c_int, C.c_void_p, W.DWORD)
    allocate = bind('VirtualAlloc', C.c_void_p, C.c_void_p, C.c_size_t, W.DWORD, W.DWORD)
    release = bind('VirtualFree', W.BOOL, C.c_void_p, C.c_size_t, W.DWORD)
    seek = bind('SetFilePointerEx', W.BOOL, W.HANDLE, C.c_longlong, C.c_void_p, W.DWORD)
    read = bind('ReadFile', W.BOOL, W.HANDLE, C.c_void_p, W.DWORD, C.POINTER(W.DWORD), C.c_void_p)
    handle = create(str(path), 0x80000000, 1 | 2 | 4, None, 3, 0x20000000 if unbuffered else 0x80, None)
    if handle == C.c_void_p(-1).value:
        raise C.WinError(C.get_last_error())
    buffer = None
    try:
        storage = StorageInfo()
        checked(info(handle, 16, C.byref(storage), C.sizeof(storage)))  # FileStorageInfo
        alignment = max(storage.logical, storage.atomic, storage.performance, storage.effective, 4096)
        if alignment > size or alignment & (alignment-1) or size % alignment:
            raise RuntimeError('unsupported native I/O alignment; no cached fallback will be relabeled unbuffered')
        buffer = checked(allocate(None, size, 0x1000 | 0x2000, 0x04))
        if buffer % alignment:
            raise RuntimeError('VirtualAlloc buffer does not satisfy reported sector alignment')
        file_size = path.stat().st_size
        offsets = random.Random(42).choices(range(0, file_size-size+1, alignment), k=count)
        timings = []
        for offset in offsets:
            # Check actual bytes independently of latency sampling.
            received = W.DWORD()
            start = time.perf_counter_ns() if timed else None
            checked(seek(handle, offset, None, 0))
            checked(read(handle, buffer, size, C.byref(received), None))
            elapsed = time.perf_counter_ns()-start if timed else None
            if received.value != size:
                raise RuntimeError('short native read')
            begin = offset % len(expected)
            wanted = expected[begin:begin+size]
            if len(wanted) < size:
                wanted += expected[:size-len(wanted)]
            if C.string_at(buffer, size) != wanted:
                raise RuntimeError('native offset read returned incorrect data')
            if timed:
                timings.append(elapsed)
        return {'mode':'unbuffered_file' if unbuffered else 'system_cached_file', 'bytes_per_read':size,
                'sector_info':{name:getattr(storage,name) for name,_ in storage._fields_},
                **({'latency_ns':distribution(timings)} if timed else {'data_verified':True})}
    finally:
        if buffer:
            checked(release(buffer, 0, 0x8000))
        checked(close(handle))


def distribution(values):
    ordered = sorted(values)
    return {'n':len(values), 'p50':ordered[math.ceil(len(values)*0.5)-1],
            'p95':ordered[math.ceil(len(values)*0.95)-1], 'p99':ordered[math.ceil(len(values)*0.99)-1],
            'min':ordered[0], 'max':ordered[-1]}


def observation(seconds):
    before = psutil.disk_io_counters()
    cpu = psutil.cpu_percent(interval=seconds)
    after = psutil.disk_io_counters()
    if before is None or after is None:
        raise RuntimeError('disk instrumentation unavailable; quiet state is unknown')
    disk_bytes = after.read_bytes + after.write_bytes - before.read_bytes - before.write_bytes
    if disk_bytes < 0:
        raise RuntimeError('disk counters reset; quiet state is unknown')
    return {'cpu_percent':cpu, 'available_bytes':psutil.virtual_memory().available,
            'all_disk_bytes_per_second':disk_bytes/seconds, 'seconds':seconds}


def quiet(value):
    return value['cpu_percent'] <= 10 and value['available_bytes'] >= 8*1024**3 and value['all_disk_bytes_per_second'] <= 1024**2


def await_quiet(timeout):
    deadline, consecutive = time.monotonic()+timeout, []
    while time.monotonic() < deadline:
        value = observation(5)
        consecutive = consecutive+[value] if quiet(value) else []
        status(state='waiting_for_quiet', quiet_seconds=5*len(consecutive), last_observation=value,
               thresholds={'cpu_percent_max':10,'available_bytes_min':8*1024**3,'all_disk_bytes_per_second_max':1024**2}, timeout_seconds=timeout)
        if len(consecutive) >= 12:
            return consecutive
    raise TimeoutError('no observed sixty-second CPU/memory/disk quiet window within the bounded wait')


def probe(verify):
    if not K:
        raise RuntimeError('this probe requires native Windows')
    if psutil.disk_usage(str(ROOT)).free < 256*1024**2:
        raise RuntimeError('less than 256 MiB free; refusing even this small probe')
    seed = os.urandom(1024**2)
    path = ROOT / ('probe-' + str(os.getpid()) + '.bin')
    wal = ROOT / ('probe-' + str(os.getpid()) + '.wal')
    results, flushes = [], []
    try:
        with path.open('xb', buffering=0) as output:
            for _ in range(1 if verify else 64):
                if output.write(seed) != len(seed):
                    raise RuntimeError('short seed write')
            os.fsync(output.fileno())
        for unbuffered in (False, True):
            for size in (4096, 65_536):
                results.append(reads(path, size, 1 if verify else 128, unbuffered, not verify, seed))
        if not verify:
            for group in (1, 16, 64):
                timings=[]
                with wal.open('xb', buffering=0) as output:
                    for _ in range(32):
                        start=time.perf_counter_ns()
                        payload=seed[:4096]*group
                        if output.write(payload)!=len(payload):
                            raise RuntimeError('short grouped write')
                        os.fsync(output.fileno())
                        timings.append(time.perf_counter_ns()-start)
                flushes.append({'records':group,'bytes_per_record':4096,'write_and_flush_ns':distribution(timings)})
                wal.unlink()
        return {'reads':results,'grouped_append_flush':flushes,'seed_sha256':hashlib.sha256(seed).hexdigest()}
    finally:
        # Only these two explicitly created files in this script's directory.
        for owned in (path,wal):
            if owned.exists():
                if owned.resolve().parent != ROOT.resolve():
                    raise RuntimeError('probe cleanup escaped its directory')
                owned.unlink()


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('--verify-only',action='store_true')
    parser.add_argument('--timeout-seconds',type=int,default=8*3600)
    args=parser.parse_args()
    if not 1 <= args.timeout_seconds <= 8*3600:
        parser.error('wait must be bounded within eight hours')
    psutil.Process().nice(psutil.BELOW_NORMAL_PRIORITY_CLASS)
    observations=[] if args.verify_only else await_quiet(args.timeout_seconds)
    status(state='verifying_api' if args.verify_only else 'probing', quiet_observations=observations)
    result=probe(args.verify_only)
    record={'scope':'native API/data correctness only' if args.verify_only else 'small native host probes after an observed quiet window; not DB capacity, Linux performance or a physical device floor',
            'timing_valid':not args.verify_only,'windows':platform.platform(),'python':platform.python_version(),'psutil':psutil.__version__,
            'source_sha256':SOURCE_HASH,
            'quiet_observations':observations,'after_observation':observation(5),
            'sources':['https://learn.microsoft.com/windows/win32/fileio/file-buffering','https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-getfileinformationbyhandleex'],**result}
    if not args.verify_only and not quiet(record['after_observation']):
        record['timing_valid']=False
        record['invalid_reason']='host no longer quiet during post-probe observation'
    name='api-verified.json' if args.verify_only else 'host-probe.json'
    (ROOT/name).write_text(json.dumps(record,indent=2),encoding='utf-8')
    status(state='verified_api' if args.verify_only else ('complete' if record['timing_valid'] else 'invalidated'), artifact=name)
    print(json.dumps({'artifact':name,'timing_valid':record['timing_valid']},indent=2))


if __name__=='__main__':
    descriptor=None
    lock=ROOT/'probe.lock'
    try:
        descriptor=os.open(lock,os.O_CREAT|os.O_EXCL|os.O_WRONLY)
        os.write(descriptor,str(os.getpid()).encode())
        main()
    except BaseException as error:
        if descriptor is not None:
            status(state='failed',error=repr(error))
        raise
    finally:
        if descriptor is not None:
            os.close(descriptor)
            lock.unlink()
