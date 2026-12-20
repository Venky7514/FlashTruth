#!/usr/bin/env python3
"""Linux-only low-space qualification inside a disposable user/mount namespace.
No host mounts, raw disks or user files are modified. Worker writes are capped
at 4 MiB. The 2 GiB initial tmpfs size is virtual capacity, not allocated RAM;
the race case shrinks it to 1.5 MiB after the worker's free-space preflight.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]


def inside(directory, race):
    directory = Path(directory)
    subprocess.run(['mount', '-t', 'tmpfs', '-o', 'size=2g,nodev,nosuid,noexec' if race else 'size=2m,nodev,nosuid,noexec', 'tmpfs', str(directory)], check=True)
    config = dict(seconds=1, iterations=1, threads=1, memory_mib=8, file_mib=1,
                  write_budget_mib=4, block_kib=4, queue_depth=1, read_percent=70,
                  direct=False, verify=True, seed=0x1234abcd, adapter=0,
                  resolution=[1280,720], thermal_limit_c=70.0, intensity=10)
    job = dict(test='FileCompress' if race else 'SequentialWrite', config=config, directory=str(directory))
    events = []
    shrunk = False
    with tempfile.TemporaryFile(mode='w+') as errors:
        child = subprocess.Popen([str(ROOT/'target/release/flashtruth'), '--internal-worker'], stdin=subprocess.PIPE,
                                 stdout=subprocess.PIPE, stderr=errors, text=True)
        watchdog = threading.Timer(10, child.kill)
        watchdog.start()
        try:
            child.stdin.write(json.dumps(job)+'\n'); child.stdin.flush()
            for line in child.stdout:
                event = json.loads(line)
                events.append(event)
                if race and isinstance(event,dict) and str(event.get('Phase','')).startswith('Preparing streaming'):
                    subprocess.run(['mount','--options-mode','replace','-t','tmpfs','-o','remount,size=1536k,uid=0,gid=0,nodev,nosuid,noexec','tmpfs',str(directory)],check=True)
                    shrunk = True
            child.wait(timeout=2)
            failures = [e['Failed'] for e in events if isinstance(e,dict) and 'Failed' in e]
            assert child.returncode == 0 and len(failures) == 1, (child.returncode,events[-2:])
            assert not list(directory.iterdir()), 'owned files were not cleaned'
            if race:
                assert shrunk
                assert 'space' in failures[0].lower() and 'os error 28' in failures[0], failures
            else:
                assert 'preserve' in failures[0] and 'GiB' in failures[0], failures
            print(json.dumps(dict(case='ENOSPC after preflight' if race else 'Low-space preflight',
                                  expected_failure=failures[0], cleanup=True, host_disk_writes=0)))
        finally:
            watchdog.cancel()
            if child.poll() is None: child.kill()
            child.wait()
            child.stdin.close(); child.stdout.close()


def main():
    if len(sys.argv)>1 and sys.argv[1]=='--inside':
        inside(sys.argv[2],sys.argv[3]=='race')
        return
    # Same conservative preflight as the bounded laptop GPU/FS harness.
    sys.path.insert(0,str(ROOT/'scripts'))
    import qualify_laptop
    qualify_laptop.preflight()
    records=[]
    for case in ['preflight','race']:
        with tempfile.TemporaryDirectory(prefix='flashtruth-low-space-',dir='/dev/shm') as directory:
            result=subprocess.run(['unshare','--user','--map-root-user','--mount','--propagation','private',
                                   sys.executable,str(Path(__file__).resolve()),'--inside',directory,case],
                                  capture_output=True,text=True,timeout=20)
            if result.returncode: raise RuntimeError(result.stderr+result.stdout)
            record=json.loads(result.stdout)
            assert not list(Path(directory).iterdir())
            records.append(record);print(record,flush=True)
    (ROOT/'target/low-space-qualification.json').write_text(json.dumps(records,indent=2))


if __name__=='__main__': main()
