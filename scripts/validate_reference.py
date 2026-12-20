#!/usr/bin/env python3
"""Opt-in development validation; no runtime dependency or separate CLI product.
Build official fio and STREAM separately. Never run alongside a compiler or stress test.
Maximum preparation writes: 12 MiB total; no measured write workload. STREAM:
3 x 64 MiB arrays, NTIMES=5, one thread. FlashTruth: 1 second per case.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time


def cool():
    deadline = time.monotonic() + 30
    while True:
        readings = []
        for path in Path('/sys/class/hwmon').glob('hwmon*/temp*_input'):
            try:
                readings.append(float(path.read_text()) / 1000)
            except (OSError, ValueError):
                pass
        if not readings or max(readings) < 78:
            return
        if time.monotonic() >= deadline:
            raise RuntimeError('Machine too hot; let it cool before reference validation')
        time.sleep(1)


def worker(binary, directory, test, **overrides):
    config = dict(seconds=1, iterations=1, threads=1, memory_mib=64,
                  working_set_kib=None, file_mib=4, file_count=4096,
                  write_budget_mib=4, block_kib=64, queue_depth=1,
                  read_percent=70, direct=True, verify=False, seed=0x1234abcd,
                  adapter=0, adapter_key=None, resolution=[1280, 720],
                  thermal_limit_c=85.0, intensity=100, recovery_seconds=1,
                  stress=False, combined=False, combined_tests=[], vram_mib=None)
    config.update(overrides)
    cool()
    # Keep stdin open until completion: EOF intentionally requests cancellation.
    with tempfile.TemporaryFile(mode='w+') as output:
        child = subprocess.Popen([str(binary), '--internal-worker'], stdin=subprocess.PIPE,
                                 stdout=output, stderr=subprocess.DEVNULL, text=True)
        try:
            child.stdin.write(json.dumps(dict(test=test, config=config, directory=str(directory))) + '\n')
            child.stdin.flush()
            child.wait(timeout=30)
            output.seek(0)
            events = [json.loads(line) for line in output]
            results = [event['Complete'] for event in events if 'Complete' in event]
            if child.returncode or not results:
                raise RuntimeError(f'{test} failed: {events[-1:]}')
            assert not list(directory.iterdir()), 'worker left temporary files'
            return results[0]
        finally:
            if child.poll() is None:
                child.kill()
            child.wait()
            child.stdin.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, default=Path('target/release/flashtruth'))
    parser.add_argument('--fio', type=Path, required=True)
    parser.add_argument('--stream', type=Path, required=True)
    parser.add_argument('--output', type=Path, default=Path('target/reference-validation.json'))
    args = parser.parse_args()
    args.binary = args.binary.resolve()
    results = {'limitations': ['Short bounded development comparison, not calibrated hardware specifications.',
        'fio and FlashTruth use independent files on the same filesystem; sequential sync QD1, 64 KiB blocks, 4 MiB range, one second, one thread; fio invalidate=0 matches FlashTruth cache retention.',
        'STREAM best copy rate counts read plus write; FlashTruth mean counts payload once. Normalize STREAM by two. Implementations and aggregation differ.']}
    with tempfile.TemporaryDirectory(prefix='flashtruth-reference-', dir=Path('target').resolve()) as root:
        root = Path(root)
        source = root / 'fio-input'
        with source.open('xb') as f:
            block = os.urandom(65536)
            for _ in range(64):
                f.write(block)
            f.flush()
            os.fsync(f.fileno())
        for direct in (True, False):
            cool()
            command = [str(args.fio), '--name=reference', f'--filename={source}', '--readonly',
                       '--allow_file_create=0', '--ioengine=sync', '--rw=read', '--bs=64k',
                       '--size=4m', '--invalidate=0', '--iodepth=1', '--numjobs=1', '--runtime=1', '--time_based=1',
                       f'--direct={int(direct)}', '--output-format=json']
            run = json.loads(subprocess.run(command, check=True, capture_output=True, text=True, timeout=15).stdout)
            job = run['jobs'][0]
            assert job['error'] == 0
            worker_dir = root / 'worker'
            worker_dir.mkdir()
            measured = worker(args.binary, worker_dir, 'SequentialRead', direct=direct)
            worker_dir.rmdir()
            reference = job['read']['bw_bytes'] / 1e6
            actual = measured['summary']['mean']
            results['direct' if direct else 'buffered'] = dict(fio_MB_s=reference,
                flashtruth_MB_s=actual, ratio=actual/reference, fio_version=run['fio version'],
                flashtruth_implementation=measured['implementation'],
                fio_bytes=job['read']['io_bytes'], flashtruth_bytes=measured['bytes'])
        cool()
        stream = subprocess.run([str(args.stream)], env={**os.environ, 'OMP_NUM_THREADS': '1'},
                                capture_output=True, text=True, check=True, timeout=15).stdout
        assert 'Solution Validates' in stream, stream
        rate = float(re.search(r'^Copy:\s+([0-9.]+)', stream, re.M)[1]) / 2000
        worker_dir = root / 'worker'
        worker_dir.mkdir()
        measured = worker(args.binary, worker_dir, 'MemoryCopy')
        worker_dir.rmdir()
        results['memory_copy'] = dict(STREAM_payload_GB_s=rate, flashtruth_payload_GB_s=measured['summary']['mean'],
                                     ratio=measured['summary']['mean']/rate, stream_output=stream)
    args.output.write_text(json.dumps(results, indent=2))
    for name in ('direct', 'buffered', 'memory_copy'):
        print(name, json.dumps({k:v for k,v in results[name].items() if k != 'stream_output'}))
    print('Recorded actual ratios; inspect methodological differences rather than asserting identical scores.')


if __name__ == '__main__':
    main()
