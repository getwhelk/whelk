#!/usr/bin/env python3
from __future__ import annotations

import json
import subprocess
import sys

MESSAGE_CHARS = 300


def failed_tests(node: dict, found: dict[str, list[str]]) -> dict[str, list[str]]:
    if node.get("nodeType") == "Test Case" and node.get("result") == "Failed":
        name = node.get("nodeIdentifier") or node.get("name", "an unnamed test")
        messages = found.setdefault(name, [])
        for message in failure_messages(node):
            if message not in messages:
                messages.append(message)
        return found
    for child in node.get("children", []):
        failed_tests(child, found)
    return found


def failure_messages(node: dict) -> list[str]:
    messages = []
    for child in node.get("children", []):
        if child.get("nodeType") == "Failure Message":
            messages.append(child.get("name", "").strip())
        messages.extend(failure_messages(child))
    return [message for message in messages if message]


def one_line(text: str) -> str:
    flat = " ".join(text.split())
    return flat if len(flat) <= MESSAGE_CHARS else flat[: MESSAGE_CHARS - 1] + "…"


def test_lines(tests: dict) -> list[str]:
    found: dict[str, list[str]] = {}
    for node in tests.get("testNodes", []):
        failed_tests(node, found)
    lines = []
    for name, messages in found.items():
        reason = one_line(messages[0]) if messages else "the result bundle holds no failure message"
        lines.append(f"FAILED {name}: {reason}")
        lines.extend(f"E {one_line(message)}" for message in messages[1:])
    return lines


def build_lines(build: dict) -> list[str]:
    lines = []
    for issue in build.get("errors", []):
        target = issue.get("targetName")
        where = f" ({target})" if target else ""
        lines.append(f"error: {one_line(issue.get('message', ''))}{where}")
    return lines


def xcresult(kind: list[str], bundle: str) -> dict:
    out = subprocess.run(
        ["xcrun", "xcresulttool", "get", *kind, "--path", bundle, "--compact"],
        capture_output=True,
        text=True,
        check=False,
    )
    if out.returncode != 0:
        raise RuntimeError(out.stderr.strip() or f"xcresulttool exited {out.returncode}")
    return json.loads(out.stdout)


def report(bundle: str) -> list[str]:
    try:
        lines = test_lines(xcresult(["test-results", "tests"], bundle))
    except (RuntimeError, json.JSONDecodeError) as err:
        lines = [f"xcresult-failures: {bundle} has no test results ({err})."]
    if any(line.startswith("FAILED ") for line in lines):
        return lines
    try:
        errors = build_lines(xcresult(["build-results"], bundle))
    except (RuntimeError, json.JSONDecodeError) as err:
        errors = [f"xcresult-failures: {bundle} has no build results ({err})."]
    if not errors:
        errors = [f"xcresult-failures: {bundle} names no failed test and no build error. Read the xcodebuild output above."]
    return lines + errors


FIXTURE = {
    "testNodes": [
        {
            "nodeType": "Test Plan",
            "name": "Whelk",
            "result": "Failed",
            "children": [
                {
                    "nodeType": "UI test bundle",
                    "name": "WhelkUITests",
                    "result": "Failed",
                    "children": [
                        {
                            "nodeType": "Test Suite",
                            "name": "ChatResumeTests",
                            "result": "Failed",
                            "children": [
                                {
                                    "nodeType": "Test Case",
                                    "nodeIdentifier": "ChatResumeTests/goneIsNamed()",
                                    "name": "goneIsNamed()",
                                    "result": "Failed",
                                    "children": [
                                        {
                                            "nodeType": "Repetition",
                                            "name": "Repetition 1",
                                            "result": "Failed",
                                            "children": [
                                                {
                                                    "nodeType": "Failure Message",
                                                    "name": "ChatResumeTests.swift:41: XCTAssertTrue failed - the gone\nbanner is absent",
                                                }
                                            ],
                                        },
                                        {
                                            "nodeType": "Repetition",
                                            "name": "Repetition 2",
                                            "result": "Failed",
                                            "children": [
                                                {
                                                    "nodeType": "Failure Message",
                                                    "name": "ChatResumeTests.swift:41: XCTAssertTrue failed - the gone\nbanner is absent",
                                                },
                                                {"nodeType": "Failure Message", "name": "a second failure"},
                                            ],
                                        },
                                    ],
                                },
                                {
                                    "nodeType": "Test Case",
                                    "nodeIdentifier": "ChatResumeTests/resumes()",
                                    "name": "resumes()",
                                    "result": "Passed",
                                },
                                {
                                    "nodeType": "Test Case",
                                    "nodeIdentifier": "ChatResumeTests/silent()",
                                    "name": "silent()",
                                    "result": "Failed",
                                },
                            ],
                        }
                    ],
                }
            ],
        }
    ]
}


def self_test() -> int:
    failures = 0

    def expect(condition: bool, label: str) -> None:
        nonlocal failures
        print(f"  {'ok' if condition else 'WRONG'}: {label}")
        failures += 0 if condition else 1

    lines = test_lines(FIXTURE)
    expect(
        lines[0] == "FAILED ChatResumeTests/goneIsNamed(): ChatResumeTests.swift:41: XCTAssertTrue failed - the gone banner is absent",
        "a failed test is named with its first message on one line",
    )
    expect(lines[1] == "E a second failure", "a second message follows as an E line")
    expect(lines.count("E ChatResumeTests.swift:41: XCTAssertTrue failed - the gone banner is absent") == 0, "a message that repeats on retry is shown once")
    expect(not any("resumes()" in line for line in lines), "a passed test is not named")
    expect(lines[-1] == "FAILED ChatResumeTests/silent(): the result bundle holds no failure message", "a failed test with no message is still named")
    expect(test_lines({"testNodes": []}) == [], "a bundle with no tests names no failure")
    expect(
        build_lines({"errors": [{"message": "cannot find 'x' in scope", "targetName": "Whelk"}]}) == ["error: cannot find 'x' in scope (Whelk)"],
        "a build error is an error: line with its target",
    )
    expect(len(one_line("x" * 1000)) == MESSAGE_CHARS, "a long message is cut")

    # report() decides when to read the build results. Drive it with a stubbed
    # xcresult so the three branches are held: a failed test, build errors only,
    # and no failure.
    real_xcresult = globals()["xcresult"]

    def stub(tests, build):
        def fake(kind, _bundle):
            return tests if kind[0] == "test-results" else build
        return fake

    no_failure = {"testNodes": []}
    build_error = {"errors": [{"message": "boom", "targetName": "Whelk"}]}
    try:
        globals()["xcresult"] = stub(FIXTURE, build_error)
        failed = report("stub")
        expect(any(line.startswith("FAILED ") for line in failed),
               "report() names a failed test")
        expect(not any(line.startswith("error: ") for line in failed),
               "report() with a failed test does not read the build results")

        globals()["xcresult"] = stub(no_failure, build_error)
        built = report("stub")
        expect(built == ["error: boom (Whelk)"],
               "report() reads the build results when no test failed")

        globals()["xcresult"] = stub(no_failure, {"errors": []})
        clean = report("stub")
        expect(clean == [] or any("no build error" in line for line in clean),
               "report() says so when nothing failed")
    finally:
        globals()["xcresult"] = real_xcresult

    return 1 if failures else 0


def main() -> int:
    if "--self-test" in sys.argv:
        print("==> xcresult-failures self-test")
        return self_test()
    if len(sys.argv) != 2:
        print("usage: xcresult-failures.py <bundle.xcresult> | --self-test", file=sys.stderr)
        return 2
    print(f"==> xcresult-failures: the failures in {sys.argv[1]}")
    for line in report(sys.argv[1]):
        print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
