#!/usr/bin/env python3
"""Drive one simulator instance against the demo mock and capture a key sequence.

The screenshot pipeline (`tools/screenshots.py`) captures ONE settled frame per scene from its
manifest. This is the hand tool beside it: boot any trigger set, send remote tokens, and take a
shot after each pause, for judging a surface that has no scene yet.

    tools/ux-drive.py --bin <sim> --out DIR --trigger detail=@tears-of-steel \
        --keys "down,down,shot,down,shot"

Nothing here reads a gitignored file and nothing touches a television or a real account.
"""
import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tests"))
import mock_jf  # noqa: E402

CATALOG = ROOT / "tests" / "demo_library" / "catalog.json"
USER, PASSWORD = "demo", "demo"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True, type=pathlib.Path)
    ap.add_argument("--out", required=True, type=pathlib.Path)
    ap.add_argument("--trigger", action="append", default=[], help="name=value, repeatable")
    ap.add_argument("--keys", default="shot", help="comma separated remote tokens; `shot` captures")
    ap.add_argument("--settle", type=float, default=8.0, help="seconds to wait after boot")
    ap.add_argument("--gap", type=float, default=0.9, help="seconds between tokens")
    a = ap.parse_args()

    by_slug = mock_jf.CatalogLibrary(CATALOG).by_slug
    srv, _lib = mock_jf.serve(0, catalog=CATALOG, hero=None)
    mock_jf.run(srv)
    port = srv.server_address[1]
    rt = pathlib.Path(tempfile.mkdtemp(prefix="butaca-ux-"))
    a.out.mkdir(parents=True, exist_ok=True)
    try:
        (rt / "butaca-stillclock").write_text("4000")
        for pair in a.trigger:
            name, _, value = pair.partition("=")
            if value.startswith("@"):
                value = by_slug[value[1:]]
            (rt / f"butaca-{name}").write_text(value)
        (rt / "butaca-jellyfin").write_text(json.dumps(
            {"url": f"http://127.0.0.1:{port}", "user": USER, "password": PASSWORD}))
        env = dict(os.environ)
        env.update({"BUTACA_RUNTIME_DIR": str(rt), "BUTACA_APP_DIR": str(ROOT / "pkg"),
                    "BUTACA_WIN": "1920x1080"})
        env.pop("BUTACA_SHOT", None)
        out = open(rt / "sim.out", "w")
        proc = subprocess.Popen([str(a.bin), "127.0.0.1", str(port)], env=env,
                                stdout=out, stderr=subprocess.STDOUT)
        time.sleep(a.settle)
        fifo = rt / "butaca-remote"
        for _ in range(40):
            if fifo.exists():
                break
            time.sleep(0.25)
        # `O_RDWR` on the FIFO, the same `exec 3<> $D/butaca-remote` the ui-sim skill insists on:
        # opening it write-only blocks until a reader arrives and closing it hands the app an EOF.
        fd = os.open(fifo, os.O_RDWR)
        try:
            for token in [t.strip() for t in a.keys.split(",") if t.strip()]:
                os.write(fd, (token + " ").encode())
                time.sleep(2.0 if token == "shot" else a.gap)
        finally:
            os.close(fd)
        time.sleep(1.5)
        proc.terminate()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
        out.close()
        shots = sorted(rt.glob("shot-*.png"))
        for shot in shots:
            shutil.copy(shot, a.out / shot.name)
        log = rt / "butaca-events.log"
        if log.exists():
            shutil.copy(log, a.out / "butaca-events.log")
        print(f"{len(shots)} shot(s) -> {a.out}")
        if srv.unknown:
            print("mock could not answer:", sorted(set(srv.unknown))[:5])
    finally:
        srv.shutdown()
        srv.server_close()
        shutil.rmtree(rt, ignore_errors=True)


if __name__ == "__main__":
    main()
