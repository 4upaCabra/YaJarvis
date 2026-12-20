#!/usr/bin/env python3
"""Linux integration test. Route ALSA exclusively through a synthetic file PCM."""
import argparse
import json
import os
from pathlib import Path
import shlex
import socket
import struct
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FRAME = struct.pack("<hh", 1337, -1337) * 80
# The file PCM runs without real-time pacing and can fill the kernel queue
# before the reader is scheduled (512 datagrams on some Linux systems).
QUEUE_LIMIT = int(Path("/proc/sys/net/unix/max_dgram_qlen").read_text()) + 8


def check_capture(command, env, folder, mode, raw_only=False, midi=False, playback=False):
    log = folder / "capture.log"
    log.write_text("")
    env = dict(env, TEST_VQE_MODE=mode)
    args = [*command, "--mic-sock", "mic", "--ctl-sock", "ctl", "--raw-sock", "", "--multi-sock", "multi"]
    if raw_only:
        args.append("--raw-only")
    with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as mic, \
            socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as multi, \
            socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as control, log.open("w") as stderr:
        for name in ("mic", "multi", "reply"):
            (folder / name).unlink(missing_ok=True)
        mic.bind(str(folder / "mic"))
        multi.bind(str(folder / "multi"))
        multi.settimeout(2)
        control.bind(str(folder / "reply"))
        mic.settimeout(10)
        control.settimeout(2)
        proc = subprocess.Popen(args, cwd=folder, env=env, stderr=stderr)
        try:
            direct = midi and not playback
            trailer = b"RAW1" if raw_only or mode != "healthy" or direct else b""
            for _ in range(3):
                assert mic.recv(1024) == FRAME
                data = multi.recv(1024)
                assert data[960:] == trailer
                packet = list(struct.iter_unpack("<hhh", data[:960]))
                assert len(packet) == 160
                assert b"".join(struct.pack("<h", a) for a, _, _ in packet) == FRAME
                assert all(a == c for a, _, c in packet)
                if mode == "healthy" and not raw_only and not direct:
                    assert all(a == b for a, b, _ in packet)
                else:
                    assert all(0 < abs(a) < abs(b) < 4000 for a, b, _ in packet)
            control.sendto(b"STATUS", str(folder / "ctl"))
            status = json.loads(control.recv(1024))
            assert status["frames"] > 0
            assert status["direct_wake"] is direct, status
            assert status["fallback_raw"] is (raw_only or mode != "healthy"), status
            for muted in (True, False):
                control.sendto(b"MUTE 1" if muted else b"MUTE 0", str(folder / "ctl"))
                assert json.loads(control.recv(1024))["ok"]
                # Discard packets queued before the state change. Check the audio separately from metadata.
                for stream, size in ((mic, 320), (multi, 960)):
                    for _ in range(QUEUE_LIMIT):
                        data = stream.recv(1024)
                        assert len(data) >= size
                        tag = b"" if direct and not any(data[:size]) else trailer
                        assert data[size:] == (tag if stream is multi else b"")
                        if (not any(data[:size])) == muted:
                            break
                    else:
                        raise AssertionError(f"microphone did not change state after MUTE {int(muted)}")
        except Exception:
            print(log.read_text())
            raise
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
                raise
    assert proc.returncode == 0, log.read_text()
    if raw_only:
        assert "инициализация VQE" not in log.read_text()
    elif mode != "healthy":
        code = {"crash": 139, "hang": 124, "missing": 2}[mode]
        assert f"(код {code})" in log.read_text(), log.read_text()
    print(f"{mode}, raw_only={raw_only}, midi={midi}, playback={playback}: PCM and status OK", flush=True)


def check_midi(command, env, folder, firmware):
    env = dict(env, JARVIS_EVIL_LIB=str(firmware.resolve()), TEST_VQE_MODE="healthy")
    probe = subprocess.run([*command, "--selftest"], env=env, cwd=folder, capture_output=True, text=True, timeout=8)
    assert probe.returncode == 0 and json.loads(probe.stdout)["abi"] == "v4", probe
    assert "сбой самотеста" not in probe.stderr, probe.stderr
    for playback in (False, True):
        # 4 mic and 4 speaker channels, 6 samples per 16 kHz output sample.
        pair = b"".join(struct.pack("<8h", *([v] * 4 + [v if playback else 0] * 4)) * 6
                        for v in (1337, -1337))
        (folder / "test.raw").write_bytes(pair * 80 * 1500)
        check_capture(command, env, folder, "healthy", midi=True, playback=playback)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--helper", type=Path)
    parser.add_argument("--firmware", type=Path)
    parser.add_argument("--midi-firmware", type=Path)
    parser.add_argument("--runner", default="", help="Optional QEMU command with target sysroot")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="vqe-test-") as tmp:
        folder = Path(tmp)
        binary = args.helper or folder / "jarvis-vqe"
        firmware = args.firmware or folder / "libyandex_vqe.so"
        if not args.helper:
            subprocess.run(["cc", "-O2", ROOT / "station/jarvis_vqe.c", "-o", binary, "-ldl", "-lm"], check=True)
        if not args.firmware:
            subprocess.run(["cc", "-shared", "-fPIC", ROOT / "scripts/fixtures/vqe.c", "-o", firmware], check=True)
        command = [*shlex.split(args.runner), binary.resolve()]
        config = folder / "alsa.conf"
        (folder / "test.raw").write_bytes(FRAME * 5000)
        config.write_text('pcm.null { type null }\n'
                          'pcm.multi_capture { type file slave.pcm "null" file "/dev/null" '
                          f'infile "{folder}/test.raw" format "raw" }}\n')
        env = dict(os.environ, ALSA_CONFIG_PATH=str(config), JARVIS_EVIL_LIB=str(firmware.resolve()),
                   JARVIS_VQE_DEVICE="multi_capture", JARVIS_VQE_PRESET="cucumber", TEST_VQE_MODE="crash")
        probe = subprocess.run([*command, "--selftest"], env=env, cwd=tmp, capture_output=True, timeout=8)
        assert probe.returncode == 139 and not (folder / "ctl").exists(), probe
        for mode in ("healthy", "crash", "hang"):
            check_capture(command, env, folder, mode)
        check_capture(command, env, folder, "crash", raw_only=True)
        check_capture(command, dict(env, JARVIS_EVIL_LIB=str(folder / "missing.so")), folder, "missing")
        if not args.firmware:
            for define, expected_abi in (
                ("TEST_VQE_LEGACY2", "v2"),
                ("TEST_VQE_LEGACY3", "v3-str"),
                ("TEST_VQE_LEGACY4", "v4"),
            ):
                fw = folder / f"libyandex_vqe_{expected_abi}.so"
                subprocess.run(["cc", "-shared", "-fPIC", f"-D{define}", ROOT / "scripts/fixtures/vqe.c", "-o", fw], check=True)
                fw_env = dict(env, JARVIS_EVIL_LIB=str(fw.resolve()), TEST_VQE_MODE="healthy")
                st = subprocess.run([*command, "--selftest"], env=fw_env, cwd=tmp, capture_output=True, text=True, timeout=8)
                assert st.returncode == 0, (define, st.returncode, st.stdout, st.stderr)
                info = json.loads(st.stdout.strip().splitlines()[-1])
                assert info["ok"] is True and info["abi"] == expected_abi, info
                check_capture(command, fw_env, folder, "healthy")
        if args.midi_firmware or not args.firmware:
            midi = folder / "midi" / "libyandex_vqe.so"
            midi.parent.mkdir()
            if args.midi_firmware:
                midi.write_bytes(args.midi_firmware.read_bytes())
            else:
                subprocess.run(["cc", "-shared", "-fPIC", "-DTEST_VQE_LEGACY4", "-DTEST_VQE_MIDI",
                                ROOT / "scripts/fixtures/vqe.c", "-o", midi], check=True)
            check_midi(command, env, folder, midi)


if __name__ == "__main__":
    main()
