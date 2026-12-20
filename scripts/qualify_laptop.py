#!/usr/bin/env python3
"""Opt-in Linux laptop functional qualification, never an endurance/stability test.
1 s phases, 10% duty request, 1 CPU affinity, 8 MiB RAM/VRAM, 70 C ceiling.
Writes only under fresh temporary directories, <=4 MiB per filesystem case.
Does not install software, alter drivers/power settings, or touch raw devices.
"""
import json
import math
import os
from pathlib import Path
import resource
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / 'target/release/flashtruth'
OUTPUT = ROOT / 'target/laptop-qualification.json'


def temperatures():
    values = {}
    for hw in Path('/sys/class/hwmon').glob('hwmon*'):
        try:
            name = (hw / 'name').read_text().strip()
        except OSError:
            continue
        for p in hw.glob('temp*_input'):
            try:
                value = float(p.read_text()) / 1000
                if math.isfinite(value):
                    values[f'{name}/{p.name}'] = value
            except (OSError, ValueError):
                pass
    return values


def gpu_temperature():
    try:
        output = subprocess.run(['nvidia-smi', '--query-gpu=temperature.gpu', '--format=csv,noheader,nounits'],
                                capture_output=True, text=True, timeout=2, check=True)
        return max(float(line) for line in output.stdout.splitlines())
    except (OSError, ValueError, subprocess.SubprocessError):
        return None


def battery():
    result = {}
    for d in Path('/sys/class/power_supply').iterdir():
        for k in ['type', 'status', 'capacity', 'online']:
            try:
                result[f'{d.name}/{k}'] = (d/k).read_text().strip()
            except OSError:
                pass
    return result


def preflight():
    readings = temperatures()
    gpu = gpu_temperature()
    if gpu is not None:
        readings['NVIDIA'] = gpu
    if not readings:
        raise RuntimeError('No readable thermal sensors; refusing hardware qualification')
    if max(readings.values()) >= 60:
        raise RuntimeError('Start only when all observed sensors are below 60 C')
    state = battery()
    for k, v in state.items():
        if k.endswith('/capacity') and int(v) < 50:
            raise RuntimeError('Battery below 50%; no hardware qualification')
    return readings


def child_limits():
    os.sched_setaffinity(0, {min(os.sched_getaffinity(0))})
    os.nice(10)
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def run_case(label, test, parent, driver=None, expected_adapter=None, cancel_after=None):
    before = preflight()
    config = dict(seconds=1, iterations=1, threads=1, memory_mib=8,
                  working_set_kib=None, file_mib=1, file_count=256,
                  write_budget_mib=4, block_kib=4, queue_depth=2,
                  read_percent=70, direct=True, verify=True, seed=0x1234abcd,
                  adapter=0, adapter_key=None, resolution=[1280, 720],
                  thermal_limit_c=70.0, intensity=10, recovery_seconds=1,
                  stress=False, combined=False, combined_tests=[], vram_mib=8)
    env = {**os.environ, 'LP_NUM_THREADS': '1', 'OMP_NUM_THREADS': '1', 'RAYON_NUM_THREADS': '1',
           'MESA_SHADER_CACHE_DISABLE': 'true', '__GL_SHADER_DISK_CACHE': '0'}
    if driver:
        env['VK_DRIVER_FILES'] = driver
    with tempfile.TemporaryDirectory(prefix='flashtruth-qualify-', dir=parent) as directory, tempfile.TemporaryDirectory(prefix='flashtruth-cache-', dir=parent) as cache:
        env['XDG_CACHE_HOME'] = cache
        with tempfile.TemporaryFile(mode='w+') as output, tempfile.TemporaryFile(mode='w+') as errors:
            p = subprocess.Popen([str(BINARY), '--internal-worker'], stdin=subprocess.PIPE, stdout=output,
                                 stderr=errors, text=True, env=env, preexec_fn=child_limits)
            start = time.monotonic()
            maximum = dict(before)
            cancellation = None
            guard_stop = None
            next_gpu_check = 0.
            try:
                p.stdin.write(json.dumps(dict(test=test, config=config, directory=directory)) + '\n')
                p.stdin.flush()
                while p.poll() is None:
                    elapsed = time.monotonic() - start
                    readings = temperatures()
                    if elapsed >= next_gpu_check:
                        gpu = gpu_temperature()
                        if gpu is not None:
                            readings['NVIDIA'] = gpu
                        next_gpu_check = elapsed + 1
                    for key, value in readings.items():
                        maximum[key] = max(maximum.get(key, value), value)
                    if readings and max(readings.values()) >= 70:
                        guard_stop = 'external 70 C stop'
                    if elapsed > 15:
                        guard_stop = '15 second wall deadline'
                    if (guard_stop or (cancel_after is not None and elapsed >= cancel_after)) and cancellation is None:
                        cancellation = time.monotonic()
                        try:
                            p.stdin.write('cancel\n')
                            p.stdin.flush()
                        except BrokenPipeError:
                            pass
                    if cancellation is not None and time.monotonic() - cancellation > 2:
                        p.kill()
                        guard_stop = guard_stop or 'cancel did not finish within 2 seconds'
                        break
                    time.sleep(.2)
                p.wait(timeout=3)
                output.seek(0)
                events = [json.loads(line) for line in output]
                terminals = [e for e in events if e == 'Cancelled' or any(k in e for k in ('Complete','Failed','Skipped'))]
                assert len(terminals) == 1, f'{label}: missing/duplicate terminal event, exit {p.returncode}'
                assert not list(Path(directory).iterdir()), f'{label}: leaked worker files'
                terminal = terminals[0]
                result = terminal.get('Complete') if isinstance(terminal, dict) else None
                item = dict(label=label, test=test, wall_seconds=time.monotonic()-start,
                            peak_temperatures_c=maximum, guard_stop=guard_stop, cleanup=True,
                            status='Complete' if result else terminal)
                if result:
                    assert result['samples']
                    assert result['host_write_bytes'] <= 4 * 1024**2
                    assert all(math.isfinite(s['value']) and s['value'] >= 0 for s in result['samples'])
                    if expected_adapter:
                        assert expected_adapter in result['implementation'], result['implementation']
                    item.update(implementation=result['implementation'], samples=len(result['samples']),
                                host_write_bytes=result['host_write_bytes'], limitations=result['limitations'])
                if guard_stop:
                    raise RuntimeError(f'{label}: {guard_stop}')
                if not result and cancel_after is None:
                    raise RuntimeError(f'{label}: {terminal}')
                return item
            finally:
                if p.poll() is None:
                    p.kill()
                p.wait()
                p.stdin.close()


def main():
    record = dict(temperatures_before=preflight(), cases=[])
    cases = []
    nvidia = '/usr/share/vulkan/icd.d/nvidia_icd.json'
    software = '/usr/share/vulkan/icd.d/lvp_icd.json'
    if Path(nvidia).exists():
        for test in ['GpuCompute','GpuFp16','GpuMatrix','GpuReduction','GpuBandwidth',
                     'GpuUpload','GpuDownload','GpuGraphics','VramIntegrity']:
            cases.append((f'NVIDIA {test}', test, ROOT/'target', nvidia, 'NVIDIA'))
    if Path(software).exists():
        cases.append(('Software Vulkan compute', 'GpuCompute', ROOT/'target', software, 'llvmpipe'))
    for parent, name in [(ROOT/'target','ext4'), (Path('/dev/shm'),'tmpfs')]:
        for test in ['SequentialRead','RandomRead','SequentialWrite']:
            cases.append((f'{name} {test}', test, parent, None, None))
    try:
        for args in cases:
            try:
                item = run_case(*args)
            except Exception as error:
                record['stopped_case'] = dict(label=args[0], error=str(error))
                raise
            record['cases'].append(item)
            OUTPUT.write_text(json.dumps(record, indent=2))
            print(item['label'], item['status'], f"peak {max(item['peak_temperatures_c'].values()):.1f} C", flush=True)
            time.sleep(2)
    finally:
        record['temperatures_after'] = temperatures()
        OUTPUT.write_text(json.dumps(record, indent=2))


if __name__ == '__main__':
    main()
