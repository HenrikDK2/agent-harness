"""Guard the static runner prompt budget and its verification requirements."""
import json
from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[1]
# PERF: PROMPT1 — measured 4760 raw UTF-8 bytes across the three runner includes.
# This excludes host-added text and is a ceiling, not a wire/token measurement.
MAX_PROMPT_BYTES = 4760
REQUIRED = {
    "docs/agents/rules/shared.md": (
        "capture authorized supported checks with `run`; unsupported checks verbatim",
        "Record `--receipt ID` on PASS",
        "Check `log` before retries",
        "Reads never authorize execution",
        "gate on native strict checks",
    ),
    "docs/agents/rules/shared-shell.md": (
        "read instructions and files ≤400 lines fully via native reads; if unavailable, `BLOCKED <path>`",
        "Preserve `<verify-cmd>` verbatim",
        "Record evidence lost to host caps",
    ),
    "docs/agents/roles/runner.md": (
        "execute the brief verbatim; no design choices or unrequested edits",
        "Assert `pwd`, `HEAD` (input SHA), command, required inputs",
        "Never test dirty worker trees",
        "Check normal or brief-specified exit status",
        "`0 tests run` → `BLOCKED` for `runtime` only, not `compile`/`static`/`visual`/`benchmark`",
        "Use designated [warm workspace]",
        "Reuse evidence only when `bin/branch status` has `verified_sha` = `HEAD`, `verified_cmd` = exact command",
        "Test exact committed candidate to land (checkpoints ≠ combined pass)",
        "Apply existing gate to exact integration SHA",
        "require workload, metric, pass condition",
        "Assert active target workload/feature; pin base/candidate SHAs; match hardware, build, settings, warmup/cache",
        "Reject noisy/incomplete evidence",
        "Failed prerequisite/result: stop dependents; run independent steps only if allowed",
        "Report `BLOCKED` with step, result, minimal evidence",
        "Never edit tests, relax gates, hide failures or retry silently. Repeat only if briefed; keep all results",
        "Config: requested edits only. Authorized commits/merges only",
        "verify edit+check at resulting SHA. Never push",
        "`DONE <sha>` only if all required steps passed, else `BLOCKED <reason>`",
        "Name tested/resulting SHA(s), skipped optional checks and log links",
    ),
}


class RunnerPolicyTest(unittest.TestCase):
    def test_static_prompt_budget(self) -> None:
        config = (ROOT / ".opencode/opencode.jsonc").read_text(encoding="utf-8")
        # Like the installed-surface probe, strip only whole-line comments.
        system = json.loads(re.sub(r"(?m)^\s*//.*", "", config))["agents"]["runner"]["system"]
        expected = "\n".join(f"{{file:../{path}}}" for path in REQUIRED)
        self.assertEqual(system, expected, "runner must load the measured prompts in order")
        size = sum(len((ROOT / path).read_bytes()) for path in REQUIRED)
        self.assertLessEqual(size, MAX_PROMPT_BYTES, f"PROMPT1: {size} bytes exceeds budget")

    def test_verification_and_authorization(self) -> None:
        for path, requirements in REQUIRED.items():
            text = " ".join((ROOT / path).read_text(encoding="utf-8").split())
            for requirement in requirements:
                with self.subTest(path=path, requirement=requirement):
                    self.assertIn(requirement, text)


if __name__ == "__main__":
    unittest.main()
