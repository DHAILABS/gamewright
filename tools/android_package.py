"""Build an offline development APK for a trusted Gamewright cdylib, without Gradle."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import wave
from xml.sax.saxutils import quoteattr
import zipfile

ROOT = Path(__file__).resolve().parents[1]
HOST = ROOT / "tools/android"
ABIS = {"arm64-v8a": "aarch64-linux-android", "x86_64": "x86_64-linux-android"}
MIN_API = 26
TARGET_API = 35


def run(*cmd, env=None):
    return subprocess.check_output(cmd, env=env, text=True)


def newest(folder, marker):
    candidates = [path for path in folder.glob("*") if (path / marker).is_file()
                  and re.fullmatch(r"(android-)?[0-9.]+", path.name)]
    if not candidates:
        raise ValueError(f"Missing {marker} under {folder}")
    return max(candidates, key=lambda p: tuple(map(int, re.findall(r"\d+", p.name))))


def java_path():
    # Both javac and the SDK scripts need the same JDK.
    if os.environ.get("JAVA_HOME"):
        home = Path(os.environ["JAVA_HOME"])
    elif shutil.which("javac"):
        return
    else:
        roots = [Path.home() / ".local/jdks", Path.home() / ".jdks"]
        versions = [p for root in roots for p in root.glob("*/bin/javac")]
        if not versions:
            raise ValueError("Install a JDK and set JAVA_HOME")
        home = max(versions, key=lambda p: p.stat().st_mtime).parents[1]
        os.environ["JAVA_HOME"] = str(home)
    os.environ["PATH"] = str(home / "bin") + os.pathsep + os.environ.get("PATH", "")


def toolchain():
    sdk = Path(os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT") or Path.home() / "Android/Sdk")
    suffix = ".exe" if os.name == "nt" else ""
    build = newest(sdk / "build-tools", "aapt2" + suffix)
    platform = newest(sdk / "platforms", "android.jar")
    if int(platform.name.split("-")[1].split(".")[0]) < TARGET_API:
        raise ValueError(f"Install Android platform {TARGET_API} or later")
    ndk = os.environ.get("ANDROID_NDK_HOME") or os.environ.get("ANDROID_NDK_ROOT")
    ndk = Path(ndk) if ndk else newest(sdk / "ndk", "source.properties")
    system = {"linux": "linux", "darwin": "darwin", "win32": "windows"}[sys.platform]
    return build, platform / "android.jar", ndk / f"toolchains/llvm/prebuilt/{system}-x86_64/bin"


def cargo_env(tools, triple, manifest):
    env = os.environ.copy()
    linker = tools / (triple + str(MIN_API) + "-clang" + (".cmd" if os.name == "nt" else ""))
    if not linker.is_file():
        raise ValueError(f"Missing Android linker {linker}. Check ANDROID_NDK_HOME")
    env["CARGO_TARGET_" + triple.upper().replace("-", "_") + "_LINKER"] = str(linker)
    # Preserve caller flags, including individual paths containing spaces.
    flags = env.get("CARGO_ENCODED_RUSTFLAGS", "\x1f".join(env.get("RUSTFLAGS", "").split()))
    extra = ["-Clink-arg=-Wl,-z,max-page-size=16384", "-Cstrip=symbols"]
    for path, label in [(Path.home(), "home"), (ROOT, "gamewright"), (manifest.parent, "game"),
                        (Path(env.get("CARGO_HOME", Path.home()/".cargo")), "cargo")]:
        extra.append(f"--remap-path-prefix={path.resolve()}={label}")
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(([flags] if flags else []) + extra)
    return env


def native(manifest, example, abi, tools):
    triple = ABIS[abi]
    cmd = [os.environ.get("CARGO", "cargo"), "build", "--locked", "--release", "--target", triple,
           "--manifest-path", manifest, "--message-format=json-render-diagnostics"]
    cmd.extend(["--example", example] if example else ["--lib"])
    files = []
    for line in run(*cmd, env=cargo_env(tools, triple, manifest)).splitlines():
        item = json.loads(line)
        if item["reason"] == "compiler-artifact" and Path(item["manifest_path"]).resolve() == manifest:
            files.extend(Path(f) for f in item["filenames"] if f.endswith(".so"))
    if len(files) != 1:
        raise ValueError("Expected one Rust cdylib. Check crate-type in Cargo.toml")
    path = files[0]
    symbols = run(tools / "llvm-readelf", "--dyn-syms", "--wide", path)
    if not any(line.endswith(" Java_dev_gamewright_Player_draw") and " UND " not in line
               for line in symbols.splitlines()):
        raise ValueError("Missing Android entry point. Call gw_web::export!(YourGame) in the cdylib")
    return path


def manifest_text(app, title):
    if not re.fullmatch(r"[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+", app) or len(app) > 150:
        raise ValueError("Use a lowercase dotted application ID, for example dev.gamewright.vault")
    if not title.strip() or title.startswith(("@", "?")) or len(title) > 80:
        raise ValueError("Choose a short launcher title")
    return f"""<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    package="{app}" android:versionCode="1" android:versionName="0.1">
    <uses-sdk android:minSdkVersion="{MIN_API}" android:targetSdkVersion="{TARGET_API}"/>
    <uses-feature android:glEsVersion="0x00030000" android:required="true"/>
    <application android:label={quoteattr(title)} android:icon="@drawable/icon"
        android:allowBackup="false" android:extractNativeLibs="true"
        android:theme="@android:style/Theme.Material.NoActionBar.Fullscreen">
        <activity android:name="dev.gamewright.Player" android:exported="true"
            android:configChanges="orientation|keyboardHidden|screenSize|smallestScreenSize|screenLayout|uiMode">
            <intent-filter>
                <action android:name="android.intent.action.MAIN"/>
                <category android:name="android.intent.category.LAUNCHER"/>
            </intent-filter>
        </activity>
    </application>
</manifest>"""


def chime(notes):
    rate = 24000
    for i in range(int(rate * (0.85 + 0.115 * len(notes)))):
        sample = 0.
        for j, hz in enumerate(notes):
            t = i / rate - j * 0.115
            if t >= 0:
                sample += math.sin(math.tau * hz * t) * min(1., 85*t) * math.exp(-6.5*t)
        yield struct.pack("<h", round(7000 * sample))


def sound(tmp, notes):
    path = tmp / "tone.wav"
    with wave.open(str(path), "wb") as audio:
        audio.setparams((1, 2, 24000, 0, "NONE", "NONE"))
        audio.writeframes(b"".join(chime(notes)))
    return path.read_bytes()


def debug_key():
    # Use the conventional development certificate. Never select release keys.
    key = Path.home() / ".android/debug.keystore"
    if not key.exists():
        key.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        run("keytool", "-genkeypair", "-keystore", key, "-storepass", "android",
            "-alias", "androiddebugkey", "-keypass", "android", "-keyalg", "RSA", "-keysize", "2048",
            "-validity", "10000", "-dname", "CN=Android Debug,O=Android,C=US")
    return key


def credits(project, abis):
    # The SDK already inventories the starter dependency tree. Group duplicate
    # notice text to keep even a single-ABI download small.
    from starter_package import notices
    texts = {}
    for abi in abis:
        entries, files, _ = notices(project, ABIS[abi])
        for item in entries:
            package = f'{item["name"]} {item["version"]} ({item["license"]})'
            for name in item["texts"]:
                texts.setdefault(files[name], set()).add(package)
    lines = [b"Gamewright Android dependency notices"]
    for text, names in sorted(texts.items()):
        lines.append("\n".join(sorted(names)).encode() + b"\n\n" + text)
    return b"\n\n".join(lines)


def build(args, tmp):
    manifest = args.manifest.resolve(strict=True)
    if manifest.name != "Cargo.toml":
        raise ValueError("Expected a path to Cargo.toml")
    label = args.label or args.example or manifest.parent.name
    slug = re.sub("[^a-z0-9]", "_", label.lower()).strip("_")
    app = args.id or ("dev.gamewright.game_" + slug)
    xml = tmp / "AndroidManifest.xml"
    xml.write_text(manifest_text(app, label), encoding="utf-8")
    java_path()
    sdk, jar, tools = toolchain()
    abis = list(ABIS) if args.abi == "both" else [args.abi]
    native_libs = {abi: native(manifest, args.example, abi, tools) for abi in abis}

    classes = tmp / "classes"
    classes.mkdir()
    run("javac", "-encoding", "UTF-8", "--release", "8", "-Xlint:-options", "-classpath", jar,
        "-d", classes, HOST / "Player.java")
    script = ".bat" if os.name == "nt" else ""
    run(sdk / ("d8" + script), "--release", "--min-api", str(MIN_API), "--lib", jar,
        "--output", tmp, *sorted(classes.rglob("*.class")))
    resources = tmp / "resources.zip"
    raw, aligned, signed = [tmp / name for name in ["raw.apk", "aligned.apk", "game.apk"]]
    run(sdk / "aapt2", "compile", "--dir", HOST / "res", "-o", resources)
    run(sdk / "aapt2", "link", "-I", jar, "--manifest", xml, "-o", raw, resources)
    with zipfile.ZipFile(raw, "a", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as package:
        def add(name, data, store=False):
            info = zipfile.ZipInfo(name)
            package.writestr(info, data, compress_type=zipfile.ZIP_STORED if store else zipfile.ZIP_DEFLATED)
        add("classes.dex", (tmp / "classes.dex").read_bytes())
        add("assets/notices.txt", credits(manifest.parent, abis))
        for abi, path in native_libs.items():
            add(f"lib/{abi}/libgame.so", path.read_bytes())
        for name, notes in [("pickup", [587.33, 880, 1174.66]), ("win", [392, 493.88, 587.33, 784, 987.77])]:
            add(f"assets/{name}.wav", sound(tmp, notes), True)
    run(sdk / "zipalign", "-f", "4", raw, aligned)
    signer = sdk / ("apksigner" + script)
    run(signer, "sign", "--ks", debug_key(), "--ks-key-alias", "androiddebugkey",
        "--ks-pass", "pass:android", "--key-pass", "pass:android", "--out", signed, aligned)
    run(signer, "verify", signed)
    run(sdk / "zipalign", "-c", "4", signed)
    data = signed.read_bytes()
    with args.output.open("xb") as out:
        out.write(data)
    return dict(version=1, output=str(args.output), application=app, abis=abis, bytes=len(data),
                sha256=hashlib.sha256(data).hexdigest(), signing="debug")


def main():
    parser = argparse.ArgumentParser(prog="gw android", description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--example")
    parser.add_argument("--id", help="Android application ID")
    parser.add_argument("--label", help="launcher title")
    parser.add_argument("--abi", choices=["both", *ABIS], default="both")
    args = parser.parse_args()
    if args.output.suffix.lower() != ".apk" or args.output.exists() or not args.output.parent.is_dir():
        parser.error("choose a new .apk file in an existing directory")
    try:
        with tempfile.TemporaryDirectory(prefix="gw-android-") as folder:
            print(json.dumps(build(args, Path(folder))))
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"gw android: {error}\n")


if __name__ == "__main__":
    main()
