"""A check input must survive a rejected output-name collision without launching."""
import json,pathlib,subprocess,sys,time
here=pathlib.Path(__file__).resolve().parent;repo=here.parents[1]
label='collision-guard-'+str(time.time_ns());source=here/(label+'.json');marker=here/(label+'.launched')
content=b'{"sentinel":"must survive"}';source.write_bytes(content)
child="import pathlib,sys;pathlib.Path(sys.argv[1]).write_text('launched')"
result=subprocess.run([sys.executable,str(here/'run-check.py'),label,sys.executable,'-c',child,str(marker),str(source)],cwd=repo,capture_output=True,timeout=30)
assert result.returncode!=0 and b'input path collides' in result.stderr
assert source.read_bytes()==content and not marker.exists() and not (here/(label+'.out')).exists()
record={'guarded_input':str(source),'exit_code':result.returncode,'stderr':result.stderr.decode(),'input_unchanged':True,'child_not_launched':True}
(here/'runner-guard-result.json').write_text(json.dumps(record,indent=2),encoding='utf-8')
print(json.dumps(record))
