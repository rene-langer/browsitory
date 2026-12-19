#!/usr/bin/env python3
"""Starts the linux-x64 vscode-sidecar in containers of older distributions (#1465).

In a VSCode remote window (Remote - SSH, Dev Containers, Codespaces, WSL) the sidecar runs on
the remote machine, whatever its distribution. For each image this script runs the given
sidecar binary in it, opens a small repository made here with the git CLI and reads its HEAD
over the JSON-RPC protocol the extension speaks. It fails, showing the sidecar's stderr, when
the sidecar doesn't start there (for example a glibc too old for it) or doesn't answer.

    python3 scripts/check-sidecar-portability.py --sidecar target/x86_64-unknown-linux-musl/release/vscode-sidecar \\
        --image ubuntu:22.04 --image debian:12

Needs docker (or podman, with CONTAINER_ENGINE=podman) and git.
"""

import argparse
import json
import os
import queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time

COMMIT_MESSAGE = "portability check commit"
ANSWER_TIMEOUT_S = 60
PULL_ATTEMPTS = 3


def container_engine() -> str:
    engine = os.environ.get("CONTAINER_ENGINE") or ("docker" if shutil.which("docker") else "podman")
    if shutil.which(engine) is None:
        sys.exit(f"error: {engine} not found (set CONTAINER_ENGINE to docker or podman)")
    return engine


def make_repository(path: str) -> str:
    """Makes a repository with one commit and returns that commit's id."""
    env = {
        **os.environ,
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_NOSYSTEM": "1",
    }
    subprocess.run(["git", "init", "-q", "-b", "main", path], check=True, env=env)
    subprocess.run(
        [
            "git", "-C", path, "-c", "user.name=Check", "-c", "user.email=check@example.com",
            "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", COMMIT_MESSAGE,
        ],
        check=True,
        env=env,
    )
    return subprocess.run(
        ["git", "-C", path, "rev-parse", "HEAD"], check=True, env=env, capture_output=True, text=True
    ).stdout.strip()


def pull(engine: str, image: str) -> None:
    for attempt in range(1, PULL_ATTEMPTS + 1):
        if subprocess.run([engine, "pull", "-q", image]).returncode == 0:
            return
        if attempt < PULL_ATTEMPTS:
            time.sleep(10 * attempt)
    sys.exit(f"error: could not pull {image} after {PULL_ATTEMPTS} attempts")


class Sidecar:
    """The sidecar in a container, with its stdout read line by line on a thread."""

    def __init__(self, command: list[str]):
        self.process = subprocess.Popen(
            command,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        self.lines: "queue.Queue[str | None]" = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        assert self.process.stdout is not None
        for line in self.process.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def call(self, request_id: int, method: str, params: dict) -> object:
        assert self.process.stdin is not None
        request = {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params}
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()
        deadline = time.monotonic() + ANSWER_TIMEOUT_S
        while True:
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise RuntimeError(f"no answer to {method} within {ANSWER_TIMEOUT_S} s")
            try:
                line = self.lines.get(timeout=remaining)
            except queue.Empty:
                continue
            if line is None:
                raise RuntimeError(f"the sidecar exited before answering {method}")
            message = json.loads(line)
            if message.get("id") != request_id:
                continue
            if "error" in message:
                raise RuntimeError(f"{method} failed: {message['error']}")
            return message.get("result")

    def finish(self) -> tuple[int, str]:
        """Closes stdin, as the extension does, and returns the exit code and stderr."""
        try:
            assert self.process.stdin is not None
            self.process.stdin.close()
        except BrokenPipeError:
            pass
        try:
            self.process.wait(timeout=ANSWER_TIMEOUT_S)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        assert self.process.stderr is not None
        return self.process.returncode, self.process.stderr.read()


def check_image(engine: str, image: str, sidecar: str, repository: str, head_id: str) -> str | None:
    """None when the sidecar worked in `image`, else what went wrong."""
    pull(engine, image)
    # As the repository's owner, or libgit2 refuses it (safe.directory): docker runs as root by
    # default, rootless podman maps the host user to root unless told to keep its id.
    if os.path.basename(engine) == "podman":
        user = ["--userns", "keep-id"]
    else:
        user = ["--user", f"{os.getuid()}:{os.getgid()}"]
    command = [
        engine, "run", "--rm", "-i", "--network", "none", "-e", "HOME=/tmp", *user,
        "-v", f"{sidecar}:/opt/browsitory/vscode-sidecar:ro,Z",
        "-v", f"{repository}:/repo:Z",
        image, "/opt/browsitory/vscode-sidecar",
    ]
    process = Sidecar(command)
    problem = None
    try:
        process.call(1, "open_repo", {"path": "/repo"})
        head = process.call(2, "get_head_info", {"repoPath": "/repo"})
        if not isinstance(head, dict) or head.get("headId") != head_id:
            problem = f"get_head_info answered {json.dumps(head)[:300]}, expected headId {head_id}"
    except (RuntimeError, json.JSONDecodeError) as error:
        problem = str(error)
    code, stderr = process.finish()
    if problem is None and code != 0:
        problem = f"the sidecar exited with code {code} after its stdin closed"
    if problem is not None and stderr.strip():
        problem += "\nstderr:\n" + stderr.strip()
    return problem


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--sidecar", required=True, help="the linux-x64 vscode-sidecar binary")
    parser.add_argument("--image", action="append", required=True, help="a container image (repeatable)")
    args = parser.parse_args()

    sidecar = os.path.realpath(args.sidecar)
    if not os.access(sidecar, os.X_OK):
        sys.exit(f"error: {sidecar} is not an executable file")
    engine = container_engine()

    failures = []
    with tempfile.TemporaryDirectory(prefix="browsitory-sidecar-portability-") as root:
        repository = os.path.join(root, "repo")
        head_id = make_repository(repository)
        for image in args.image:
            problem = check_image(engine, image, sidecar, repository, head_id)
            if problem is None:
                print(f"ok: the sidecar opened a repository in {image}")
            else:
                print(f"FAILED in {image}: {problem}", file=sys.stderr)
                failures.append(image)
    if failures:
        print(f"the sidecar did not work in: {', '.join(failures)}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
