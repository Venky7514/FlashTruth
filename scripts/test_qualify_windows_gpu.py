"""Hardware-independent checks for the Windows GPU qualification guard."""
import unittest
from unittest.mock import patch

import qualify_windows_gpu as gpu


def reading(index, value):
    return {"label": f"NVIDIA GPU {index} (NVML)", "celsius": value}


class QualificationTests(unittest.TestCase):
    def test_decimal_and_reordered_rows(self):
        output = "2, Selected, 57.31\r\n0, Other, 59.9\r\n"
        self.assertEqual(gpu.parse_devices(output, "Selected"), (2, 59.9))

    def test_integer_and_comma_in_name(self):
        self.assertEqual(gpu.parse_devices("0, Card, Rev B, 57", "Card, Rev B"), (0, 57))

    def test_invalid_inputs(self):
        for line in ("", "0, Other, 55", "0, GPU, 48\n1, GPU, 50",
                     "0, GPU, 51\n0, Other, 45", "-1, GPU, 50", "truncated",
                     "0, GPU, N/A", "0, GPU, nan", "0, GPU, inf", "0, GPU, 0",
                     "0, GPU, 200", "0, GPU, -0.1"):
            with self.subTest(line=line), self.assertRaises((RuntimeError, ValueError)):
                gpu.parse_devices(line, "GPU")

    def test_other_gpu_cannot_supply_missing_temperature(self):
        for sensors in ([], [reading(1, 52)], [reading(10, 53)], [reading(0, None)]):
            with self.subTest(sensors=sensors), self.assertRaises(RuntimeError):
                gpu.telemetry_peak([{"temperatures": sensors}], 0)

    def test_all_sensors_must_be_safe(self):
        for bad in (0, True, None, float("nan"), 60, 61):
            with self.subTest(value=bad), self.assertRaises(RuntimeError):
                gpu.telemetry_peak([{"temperatures": [reading(0, 55), reading(1, bad)]}], 0)
        self.assertEqual(gpu.telemetry_peak([
            {"temperatures": [reading(1, 56), reading(0, 57)]},
            {"temperatures": [reading(1, 58)]}], 0), 58)

    def test_ceiling_blocks_worker_before_launch(self):
        with patch.object(gpu.subprocess, "check_output", return_value="0, GPU, 59.9\n1, Other, 60.0"), \
                patch.object(gpu.subprocess, "Popen") as worker:
            with self.assertRaisesRegex(RuntimeError, "deferred"):
                gpu.smoke("unused", "GPU", "Vulkan")
            worker.assert_not_called()

    def test_device_change_stops_worker(self):
        with patch.object(gpu, "temperature", side_effect=[(0, 54), (1, 53)]), \
                patch.object(gpu.subprocess, "Popen") as process:
            worker = process.return_value.__enter__.return_value
            worker.poll.return_value = None
            with self.assertRaisesRegex(RuntimeError, "index changed"):
                gpu.smoke("unused", "GPU", "Dx12")
            worker.kill.assert_called_once()
            worker.wait.assert_called_once()


if __name__ == "__main__":
    unittest.main()
