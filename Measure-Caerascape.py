"""Sample the Linux background player without starting the manager or changing playback."""
import os
import time
from pathlib import Path


def player():
    found = []
    for proc in Path("/proc").glob("[0-9]*"):
        try:
            if proc.stat().st_uid != os.getuid():
                continue
            argv = (proc / "cmdline").read_bytes().split(b"\0")
            if (os.path.basename(argv[0]) == b"caerascape"
                    and argv[1:2] == [b"--background"]):
                found.append(proc)
        except (FileNotFoundError, PermissionError, ProcessLookupError):
            continue
    if len(found) != 1:
        raise SystemExit(f"Expected one Caerascape background player, found {len(found)}.")
    return found[0]


def cpu(proc):
    # Field 3 follows the final ')' in /proc/PID/stat.
    fields = (proc / "stat").read_text().rsplit(")", 1)[1].split()
    return int(fields[19]), int(fields[11]) + int(fields[12])


def sample(proc):
    start, ticks = cpu(proc)
    workers = {}
    for task in (proc / "task").iterdir():
        try:
            if (task / "comm").read_text().startswith("llvmpipe"):
                born, used = cpu(task)
                workers[task.name, born] = used
        except (FileNotFoundError, ProcessLookupError):
            continue
    return time.monotonic(), start, ticks, workers


def measure(proc):
    print(f"Sampling background PID {proc.name} for five seconds...", flush=True)
    then, born, old, before = sample(proc)
    time.sleep(5)
    now, current, new, after = sample(proc)
    if born != current:
        raise SystemExit("Player restarted during measurement.")
    cores = os.cpu_count() or 1
    scale = 100 / (now - then) / os.sysconf("SC_CLK_TCK")
    usage = (new - old) * scale
    print(f"CPU {usage / cores:.2f}% of machine, {usage:.1f}% on a one-core scale ({cores} logical CPUs)")
    if after:
        work = sum(after[k] - before[k] for k in after.keys() & before.keys())
        print(f"{len(after)} llvmpipe threads detected. Matched workers used "
              f"{work * scale / cores:.2f}% of machine CPU during the sample.")
    else:
        print("No llvmpipe threads detected. Check the Scene renderer in --engine-status.")
    memory = {}
    for line in (proc / "status").read_text().splitlines():
        key, _, value = line.partition(":")
        if key in {"VmRSS", "RssAnon", "RssFile", "RssShmem"}:
            memory[key] = int(value.split()[0]) / 1024
    print("Resident memory in MiB")
    for key, value in memory.items():
        print(f"  {key:<10} {value:7.1f}")
    try:
        for line in (proc / "smaps_rollup").read_text().splitlines():
            if line.startswith("Pss:"):
                print(f"  PSS        {int(line.split()[1]) / 1024:7.1f} (shared pages divided among users)")
    except PermissionError:
        pass


if __name__ == "__main__":
    try:
        measure(player())
    except (FileNotFoundError, ProcessLookupError):
        raise SystemExit("Player stopped during measurement.")
