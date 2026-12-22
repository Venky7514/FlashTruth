"""Opt-in one-second Windows NVIDIA compute checks. Run after the build cools."""
import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile
import time


def temperature(name):
    output = subprocess.check_output(
        ["nvidia-smi.exe", "--query-gpu=name,temperature.gpu", "--format=csv,noheader,nounits"],
        text=True, timeout=3,
    )
    rows = [line.rsplit(",", 1) for line in output.splitlines()]
    if sum(model == name for model, _ in rows) != 1:
        raise RuntimeError("Expected exactly one NVIDIA GPU with the selected name")
    values = [int(value) for _, value in rows]
    if any(value <= 0 or value >= 200 for value in values):
        raise RuntimeError("Invalid GPU temperature")
    return max(values)


def smoke(binary, name, backend):
    config = dict(seconds=1, iterations=1, threads=1, memory_mib=8, file_mib=1,
                  write_budget_mib=1, block_kib=4, queue_depth=1, read_percent=70,
                  direct=True, verify=True, seed=305441741, adapter=0,
                  adapter_key=f"{backend}|{name}", resolution=[1280, 720],
                  intensity=10, thermal_limit_c=60.0, vram_mib=8)
    with tempfile.TemporaryDirectory() as directory, tempfile.TemporaryFile() as output:
        job = dict(test="GpuCompute", directory=directory, config=config)
        peak = temperature(name)
        if peak >= 60:
            raise RuntimeError(f"{backend} deferred at {peak} C. Start only below 60 C.")
        print(f"{backend} starting at {peak} C", flush=True)
        with subprocess.Popen([str(binary), "--internal-worker"], stdin=subprocess.PIPE,
                              stdout=output, text=True) as worker:
            try:
                worker.stdin.write(json.dumps(job) + "\n")
                worker.stdin.flush()
                deadline = time.monotonic() + 12
                while worker.poll() is None:
                    peak = max(peak, temperature(name))
                    if peak >= 60 or time.monotonic() >= deadline:
                        raise RuntimeError(f"{backend} stopped at {peak} C or wall deadline")
                    time.sleep(0.15)
            finally:
                if worker.poll() is None:
                    worker.kill()
                worker.wait()
        output.seek(0)
        events = [json.loads(line) for line in output]
        if worker.returncode or not events or "Complete" not in events[-1]:
            raise RuntimeError(f"{backend} worker failed: {events[-1:]}")
        result = events[-1]["Complete"]
        samples = result["samples"]
        if (f"{name} · {backend} ·" not in result["implementation"]
                or result["host_write_bytes"] or not samples
                or any(not math.isfinite(s["value"]) or s["value"] <= 0 for s in samples)
                or any(Path(directory).iterdir())):
            raise RuntimeError(f"{backend} output validation failed")
        readings = [s["celsius"] for entry in result["telemetry"]
                    for s in entry["temperatures"] if "(NVML)" in s["label"]]
        if not readings or not all(0 < value < 60 for value in readings):
            raise RuntimeError(f"{backend} missing or out-of-range NVML telemetry")
        print(f"{backend} passed, {len(samples)} samples, peak {max(peak, *readings)} C")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("name", help="Exact NVIDIA adapter name")
    parser.add_argument("--backend", choices=["Dx12", "Vulkan"])
    args = parser.parse_args()
    backends = [args.backend] if args.backend else ["Dx12", "Vulkan"]
    for index, backend in enumerate(backends):
        if index:
            time.sleep(5)
        try:
            smoke(args.binary.resolve(strict=True), args.name, backend)
        except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
            raise SystemExit(str(error)) from error
