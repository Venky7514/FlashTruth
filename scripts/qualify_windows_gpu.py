"""Opt-in one-second Windows NVIDIA compute checks. Run after the build cools."""
import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile
import time


def parse_devices(output, name):
    # Use the driver's explicit NVML index. Rows can be reordered or omitted.
    devices = {}
    for line in output.splitlines():
        if not line.strip():
            continue
        index, rest = line.split(",", 1)
        model, temperature = rest.rsplit(",", 1)
        index, value = int(index), float(temperature)
        if index < 0 or index in devices or not model.strip():
            raise RuntimeError("Invalid or duplicate NVIDIA device")
        if not math.isfinite(value) or not 0 < value < 200:
            raise RuntimeError("Invalid GPU temperature")
        devices[index] = (model.strip(), value)
    selected = [index for index, (model, _) in devices.items() if model == name]
    if len(selected) != 1:
        raise RuntimeError("Expected exactly one NVIDIA GPU with the selected name")
    # Keep the thermal guard conservative even when another card is hotter.
    return selected[0], max(value for _, value in devices.values())


def temperature(name):
    output = subprocess.check_output(
        ["nvidia-smi.exe", "--query-gpu=index,name,temperature.gpu", "--format=csv,noheader,nounits"],
        text=True, timeout=3,
    )
    return parse_devices(output, name)


def telemetry_peak(telemetry, index):
    target = f"NVIDIA GPU {index} (NVML)"
    peak = 0
    found = False
    for entry in telemetry:
        for sensor in entry["temperatures"]:
            if "(NVML)" not in sensor["label"]:
                continue
            value = sensor["celsius"]
            if type(value) not in (int, float) or not 0 < value < 60:
                raise RuntimeError("Invalid or unsafe NVML temperature")
            found |= sensor["label"] == target
            peak = max(peak, value)
    if not found:
        raise RuntimeError(f"Missing telemetry for {target}")
    return peak


def smoke(binary, name, backend):
    config = dict(seconds=1, iterations=1, threads=1, memory_mib=8, file_mib=1,
                  write_budget_mib=1, block_kib=4, queue_depth=1, read_percent=70,
                  direct=True, verify=True, seed=305441741, adapter=0,
                  adapter_key=f"{backend}|{name}", resolution=[1280, 720],
                  intensity=10, thermal_limit_c=60.0, vram_mib=8)
    with tempfile.TemporaryDirectory() as directory, tempfile.TemporaryFile() as output:
        job = dict(test="GpuCompute", directory=directory, config=config)
        index, peak = temperature(name)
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
                    current, value = temperature(name)
                    if current != index:
                        raise RuntimeError("Selected NVIDIA GPU index changed during the test")
                    peak = max(peak, value)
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
        peak = max(peak, telemetry_peak(result["telemetry"], index))
        print(f"{backend} passed, {len(samples)} samples, peak {peak} C")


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
