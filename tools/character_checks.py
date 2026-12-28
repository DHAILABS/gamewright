"""Acceptance criteria for the playable character batch. See docs/CHARACTERS.md."""
import json
import math
import re


# Each pair is an inclusive minimum and maximum. None means no upper bound.
# These are project targets. Only measurements from the current run count.
TARGETS = {
    "rendering": {"independent_rigs": (4, None), "cross_talk_frames": (0, 0)},
    "locomotion": {"plants": (100, None), "max_slide_mm": (0, 20)},
    "face": {"held_out_lines": (10, None), "p95_sync_ms": (0, 100)},
    "interaction": {"handoffs": (30, None), "max_grip_error_mm": (0, 15),
                    "ownership_errors": (0, 0)},
    "secondary": {"simulated_seconds": (120, None), "unstable_frames": (0, 0),
                  "persistent_penetrations": (0, 0)},
    "residents": {"interruptions": (30, None), "stuck_residents": (0, 0),
                  "duplicate_claims": (0, 0)},
    "direction": {"branch_runs": (12, None), "cue_errors": (0, 0),
                  "camera_collisions": (0, 0)},
    "crowd": {"visible_actors": (32, None), "measured_frames": (1800, None),
              "p95_frame_ms": (0.01, 33.34), "p99_frame_ms": (0.01, 50)},
    "tavern": {"free_play_seconds": (600, None), "replay_divergences": (0, 0),
               "successful_restores": (3, None)},
}


def foundations(run):
    """Count only tests actually executed. Cargo succeeds with an empty filter."""
    totals = {}
    for package, case, minimum in [
        ("gw-scene", "character::", 9),
        ("gw-scene", "gait::", 9),
        ("gw-scene", "agents::community::", 1),
        ("gw-scene", "direction::", 1),
        ("gw-physics", "fabric::", 3),
    ]:
        out = run(["cargo", "test", "--locked", "--offline", "--lib", "-p", package, case])
        match = re.search(rb"test result: ok\. (\d+) passed; 0 failed; 0 ignored;", out)
        if not match or int(match[1]) < minimum:
            raise ValueError(f"expected at least {minimum} passing {case} tests with none ignored")
        totals[case] = int(match[1])
    return totals


def assess(checks, reviews):
    """Derive open issues without consulting a manually entered completion flag."""
    issues = {}
    for area, targets in TARGETS.items():
        stage = checks.get("cast-" + area)
        status = (stage or {}).get("status", "missing")
        if status != "passed":
            issues[area] = [f"scenario {status}"]
            continue
        problems = []
        evidence = stage.get("evidence", {})
        for name, (low, high) in targets.items():
            value = evidence.get(name)
            continuous = name.endswith(("_ms", "_mm", "_seconds"))
            valid = type(value) is int or (continuous and type(value) is float and math.isfinite(value))
            if not valid or value < low or (high is not None and value > high):
                problems.append(f"{name}={value!r} outside target or missing")
        if area == "crowd" and not problems and evidence["p99_frame_ms"] < evidence["p95_frame_ms"]:
            problems.append("invalid frame percentiles")
        captures = stage.get("captures", {})
        if len(set(captures.values())) < 2:
            problems.append("need distinct visual checkpoints")
        motion = evidence.get("motion_sha256")
        if not isinstance(motion, str) or not re.fullmatch("[0-9a-f]{64}", motion):
            problems.append("missing motion trace digest")
        try:
            review = json.loads((reviews / f"{area}.json").read_text())
            if review["captures"] != captures or review["motion_sha256"] != motion:
                problems.append("captures or motion changed since review")
            if review["open_issues"] != []:
                problems.append("unresolved review findings")
            for field in ("normal_speed", "slow_motion", "failure_case", "reuse", "limitations"):
                if not isinstance(review[field], str) or not review[field].strip():
                    problems.append(f"missing review of {field}")
        except (OSError, ValueError, KeyError, TypeError):
            problems.append("missing or incomplete review")
        if problems:
            issues[area] = problems
    return issues
