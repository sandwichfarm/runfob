"""Offline validation of the release website's cross-check with runfob plan."""
import copy
import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("check_plans", Path(__file__).with_name("check_plans.py"))
planner = importlib.util.module_from_spec(spec)
spec.loader.exec_module(planner)


class PlanChecks(unittest.TestCase):
    def setUp(self):
        names = ("worker", "node", "python", "rust", "native")
        self.manifest = {
            "version": "8.0.0",
            "components": [{"id": name, "version": name + "-1", "bytes": 45} for name in names],
        }
        self.catalog = {
            "version": 1, "releaseVersion": "8.0.0", "runnerVersion": "worker-1",
            "toolkitVersions": {name: name + "-1" for name in names[1:]}, "plans": [],
        }
        for tools, mode, workers in planner.choices():
            csv = ",".join(tools) or "none"
            self.catalog["plans"].append({
                "tools": list(tools), "delivery": mode, "workers": workers,
                "command": f"runfob setup --tools {csv} --delivery {mode} --workers {workers}",
                "onUsbBytes": 123, "downloadPerBootBytes": 45 * (len(tools) + 1) if mode == "download" else 0,
            })
        self.observed = []

    def preview(self, options):
        self.observed.append(tuple(options))
        return f"Worker limit  {options[-1]}\n1 MiB on USB or image (123 bytes minimum)\n"

    def test_all_128_combinations_include_empty_and_full_toolsets(self):
        self.assertEqual(planner.verify(self.catalog, self.manifest, self.preview), 128)
        self.assertEqual(len(set(self.observed)), 128)
        self.assertIn(("--tools", "none", "--delivery", "download", "--workers", "2"), self.observed)
        self.assertIn(("--tools", "node,python,rust,native", "--delivery", "preload", "--workers", "auto"),
                      self.observed)

    def test_stale_versions_missing_or_duplicate_choices_fail(self):
        for key in ["version", "releaseVersion", "runnerVersion", "toolkitVersions"]:
            with self.assertRaises(ValueError):
                planner.verify(dict(self.catalog, **{key: None}), self.manifest, self.preview)
        for last in [[], [self.catalog["plans"][0]]]:
            catalog = dict(self.catalog, plans=self.catalog["plans"][:-1] + last)
            with self.assertRaises(ValueError):
                planner.verify(catalog, self.manifest, self.preview)

    def test_wrong_bytes_or_unexpected_output_block_publication(self):
        for key in ["onUsbBytes", "downloadPerBootBytes"]:
            changed = copy.deepcopy(self.catalog)
            changed["plans"][0][key] += 1
            with self.assertRaises(ValueError):
                planner.verify(changed, self.manifest, self.preview)
        with self.assertRaises(ValueError):
            planner.verify(self.catalog, self.manifest, lambda options: "(123 bytes minimum)")

    def test_untrusted_commands_and_unknown_flags_never_reach_the_preview(self):
        for field in ("tools", "command", "workers", "delivery"):
            changed = copy.deepcopy(self.catalog)
            changed["plans"][0][field] = ["rogue"] if field == "tools" else "--output"
            with self.assertRaises(ValueError):
                planner.verify(changed, self.manifest, self.preview)
        self.assertEqual(self.observed, [])
