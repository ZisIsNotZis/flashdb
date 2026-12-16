import json
from pathlib import Path
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(root/"bench/learned-covering"), str(root/"harness")]
from flashdb_harness.native_session import NativeSession
from measure_steady import seed_instance, QUERY

binary = Path(sys.argv[1])
with tempfile.TemporaryDirectory() as tmp:
    path = seed_instance(binary,Path(tmp)/"db",5000,Path(tmp))
    with NativeSession(binary/"flashdb-session",path,Path(tmp)/"stderr") as client:
        for i in range(1,61):
            result = client.call(QUERY)
            if i in (1,5,43,60):
                stats = client.call({"op":"inspect"})
                print(i,result["work"]["q"]["access_path"],json.dumps(stats["adaptation"]),
                      stats["physical"]["covering_reads"])
