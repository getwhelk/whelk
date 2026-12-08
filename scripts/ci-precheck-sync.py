#!/usr/bin/env python3
from __future__ import annotations

import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PATHS = ROOT / "ci" / "paths.toml"
WORKFLOW = ROOT / ".github" / "workflows" / "ci.yml"
PRECHECK = ROOT / "scripts" / "precheck.sh"
SHARED = "scripts/android-promises.sh"


def job_block(workflow: str, job: str) -> str:
    match = re.search(rf"^  {re.escape(job)}:\n(.*?)(?=^  [a-z][a-z0-9-]*:\n|\Z)", workflow, re.M | re.S)
    return match.group(1) if match else ""


def precheck_function(precheck: str, name: str) -> str:
    match = re.search(rf"{name}\(\)\s*\{{(.*?)\n\}}", precheck, re.S)
    return match.group(1) if match else ""


def shared_findings(where: str, text: str) -> list[str]:
    out = []
    if not text:
        out.append(f"{where} is missing")
    elif SHARED not in text:
        out.append(f"{where} does not call {SHARED}; it inlines the check")
    if "./gradlew" in text:
        out.append(f"{where} inlines a gradle command in place of {SHARED}")
    return out


def findings(jobs: list[str], workflow: str, precheck: str) -> list[str]:
    out = []
    selected = set(re.findall(r"(?:^|\{ |\|\| )selects ([a-z][a-z0-9-]*)", precheck, re.M))
    for job in jobs:
        if f"{job}: ${{{{ steps.select.outputs.{job} }}}}" not in workflow:
            out.append(f"the changes job of ci.yml does not output `{job}`; add `{job}: ${{{{ steps.select.outputs.{job} }}}}`")
        if f"needs.changes.outputs.{job} == 'true'" not in workflow:
            out.append(f"no ci.yml job runs on `needs.changes.outputs.{job} == 'true'`; ci/paths.toml selects a job that does not exist")
        if job not in selected:
            out.append(f"scripts/precheck.sh has no `selects {job}`, so `precheck.sh --lanes` does not mirror the {job} job")
    for job in sorted(selected - set(jobs)):
        out.append(f"scripts/precheck.sh selects `{job}`, which is not a job in ci/paths.toml")
    out += shared_findings("the android-promises job of ci.yml", job_block(workflow, "android-promises"))
    out += shared_findings("the android_promises function of precheck.sh", precheck_function(precheck, "android_promises"))
    return out


def self_test() -> int:
    failures = 0

    def expect(condition: bool, label: str) -> None:
        nonlocal failures
        print(f"  {'ok' if condition else 'WRONG'}: {label}")
        failures += 0 if condition else 1

    workflow = (
        "jobs:\n  changes:\n    outputs:\n      rust: ${{ steps.select.outputs.rust }}\n"
        "  rust:\n    if: needs.changes.outputs.rust == 'true'\n"
        "  android-promises:\n    steps:\n      - run: sh scripts/android-promises.sh\n"
    )
    precheck = "android_promises() {\n  sh scripts/android-promises.sh\n}\nselects rust && run x\n"
    expect(findings(["rust"], workflow, precheck) == [], "a matched workflow and precheck pass")
    expect(findings(["rust", "eval"], workflow, precheck) != [], "a paths.toml job with no ci.yml job is caught")
    expect(findings(["rust"], workflow, precheck.replace("selects rust", "true")) != [], "a job precheck does not select is caught")
    expect(findings(["rust"], workflow, precheck + "selects eval\n") != [], "a precheck job that paths.toml lacks is caught")
    inlined = workflow.replace("sh scripts/android-promises.sh", "cd android && ./gradlew -q :app:dependencies")
    expect(findings(["rust"], inlined, precheck) != [], "a ci.yml job that inlines gradle is caught")
    expect(findings(["rust"], workflow, "selects rust\n") != [], "a precheck with no android_promises is caught")
    real = findings(list(tomllib.loads(PATHS.read_text())), WORKFLOW.read_text(), PRECHECK.read_text())
    expect(real == [], f"the real tree is in sync {real}")
    if failures:
        print(f"==> {failures} self-test case(s) failed.")
        return 1
    print("ci-precheck-sync self-test clean")
    return 0


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    found = findings(list(tomllib.loads(PATHS.read_text())), WORKFLOW.read_text(), PRECHECK.read_text())
    for line in found:
        print(f"ci-precheck-sync: {line}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
