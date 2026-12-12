"""Run the counter comparison with a private loopback Erlang distribution daemon."""
import argparse
import os
from pathlib import Path
import shutil
import socket
import subprocess
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("module", choices=("compare_erlang", "compare_gen_server"))
    parser.add_argument("beam", type=Path)
    parser.add_argument("--duration-ms", type=int, default=2000)
    parser.add_argument("--warmup-ms", type=int, default=300)
    parser.add_argument("--trials", type=int, default=3)
    args = parser.parse_args()
    epmd = shutil.which("epmd")
    if epmd is None:
        otp_root = subprocess.check_output(
            ["erl", "+S", "1:1", "-noshell", "-eval", "io:put_chars(code:root_dir()),halt()."],
            text=True, timeout=10,
        ).strip()
        epmd = str(Path(otp_root) / "bin" / "epmd")
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    env = {**os.environ, "ERL_EPMD_PORT": str(port), "ERL_EPMD_ADDRESS": "127.0.0.1"}
    env["ERL_FLAGS"] = env.get("ERL_FLAGS", "") + " +S 4:4"
    daemon = subprocess.Popen([epmd, "-port", str(port), "-address", "127.0.0.1"], env=env)
    try:
        for _ in range(100):
            if daemon.poll() is not None:
                raise RuntimeError("private epmd exited during startup")
            try:
                with socket.create_connection(("127.0.0.1", port), 0.1):
                    break
            except OSError:
                time.sleep(0.02)
        else:
            raise RuntimeError("private epmd failed to listen")
        subprocess.run(
            ["erl", "-noshell", "-name", "cel_compare@127.0.0.1", "-setcookie", "cel_comparison_only",
             "-pa", str(args.beam.resolve()), "-s", args.module, "remote", "-extra",
             "--duration-ms", str(args.duration_ms), "--warmup-ms", str(args.warmup_ms),
             "--trials", str(args.trials)],
            env=env, check=True,
        )
    finally:
        if daemon.poll() is None:
            daemon.terminate()
        daemon.wait()


if __name__ == "__main__":
    main()
