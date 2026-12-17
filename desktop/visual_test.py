"""Exercise two GPUI clients on a private loopback board. No screen recording."""
from pathlib import Path
import hashlib
import json
import os
import secrets
import subprocess
import tempfile
import time
import urllib.request


ROOT = Path(__file__).resolve().parent
SERVER = ROOT.parent / "server/target/debug/pink-board-server"
CLIENT = ROOT / "target/debug/pink-board-desktop"


def wait_for_frames(folder, clients, step):
    paths = [folder / f"{proc.pid}-{step}.png" for proc in clients]
    deadline = time.monotonic() + 25
    while time.monotonic() < deadline:
        if any(proc.poll() is not None for proc in clients):
            raise RuntimeError("A client exited unexpectedly")
        if all(p.exists() and p.read_bytes().endswith(b"IEND\xaeB\x60\x82") for p in paths):
            hashes = {hashlib.sha256(p.read_bytes()).hexdigest() for p in paths}
            assert len(hashes) == 1, f"Clients disagree on frame: {step}"
            digest = hashes.pop()
            print(step, [p.name for p in paths], digest[:12], flush=True)
            return digest
        time.sleep(0.05)
    raise TimeoutError(f"Missing {step} in {folder}")


def check_height(folder):
    """Inspect native frame traces without screens or real task data."""
    token = secrets.token_hex(32)
    env = {k: v for k, v in os.environ.items() if not k.startswith("PINK_BOARD_")}
    env.update(PINK_BOARD_TOKEN=token, PINK_BOARD_BIND="127.0.0.1:0", PINK_BOARD_TEST_FRAMES="1",
               PINK_BOARD_TEST_HEIGHT_TRACE="1")
    server = subprocess.Popen([SERVER], cwd=folder, env=env, text=True, stderr=subprocess.PIPE)
    apps = []
    try:
        address = server.stderr.readline().strip().split()[-1]
        assert address.startswith("127.0.0.1:")
        origin = "http://" + address
        env.update(PINK_BOARD_URL=origin)

        def publish(n, long=False, progress_offset=0):
            summary = (
                "Check task layout from different work areas after a long title wraps to the next lines"
                if long else "Check task layout"
            )
            tasks = [dict(id=f"grow-{i}", content=summary, difficulty="hard",
                          progress=(i + progress_offset) % 100, completed=False) for i in range(n)]
            req = urllib.request.Request(origin + "/v1/tasks", data=json.dumps({"tasks": tasks}).encode(),
                headers={"Content-Type": "application/json", "Authorization": "Bearer " + token})
            with urllib.request.urlopen(req, timeout=5) as response:
                assert response.status == 200

        def frames(app):
            return [tuple(map(float, line.split(",")))
                    for line in (folder / f"{app.pid}-height.txt").read_text().splitlines()]

        def forget(app, count):
            (folder / f"{app.pid}-Live-{count}.png").unlink(missing_ok=True)

        app = subprocess.Popen([CLIENT], cwd=folder, env=dict(env, PINK_BOARD_TEST_REDUCE_MOTION="0"))
        apps.append(app)
        wait_for_frames(folder, [app], "Live-0")
        publish(7)
        wait_for_frames(folder, [app], "Live-7")
        grew = frames(app)
        assert len(grew) >= 4 and grew[0][2] < grew[-1][2] == grew[-1][3], grew
        assert len({row[:2] for row in grew}) == 1, "Window drifted from its native bottom-right anchor"

        forget(app, 7)
        publish(7, progress_offset=20)
        wait_for_frames(folder, [app], "Live-7")
        assert frames(app) == grew, "Progress-only updates moved the window"

        forget(app, 7)
        publish(7, long=True)
        wait_for_frames(folder, [app], "Live-7")
        assert frames(app)[-1][2] > grew[-1][2], "Wrapped titles did not change measured row height"

        publish(50)
        wait_for_frames(folder, [app], "Live-50")
        limited = frames(app)[-1]
        assert abs(limited[1] + limited[2] + 8 - limited[4]) < 2, limited

        after_cap = len(frames(app))
        publish(1)
        time.sleep(0.065)
        publish(4)
        wait_for_frames(folder, [app], "Live-4")
        retargeted = frames(app)
        assert any(row[3] < retargeted[-1][3] for row in retargeted[after_cap:])
        assert retargeted[-1][2] == retargeted[-1][3] < limited[2], retargeted[-1]

        forget(app, 0)
        publish(0)
        wait_for_frames(folder, [app], "Live-0")
        final = frames(app)
        assert final[-1][2] == final[-1][3] == 144.
        assert len({row[:2] for row in final}) == 1

        reduced = subprocess.Popen([CLIENT], cwd=folder, env=dict(env, PINK_BOARD_TEST_REDUCE_MOTION="1"))
        apps.append(reduced)
        wait_for_frames(folder, [reduced], "Live-0")
        publish(7)
        wait_for_frames(folder, [reduced], "Live-7")
        jumps = frames(reduced)
        assert len(jumps) == 1 and jumps[0][2] == jumps[0][3], jumps
        print("Height: measured wrapping, eased growth/shrink, work-area cap, rapid retarget, fixed anchor and Reduce Motion verified", flush=True)
    finally:
        for proc in [*apps, server]:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=5)


def check_placement(folder):
    """Verify lower-right positioning, AppKit window levels and durable toggles."""
    home = folder / "placement"
    home.mkdir()
    env = {k: v for k, v in os.environ.items() if not k.startswith("PINK_BOARD_")}
    env.update(PINK_BOARD_TEST_HOME=str(home), PINK_BOARD_TEST_FRAMES="1")
    preference = home / "Library/Application Support/Pink Board/always-on-top"
    for before, after in [("on", "off"), ("off", "on"), ("on", None)]:
        run = dict(env, PINK_BOARD_EXPECT_TOPMOST=before)
        if after:
            run["PINK_BOARD_FIXTURE_TOGGLE_TOPMOST"] = "1"
        proc = subprocess.Popen([CLIENT], cwd=folder, env=run)
        try:
            wait_for_frames(folder, [proc], "Setup-0")
            if after:
                proof = folder / f"{proc.pid}-topmost-verified"
                deadline = time.monotonic() + 5
                while not proof.exists() and proc.poll() is None and time.monotonic() < deadline:
                    time.sleep(0.05)
                assert proof.exists(), "Keyboard switch did not change the actual AppKit window level"
                assert preference.read_text().strip() == after
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=3)
    assert not (preference.parent / "server").exists()
    print("Placement: bottom-right, no focus on open, topmost levels on/off and restart verified", flush=True)


def check_settings(folder):
    """Drive native fields and Return against an isolated server and test Keychain service."""
    env = {k: v for k, v in os.environ.items() if not k.startswith("PINK_BOARD_")}
    env.update(PINK_BOARD_TEST_HOME=str(folder), PINK_BOARD_TEST_FRAMES="1")
    server = subprocess.Popen([SERVER], cwd=folder, text=True, stderr=subprocess.PIPE,
        env=dict(env, PINK_BOARD_BIND="127.0.0.1:0", PINK_BOARD_TOKEN="local-test-only"))
    clients = []
    account = None
    def keychain(action, origin):
        return subprocess.run(["security", action + "-generic-password", "-s",
            "app.pinkboard.desktop.fixture", "-a", origin], stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL).returncode
    try:
        address = server.stderr.readline().strip().split()[-1]
        assert address.startswith("127.0.0.1:")
        origin = "http://" + address
        assert keychain("find", origin) == 44, "Unexpected existing fixture"
        account = origin
        first = subprocess.Popen([CLIENT], cwd=folder, env=dict(env, PINK_BOARD_FIXTURE_PORT=address.split(":")[-1]))
        clients.append(first)
        wait_for_frames(folder, [first], "Setup-0")
        wait_for_frames(folder, [first], "Live-0")
        first.terminate()
        first.wait(timeout=3)
        assert (folder / "Library/Application Support/Pink Board/server").read_text() == account
        assert keychain("find", account) == 0
        restart = subprocess.Popen([CLIENT], cwd=folder, env=env)
        clients.append(restart)
        wait_for_frames(folder, [restart], "Live-0")
        print("Settings: Return submitted, Keychain restored after restart", flush=True)
    finally:
        for proc in [*clients, server]:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=3)
        if account and keychain("find", account) == 0:
            assert keychain("delete", account) == 0


def main():
    subprocess.run(["cargo", "build", "--locked", "--features", "visual-test"], cwd=ROOT, check=True)
    folder = Path(tempfile.mkdtemp(prefix="frames-", dir=ROOT / "target"))
    print("Synthetic frames:", folder, flush=True)
    check_height(folder)
    check_placement(folder)
    check_settings(folder)
    token = secrets.token_hex(32)
    env = {k: v for k, v in os.environ.items() if not k.startswith("PINK_BOARD_")}
    env.update(PINK_BOARD_TOKEN=token, PINK_BOARD_BIND="127.0.0.1:0")
    server = subprocess.Popen([SERVER], cwd=folder, env=env, stderr=subprocess.PIPE, text=True)
    clients = []
    try:
        address = server.stderr.readline().strip().split()[-1]
        assert address.startswith("127.0.0.1:")
        url = "http://" + address
        # Compare the two clients pixel-for-pixel without sampling different glint phases.
        env.update(PINK_BOARD_URL=url, PINK_BOARD_TEST_FRAMES="1", PINK_BOARD_TEST_REDUCE_MOTION="1")
        for _ in range(2):
            clients.append(subprocess.Popen([CLIENT], cwd=folder, env=env))
        empty = previous = wait_for_frames(folder, clients, "Live-0")
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        tasks = [
            dict(id="t1", content="Review API changes", difficulty="medium", progress=100, completed=True,
                 model="Astra 6.3", thinking_level="High", current_step="Verified response schema"),
            dict(id="t2", content="Run integration tests", difficulty="hard", progress=42, completed=False,
                 model="Astra 6.3", current_step="Checking reconnects"),
            dict(id="t3", content="Package the desktop app", difficulty="easy", progress=76, completed=False,
                 thinking_level="Medium", current_step="Signing the app"),
        ]

        def replace(count, snapshot=None):
            for proc in clients:
                (folder / f"{proc.pid}-Live-{count}.png").unlink(missing_ok=True)
            req = urllib.request.Request(url + "/v1/tasks", data=json.dumps({"tasks": tasks[:count] if snapshot is None else snapshot}).encode(),
                headers={"Content-Type": "application/json", "Authorization": f"Bearer {token}"})
            with opener.open(req, timeout=5) as response:
                assert response.status == 200
            return wait_for_frames(folder, clients, f"Live-{count}")

        frames = {0: empty}
        for count in (1, 2, 3, 2, 3):
            current = replace(count)
            assert current != previous, "No visual update"
            assert frames.setdefault(count, current) == current, "Replacement changed the same board"
            previous = current
        no_steps = [{k: v for k, v in task.items() if k != "current_step"} for task in tasks]
        assert replace(3, no_steps) != previous, "Step changes did not update the progress bars"
        long_step = dict(tasks[1], current_step="W" * 100)
        assert replace(3, [tasks[0], long_step, tasks[2]]) != previous
        legacy = [{k: v for k, v in task.items() if k not in ("model", "thinking_level")} for task in tasks]
        assert replace(3, legacy) != previous, "Optional metadata did not change the native frames"
        long_metadata = dict(tasks[0], model="ModelX" * 10, thinking_level="Extra-long effort level")
        assert replace(3, [long_metadata, *tasks[1:]]) != previous
        for proc in clients:
            (folder / f"{proc.pid}-Live-3.png").rename(folder / f"{proc.pid}-LongMetadata.png")
        assert replace(3) == previous, "Metadata update changed the stable board"
        server.terminate()
        server.wait(timeout=5)
        assert wait_for_frames(folder, clients, "Offline-3") != previous
        # The server is memory-only. Its empty restart must clear stale client tasks.
        for proc in clients:
            (folder / f"{proc.pid}-Live-0.png").unlink()
        env.update(PINK_BOARD_BIND=address)
        server = subprocess.Popen([SERVER], cwd=folder, env=env, stderr=subprocess.PIPE, text=True)
        assert server.stderr.readline().strip().endswith(address)
        assert wait_for_frames(folder, clients, "Live-0") == empty
        assert replace(3) == previous
        # A different secret must clear the old data and surface an auth error.
        server.terminate()
        server.wait(timeout=5)
        env.update(PINK_BOARD_TOKEN=secrets.token_hex(32))
        server = subprocess.Popen([SERVER], cwd=folder, env=env, stderr=subprocess.PIPE, text=True)
        assert server.stderr.readline().strip().endswith(address)
        wait_for_frames(folder, clients, "Rejected-0")
    finally:
        for proc in [*clients, server]:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


if __name__ == "__main__":
    main()
