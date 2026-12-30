#!/usr/bin/env python3
"""Opt-in Linux release checks for worker limits and storage accounting on tmpfs."""
import json
import subprocess
import tempfile
import time
from pathlib import Path

from qualify_laptop import BINARY, ROOT, child_limits, preflight

MIB = 1024**2
BASE = dict(seconds=1, iterations=1, threads=1, memory_mib=8, file_mib=1,
            file_count=16, write_budget_mib=2, block_kib=4, queue_depth=2,
            read_percent=70, direct=False, verify=True, seed=321, adapter=0,
            resolution=[1280, 720], thermal_limit_c=70.0, intensity=10,
            recovery_seconds=1, vram_mib=8)


def ready():
    for _ in range(10):
        try:
            return preflight()
        except RuntimeError as exc:
            if 'below 60 C' not in str(exc):
                raise
            time.sleep(2)
    return preflight()


def invoke(directory, overrides, test):
    config = {**BASE, **overrides}
    job = dict(test=test, config=config, directory=str(directory))
    with tempfile.TemporaryFile(mode='w+') as out:
        with subprocess.Popen([BINARY, '--internal-worker'], stdin=subprocess.PIPE,
                              stdout=out, text=True, preexec_fn=child_limits) as child:
            try:
                child.stdin.write(json.dumps(job) + '\n')
                child.stdin.flush()
                assert child.wait(timeout=8) == 0
            finally:
                if child.poll() is None:
                    child.kill()
            out.seek(0)
            events = [json.loads(line) for line in out]
    terminals = [e for e in events if e == 'Cancelled' or
                 isinstance(e, dict) and e.keys() & {'Failed', 'Complete', 'Skipped'}]
    assert len(terminals) == 1 and terminals[0] == events[-1], events[-2:]
    return events


def main():
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    if subprocess.check_output(['stat', '-f', '-c', '%T', '/dev/shm'], text=True).strip() != 'tmpfs':
        raise RuntimeError('Requires /dev/shm backed by RAM')
    invalid = dict(seconds=0, iterations=11, threads=0, queue_depth=65,
                   working_set_kib=3, file_count=0, memory_mib=0, file_mib=0,
                   write_budget_mib=0, block_kib=6, read_percent=101,
                   intensity=0, thermal_limit_c=39, resolution=[1, 1],
                   recovery_seconds=3601, vram_mib=0)
    cases = []
    with tempfile.TemporaryDirectory(dir='/dev/shm', prefix='ft-limits-') as name:
        directory = Path(name)
        sentinel = directory / 'owned-benchmark.bin'
        sentinel.write_bytes(b'keep this unrelated file')
        identity = sentinel.stat().st_ino

        def check(label, config, expected=None, test='MixedIo'):
            events = invoke(directory, config, test)
            assert list(directory.iterdir()) == [sentinel], label
            assert sentinel.stat().st_ino == identity and sentinel.read_bytes() == b'keep this unrelated file'
            if test == 'GpuCompute':
                assert 'unavailable' in events[-1].get('Skipped', '').lower(), events[-1]
                assert not any('Sample' in e for e in events)
            elif expected:
                assert len(events) == 1 and expected in events[0].get('Failed', '').lower(), events[:1]
            else:
                result = events[-1]['Complete']
                samples = result['samples']
                assert samples == [e['Sample'] for e in events if 'Sample' in e]
                assert samples and all(0 <= s['write_bytes'] <= s['bytes'] for s in samples)
                written = sum(s['write_bytes'] for s in samples)
                assert 0 < written < sum(s['bytes'] for s in samples) == result['bytes']
                block = config.get('block_kib', BASE['block_kib']) * 1024
                assert int(result['metadata']['Read operations']) == (result['bytes'] - written) // block
                assert int(result['metadata']['Write operations']) == written // block
                prepared = MIB // block * block
                assert all(s['bytes'] % block == s['write_bytes'] % block == 0 for s in samples)
                assert written + prepared == result['host_write_bytes'] <= 2 * MIB
            cases.append(label)
            print('PASS', label, flush=True)

        ready()
        for key, value in invalid.items():
            check('reject ' + key, {key: value}, 'invalid')
        if max(ready().values()) >= 40:
            check('low thermal ceiling before preparation', dict(thermal_limit_c=40), 'thermal ceiling')
        for ratio, depth in [(25, 1), (50, 2), (75, 8)]:
            ready()
            check(f'mixed {ratio}% reads QD{depth}', dict(read_percent=ratio, queue_depth=depth, seed=2 if ratio == 50 else BASE["seed"]))
        for block in (12, 28, 60):
            ready()
            check(f'partial final block {block} KiB', dict(block_kib=block, read_percent=50))
        ready()
        check('missing GPU must not silently switch adapters',
              dict(adapter_key='missing-test-adapter'), test='GpuCompute')
    (ROOT/'target/worker-limits.json').write_text(json.dumps(cases, indent=2))


if __name__ == '__main__':
    main()
