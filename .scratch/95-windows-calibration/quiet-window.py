"""Wait for observed host quiet; never inspect/control the user's training."""
import argparse
import ctypes
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import time

here=Path(__file__).resolve().parent
parser=argparse.ArgumentParser()
parser.add_argument("--timeout",type=float,default=8*3600)
args=parser.parse_args()
assert 0 < args.timeout <= 8*3600
spec=importlib.util.spec_from_file_location("flashdb_host_probe",here/"host_probe.py")
probe=importlib.util.module_from_spec(spec)
spec.loader.exec_module(probe)
ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(),0x4000)
status=here/"quiet-comparison-status.json"
samples=here/"quiet-comparison-samples.jsonl"
owner={"pid":os.getpid(),"started_epoch":time.time(),
       "source_sha256":hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
       "probe_source_sha256":hashlib.sha256((here/"host_probe.py").read_bytes()).hexdigest()}

def publish(state,**values):
    temporary=status.with_suffix(".tmp-"+str(os.getpid()))
    temporary.write_text(json.dumps({**owner,"state":state,"observed_epoch":time.time(),**values},indent=2),encoding="utf-8")
    temporary.replace(status)

publish("waiting",quiet_seconds=0)
deadline=time.monotonic()+args.timeout
consecutive=[]
while time.monotonic()<deadline:
    observation=probe.observation(5)
    consecutive=consecutive+[observation] if probe.quiet(observation) else []
    with samples.open("a",encoding="utf-8") as log:
        log.write(json.dumps({"epoch":time.time(),"owner_pid":owner["pid"],**observation})+"\n")
    publish("waiting",quiet_seconds=5*len(consecutive),last=observation)
    if len(consecutive)>=12:
        publish("ready",quiet_seconds=60,samples=consecutive,
                note="A completed quiet interval, not a reservation or proof that the next run stays quiet")
        print(json.dumps({"ready":True,"status":str(status)}))
        break
else:
    publish("expired",quiet_seconds=5*len(consecutive))
    raise SystemExit("No observed quiet interval within bounded wait")
