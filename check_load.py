"""Measure a baseline then two bounded busy processes on a disposable Linux runner."""
import json,time,sys,os,subprocess,tempfile
from pathlib import Path
from urllib.request import urlopen

def history():
    with urlopen("http://127.0.0.1:8755/api/history",timeout=3) as r:
        return json.load(r)

with tempfile.TemporaryDirectory() as tmp:
    server=subprocess.Popen(["./target/debug/thermal-watch"],env={**os.environ,"THERMAL_DB":tmp+"/thermal.db"})
    try:
        for i in range(30):
            try:
                history()
                break
            except OSError: time.sleep(.2)
        time.sleep(19)
        before=history()
        start=time.time()
        command="import time\nend=time.monotonic()+22\nwhile time.monotonic()<end: pass"
        load=[subprocess.Popen([sys.executable,"-c",command]) for _ in range(2)]
        for p in load: p.wait(timeout=30)
        end=time.time()
        rows=history()
        idle=[p["cpu"] for p in before if p["cpu"] is not None]
        during=[p["cpu"] for p in rows if start+3<=p["at"]<end and p["cpu"] is not None]
        assert len(idle)>=4 and len(during)>=4
        assert all(0<=value<=100 for value in idle+during)
        assert len(rows)>len(before)
        Path("measurement.json").write_text(json.dumps(dict(
            logical_cpus=os.cpu_count(),load_start=start,load_end=end,rows=rows,
            baseline_pct=idle,load_pct=during))+"\n")
    finally:
        server.terminate()
        server.wait(timeout=5)
