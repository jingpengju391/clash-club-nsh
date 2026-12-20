"""Sample top MEM per process. Supply explicit role=PID pairs from the installed app."""
import json
import re
import statistics
import subprocess
import sys
import time


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def mib(value):
    match = re.fullmatch(r"([\d.]+)([BKMG]?)", value.rstrip("+-"))
    return float(match[1]) * {"": 2**-20, "B": 2**-20, "K": 1 / 1024, "M": 1, "G": 1024}[match[2]]


def snapshot(pids):
    processes = command("ps", "-ww", "-p", ",".join(pids), "-o", "pid=,lstart=,comm=")
    if len(processes.splitlines()) != len(pids):
        raise RuntimeError("A measured process exited")
    print(json.dumps({"processes": processes, "pressure": command("sysctl", "vm.swapusage",
          "kern.memorystatus_vm_pressure_level"), "swap": [s for s in command("vm_stat").splitlines()
          if s.startswith(("Swapins", "Swapouts"))]}), flush=True)
    return processes


def run(roles):
    pids = {str(int(pid)): role for role, pid in roles.items()}
    if not pids or len(pids) != len(roles):
        raise ValueError("Supply distinct role=PID arguments")
    first = snapshot(pids)
    samples = []
    start = time.monotonic()
    for i in range(7):
        time.sleep(max(0, start + 10 * i - time.monotonic()))
        output = command("top", "-l", "1", "-stats", "pid,command,mem,cmprs",
                         *(arg for pid in pids for arg in ("-pid", pid)))
        row = {}
        for line in output.splitlines():
            parts = line.split()
            if parts and parts[0] in pids:
                row[pids[parts[0]]] = mib(parts[-2])
        if set(row) != set(roles):
            raise RuntimeError("Incomplete sample")
        row["total"] = sum(row.values())
        samples.append(row)
        print(json.dumps({"seconds": round(time.monotonic() - start, 2), "MiB": row}), flush=True)
    if first != snapshot(pids):
        raise RuntimeError("Process identity changed")
    print(json.dumps({k: {"median": statistics.median(s[k] for s in samples),
                        "range": [min(s[k] for s in samples), max(s[k] for s in samples)]}
                      for k in samples[0]}))


if __name__ == "__main__":
    run(dict(item.split("=", 1) for item in sys.argv[1:]))
