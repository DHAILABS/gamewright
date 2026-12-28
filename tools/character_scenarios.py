"""Reproducible native character scenarios. Never write a human review here."""

import hashlib
import json
import math


def read(path):
    return json.loads(path.read_bytes())


def trace(path):
    if path.stat().st_size < 10:
        raise ValueError("empty motion recording")
    return hashlib.sha256(path.read_bytes()).hexdigest()


def rendering(rows):
    expected = [[120, 369, 555, 705], [369, 120, 555, 705]]
    if len(rows) != 8:
        raise ValueError("incomplete solo comparison")
    failed = set()
    for index, (round_, actor, pose, mismatch, changed) in enumerate(rows):
        if (round_, actor) != divmod(index, 4) or pose != expected[round_][actor]:
            raise ValueError("wrong pose schedule")
        if mismatch or (changed > 0) != (round_ == 1 and actor < 2):
            failed.add(round_)
    return dict(independent_rigs=4, cross_talk_frames=len(failed))


def crowd(samples, cameras, device):
    if (
        len(samples) != len(cameras)
        or len(samples) < 1832
        or not device["profiled"]
        or not device["peak_kib"]
        or device["output"] != [1280, 720]
    ):
        raise ValueError("incomplete Economy crowd measurement")
    if not any(s in device["adapter"] for s in ("REMBRANDT", "680M")):
        raise ValueError("run on reference Radeon 680M")
    if any(
        len(frame) != 3 or any(not math.isfinite(t) or t <= 0 for t in frame)
        for frame in samples[32:]
    ):
        raise ValueError("invalid frame measurement")
    if any(row[0] != 2 * (i + 1) or len(row[5]) != 32 for i, row in enumerate(cameras)):
        raise ValueError("missing character samples")
    if any(len({tuple(row[5][i]) for row in cameras[32:]}) < 10 for i in range(32)):
        raise ValueError("frozen animation")
    report = dict(
        measured_frames=len(samples) - 32,
        visible_actors=min(row[3] for row in cameras[32:]),
        warmup=32,
        **device,
    )
    for metric, values in zip(("frame", "gpu", "cpu_submit"), zip(*samples[32:])):
        ordered = sorted(values)
        for percentile in (50, 95, 99):
            report[f"p{percentile}_{metric}_ms"] = ordered[
                math.ceil(len(ordered) * percentile / 100) - 1
            ]
    return report


def coverage(frames, report):
    if len(frames) != report["measured_frames"] + report["warmup"]:
        raise ValueError("incomplete pixel coverage recording")
    measured = frames[report["warmup"] :]
    for frame in measured:
        unique = {tuple(key) for key, _ in frame}
        if (
            len(unique) != len(frame)
            or not frame
            or (0, 0, 0) in unique
            or len(frame) > 32
            or any(type(n) is not int or n < 1 for _, n in frame)
        ):
            raise ValueError("invalid palette labels")
    report["projected_centres"] = report["visible_actors"]
    report["visible_actors"] = min(map(len, measured))
    report["min_actor_pixels"] = min(n for row in measured for _, n in row)
    report["frames_with_occluded_actors"] = sum(len(row) < 32 for row in measured)
    return report


def contacts(intervals, motion):
    # The saved schedule is independent of the runtime grounded flags.
    samples = {(actor, tick): flags for actor, tick, flags, _ in motion}
    if len(intervals) < 100:
        raise ValueError("missing contact annotations")
    for actor, foot, start, end in intervals:
        for tick in range(start, end + 1):
            if not samples[actor, tick][foot]:
                raise ValueError(f"lost plant, actor {actor} foot {foot} tick {tick}")
    return len(intervals)


def register(check, run, verify_png, root, out):
    viewer = root / "tools/world-viewer"
    binary = viewer / "target/debug/examples"
    fixtures = root / "games/tavern"
    audit = out / "simulation"
    film = fixtures / "film.sh"

    def build():
        out.mkdir(parents=True, exist_ok=False)
        run(
            [
                "cargo",
                "build",
                "--config",
                "profile.dev.package.world-viewer.opt-level=2",
                "-j2",
                "--offline",
                "--locked",
                "--manifest-path",
                viewer / "Cargo.toml",
                "--example",
                "tavern",
                "--example",
                "ensemble",
            ],
            CARGO_INCREMENTAL="0",
            timeout=1500,
        )
        return {"artifacts": str(out.relative_to(root)), "viewer_opt_level": 2}

    check("cast-build", build)

    def ensemble():
        folder = out / "ensemble"
        run([binary / "ensemble", folder])
        for name in ["group0", "absent", "group1"]:
            verify_png(folder / (name + ".png"), (1120, 630))
        path = folder / "rendering.trace"
        return dict(motion_sha256=trace(path), **rendering(read(path)))

    check("cast-rendering", ensemble, ["cast-build"])

    def bench():
        folder = out / "crowd"
        run([binary / "tavern", "--benchmark", "--frames", "1832", "--output", folder])
        for k in [0, 1831]:
            verify_png(folder / f"frame-{k:04}.png", (1280, 720))
        motion = folder / "camera.trace"
        report = crowd(
            read(folder / "timing.json"), read(motion), read(folder / "device.json")
        )
        # Keep the blocking readback of the ID pass out of the performance data.
        labels = out / "coverage"
        run(
            [
                binary / "tavern",
                "--benchmark",
                "--coverage",
                "--frames",
                "1832",
                "--output",
                labels,
            ],
            timeout=1200,
        )
        if trace(motion) != trace(labels / "camera.trace"):
            raise ValueError("timed run and ID pass differ")
        for k in [0, 1831]:
            dest = out / f"rig-ids-{k:04}.png"
            dest.hardlink_to(labels / f"frame-{k:04}.png")
            verify_png(dest, (1280, 720))
        return dict(
            motion_sha256=trace(motion),
            coverage_sha256=trace(labels / "coverage.json"),
            **coverage(read(labels / "coverage.json"), report),
        )

    check("cast-crowd", bench, ["cast-build"])
    check(
        "cast-simulation",
        lambda: run([binary / "tavern", "--audit", "--output", audit]),
        ["cast-build"],
    )
    check(
        "cast-window",
        lambda: run(
            [
                binary / "tavern",
                "--window-test",
                "--width",
                "768",
                "--height",
                "432",
                "--output",
                out / "window",
            ]
        ),
        ["cast-build"],
    )

    def angles():
        for name, flags in (("front", []), ("reverse", ["--alternate"])):
            run(["bash", film, out / name, "960", "540", "600", *flags], timeout=1200)
            if len(read(out / name / "camera.trace")) != 600:
                raise ValueError("short take")

    check("cast-angles", angles, ["cast-build"])

    def scenario(area, frames):
        path = audit / (area + ".trace")
        report = read(audit / (area + ".json"))
        if area == "locomotion":
            report["annotated_intervals"] = contacts(
                read(fixtures / "contacts.json"), read(path)
            )
        if area == "face" and (
            report["closures_and_releases"] < 2 or report["vowels"] < 10
        ):
            raise ValueError("missing phoneme marks")
        for angle, frame in zip(("front", "front", "reverse"), frames):
            p = out / angle / f"frame-{frame:04}.png"
            dest = out / f"{area}-{angle}-{frame}.png"
            dest.hardlink_to(p)
            verify_png(dest, (960, 540))
        return dict(motion_sha256=trace(path), **report)

    for area, frames in {
        "face": [60, 90, 120],
        "interaction": [180, 210, 180],
        "residents": [240, 270, 270],
        "direction": [90, 240, 330],
        "locomotion": [450, 540, 510],
        "secondary": [450, 570, 480],
    }.items():
        check(
            "cast-" + area,
            lambda a=area, f=frames: scenario(a, f),
            ["cast-simulation", "cast-angles"],
        )

    def player():
        folder = out / "player"
        report = read(audit / "tavern.json")
        if (
            report["compared_ticks"] != 36000
            or report["crossings"] < 4
            or not report["deliveries"]
        ):
            raise ValueError("incomplete player route")
        run(
            [
                "bash",
                film,
                folder,
                "640",
                "360",
                "18000",
                "--replay",
                audit / "player-inputs.json",
            ],
            timeout=3600,
        )
        cameras = read(folder / "camera.trace")
        if len(cameras) != 18000 or cameras[-1][4] != report["deliveries"]:
            raise ValueError("incomplete player capture")
        for frame in [0, 900, 17999]:
            verify_png(folder / f"frame-{frame:04}.png", (640, 360))
        return dict(motion_sha256=trace(audit / "tavern.trace"), **report)

    check("cast-tavern", player, ["cast-simulation", "cast-window"])
