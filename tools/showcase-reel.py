"""Combine rendered Gamewright films and verify picture and soundtrack duration."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

FILMS = ("wilderness", "city", "observatory")


def verify(path, count):
    streams = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries",
        "stream=codec_type,width,height,nb_frames,start_time,duration,r_frame_rate,sample_rate,channels",
        "-of", "json", path,
    ]))["streams"]
    video, = [s for s in streams if s["codec_type"] == "video"]
    audio, = [s for s in streams if s["codec_type"] == "audio"]
    if (video["width"], video["height"], video["r_frame_rate"], int(video["nb_frames"])) != (
            1280, 800, "24/1", count * 288):
        raise ValueError(f"unexpected video in {path}")
    if (audio["sample_rate"], audio["channels"]) != ("48000", 2):
        raise ValueError(f"unexpected audio in {path}")
    if any(abs(float(s["start_time"])) > 0.001 or abs(float(s["duration"]) - count * 12) > 0.001 for s in [audio, video]):
        raise ValueError(f"duration mismatch in {path}")


def assemble(folder):
    folder = folder.resolve()
    for name in FILMS:
        verify(folder / f"{name}.mp4", 1)
    # Use original PCM scores to avoid padding at AAC joins.
    # The video stream is copied without another lossy encode.
    with tempfile.TemporaryDirectory(dir=folder) as work:
        out = Path(work) / "gamewright.mp4"
        playlist = Path(work) / "films.txt"
        for name in FILMS:
            subprocess.run(["ffmpeg","-v","error","-i",folder / f"{name}.mp4",
                            "-map","0:v","-c:v","copy",Path(work) / f"{name}.mp4"],check=True)
        playlist.write_text("".join(f"file '{name}.mp4'\n" for name in FILMS))
        inputs = [part for name in FILMS for part in ("-i", f"{name}.wav")]
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "concat", "-safe", "1",
            "-i", playlist, *inputs,
            "-filter_complex", "[1:a][2:a][3:a]concat=n=3:v=0:a=1[score]",
            "-map", "0:v", "-map", "[score]", "-c:v", "copy",
            "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", out,
        ], cwd=folder, check=True)
        verify(out, 3)
        subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", out, "-f", "null", "-"],
                       check=True)
        out.replace(folder / out.name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    assemble(parser.parse_args().folder)
