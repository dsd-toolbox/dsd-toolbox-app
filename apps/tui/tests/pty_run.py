#!/usr/bin/env python3
"""Drive the real binary in a real terminal (a private tmux server): convert, upsample, copy an ISO, quit.

usage: pty_run.py BINARY TESTDATA_DIR ISO OUT_DIR
The screen is read back with `tmux capture-pane`, so what is checked is what a user would see.
Exit status 0 only when every check passed.
"""
import os, re, subprocess, sys, time

binary, testdata, iso, out = sys.argv[1:5]
dsf = os.path.join(testdata, "test-stereo-dsd64-1khz.dsf")
SOCK = f"dsdtb-tui-test-{os.getpid()}"

def tmux(*a):
    return subprocess.run(["tmux", "-L", SOCK, *a], capture_output=True, text=True).stdout

def screen():
    return tmux("capture-pane", "-p")

def keys(*k, literal=False):
    tmux("send-keys", *(["-l"] if literal else []), *k)
    time.sleep(0.15)

def wait_for(pat, timeout=60):
    t0 = time.time()
    while time.time() - t0 < timeout:
        if re.search(pat, screen()):
            return True
        time.sleep(0.1)
    return False

def app_pid(pane):
    """The binary itself (tmux starts it through sh, which may or may not exec it)."""
    todo = [pane]
    while todo:
        p = todo.pop()
        try:
            if open(f"/proc/{p}/comm").read().strip() == "dsd-toolbox-tui":
                return p
        except OSError:
            continue
        todo += [int(x) for x in subprocess.run(["pgrep", "-P", str(p)], capture_output=True, text=True).stdout.split()]
    return pane

def rss(pid):
    d = {}
    for l in open(f"/proc/{pid}/status"):
        if l.startswith(("VmRSS", "VmHWM")):
            k, v = l.split(":")
            d[k] = int(v.split()[0])
    return d

ok = True
def check(name, cond):
    global ok
    print(("PASS " if cond else "FAIL ") + name)
    ok &= bool(cond)

os.makedirs(out, exist_ok=True)
tmux("new-session", "-d", "-x", "110", "-y", "30", f"env TERM=xterm-256color LANG=en_US.UTF-8 {binary} --out {out} {dsf}")
try:
    time.sleep(0.8)
    pid = app_pid(int(tmux("display", "-p", "#{pane_pid}").strip()))
    idle = rss(pid)
    check("starts on Copy a disc", "Copy a disc" in screen())
    keys("2")
    check("Convert page lists the preloaded file", wait_for(r"test-stereo-dsd64-1khz.*Queued"))
    keys("s")
    check("conversion shows Running or Done", wait_for(r"Running|✓ Done", 20))
    check("conversion reaches Done", wait_for(r"✓ Done"))
    keys("3")
    keys("s")
    check("upsample reaches Done", wait_for(r"✓ Done"))
    keys("4")
    s = screen()
    check("Results lists both jobs", "88.2 kHz" in s and "DSD128" in s)
    keys("1", "i", "/")
    keys("C-u")
    keys(iso, literal=True)
    keys("Enter")
    check("disc info appears", wait_for(r"Album title", 20))
    keys("Enter")
    check("disc copy finishes", wait_for(r"Copy finished", 60))
    peak = rss(pid)
    keys("q")
    time.sleep(0.5)
    check("exited on q", "no server running" in subprocess.run(["tmux", "-L", SOCK, "ls"], capture_output=True, text=True).stderr or tmux("ls").strip() == "")
    files = sorted(os.path.relpath(os.path.join(d, f), out) for d, _, fs in os.walk(out) for f in fs)
    print("output files:", files)
    check("WAV written", any(f.endswith(".wav") for f in files))
    check("DSD file written", any(f.endswith(".dsf") for f in files))
    print("RSS idle kB:", idle.get("VmRSS"), " peak (VmHWM) kB:", peak.get("VmHWM"))
finally:
    subprocess.run(["tmux", "-L", SOCK, "kill-server"], capture_output=True)
sys.exit(0 if ok else 1)
