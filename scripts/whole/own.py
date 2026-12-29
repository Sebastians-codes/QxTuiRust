"""A hyq of its own in a headless kwin, apart from the user's: folders, port and bus are its own,
and only processes that carry this run's folder are looked at or ended."""
import os, shutil, signal, subprocess, sys, time

here = os.path.dirname(os.path.abspath(__file__))
CARD = {"nvidia": ("2860", "/dev/dri/renderD129"), "amd": ("15bf", "/dev/dri/renderD128")}


class Own:
    def __init__(self, run, hyq, card, panes, port, size, env=()):
        """panes: {name: command line}. Each runs in a folder of its name, half a second after
        the pane is there."""
        self.run, self.hyq = run, hyq
        if len(self.run) > 82:  # hyq's sockets lie under it, and a socket's path has 107 bytes at most
            sys.exit(f"the run's name is too long: {run}")
        shutil.rmtree(self.run, ignore_errors=True)
        for d in ("rt", "state/hyq", "config", "cache", "data", "home"):
            os.makedirs(f"{self.run}/{d}")
        os.chmod(f"{self.run}/rt", 0o700)
        for name, command in panes.items():
            os.makedirs(f"{self.run}/panes/{name}")
            open(f"{self.run}/panes/{name}/cmd", "w").write(command + "\n")
        lines = [f"pane\t{n}\t{self.run}/panes/{name}\tsh" for n, name in enumerate(panes)]
        open(f"{self.run}/state/hyq/trial.layout", "w").write("\n".join(["hyq-layout 1", *lines, "strip"]) + "\n")
        r = self.run
        self.env = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "USER", "LOGNAME", "LC_ALL")}
        self.env.update(
            HOME=f"{r}/home", XDG_RUNTIME_DIR=f"{r}/rt", XDG_STATE_HOME=f"{r}/state", XDG_CONFIG_HOME=f"{r}/config",
            XDG_CACHE_HOME=f"{r}/cache", XDG_DATA_HOME=f"{r}/data", HYQ_MCP_PORT=str(port), SHELL=f"{here}/pick.sh",
            TERM="xterm-256color", RUST_LOG="info", HYQ_MARKS=f"{r}/marks", KWIN_SCREENSHOT_NO_PERMISSION_CHECKS="1",
            ZED_DEVICE_ID=CARD[card][0], KWIN_RENDER_NODES=CARD[card][1], **dict(env))
        self.log = open(f"{r}/log", "w")
        self.size, self.session, self.kwin, self.attached = size, 0, None, None

    def __enter__(self):
        w, h = self.size
        self.kwin = subprocess.Popen(
            ["dbus-run-session", "sh", "-c", f"echo $DBUS_SESSION_BUS_ADDRESS > {self.run}/bus; exec kwin_wayland "
             f"--virtual --no-lockscreen --width {w} --height {h} --socket way"],
            env=self.env, stdout=self.log, stderr=self.log, start_new_session=True)
        self.session = self.kwin.pid
        if not wait_for(lambda: os.path.exists(f"{self.run}/rt/way"), 10):
            self.__exit__()
            sys.exit(f"kwin made no socket, see {self.run}/log")
        self.window()
        why = f"{self.run}/rt/hyq/trial.log"
        if wait_for(lambda: os.path.exists(why) and "hyq: session" in open(why).read(), 1):
            self.__exit__()
            sys.exit(f"hyq's session didn't start: {open(why).read().strip()}")
        return self

    def window(self):
        """Opens a window on the session."""
        self.attached = subprocess.Popen(
            [self.hyq, "attach", "trial"], env={**self.env, "WAYLAND_DISPLAY": f"{self.run}/rt/way"},
            stdout=self.log, stderr=self.log, start_new_session=True)

    def memory(self):
        """Proportional set size in MiB, by who."""
        out = {}
        for p, cmd in self.mine().items():
            try:
                rollup = open(f"/proc/{p}/smaps_rollup").read()
            except OSError:
                continue
            kb = int(next(l for l in rollup.splitlines() if l.startswith("Pss:")).split()[1])
            out[kind(cmd)] = out.get(kind(cmd), 0) + kb / 1024
        return out

    def mine(self):
        out = {}
        for child in (self.kwin, self.attached):
            if child: child.poll()  # one that has ended isn't running
        for p in filter(str.isdigit, os.listdir("/proc")):
            if int(p) == os.getpid():
                continue
            try:
                own = f"XDG_RUNTIME_DIR={self.run}/rt".encode() in open(f"/proc/{p}/environ", "rb").read().split(b"\0")
            except OSError:
                own = False  # kwin's can't be read: it is found by the session it was started in
            try:
                if own or (self.session and int(open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()[3]) == self.session):
                    out[int(p)] = open(f"/proc/{p}/cmdline").read().replace("\0", " ").strip()
            except OSError:
                pass
        return out

    def cpu(self):
        """Milliseconds each process has run, by (who, process), its ended threads included."""
        out = {}
        for p, cmd in self.mine().items():
            try:
                # the process's CPU clock, as clock_getcpuclockid(3) names it
                out[(kind(cmd), p)] = time.clock_gettime(~p << 3 | 2) * 1000
            except OSError:
                pass
        return out

    def memory(self):
        """Proportional set size in MiB, by who."""
        out = {}
        for p, cmd in self.mine().items():
            try:
                rollup = open(f"/proc/{p}/smaps_rollup").read()
            except OSError:
                continue
            kb = int(next(l for l in rollup.splitlines() if l.startswith("Pss:")).split()[1])
            out[kind(cmd)] = out.get(kind(cmd), 0) + kb / 1024
        return out

    def mine(self):
        out = {}
        for child in (self.kwin, self.attached):
            if child: child.poll()  # one that has ended isn't running
        for p in filter(str.isdigit, os.listdir("/proc")):
            if int(p) == os.getpid():
                continue
            try:
                own = f"XDG_RUNTIME_DIR={self.run}/rt".encode() in open(f"/proc/{p}/environ", "rb").read().split(b"\0")
            except OSError:
                own = False  # kwin's can't be read: it is found by the session it was started in
            try:
                if own or (self.session and int(open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()[3]) == self.session):
                    out[int(p)] = open(f"/proc/{p}/cmdline").read().replace("\0", " ").strip()
            except OSError:
                pass
        return out

    def cpu(self):
        """Milliseconds each thread ran, by (who, process, thread, name)."""
        out = {}
        for p, cmd in self.mine().items():
            who = kind(cmd)
            try:
                for t in os.listdir(f"/proc/{p}/task"):
                    ns = int(open(f"/proc/{p}/task/{t}/schedstat").read().split()[0])
                    out[(who, p, t, open(f"/proc/{p}/task/{t}/comm").read().strip())] = ns / 1e6
            except OSError:
                pass
        return out

    def __exit__(self, *_):
        for sig, limit in ((signal.SIGTERM, 2), (signal.SIGKILL, 2)):
            for p in self.mine():
                try: os.kill(p, sig)
                except OSError: pass
            if wait_for(lambda: not self.mine(), limit):
                break
        left = self.mine()
        if left:
            print("STILL RUNNING:", left)


def kind(cmd):
    name = cmd.split(" ")[0].rsplit("/", 1)[-1]
    if "kwin_wayland " in cmd: return "kwin"
    if name == "whole": return "program"
    if name.startswith("hyq"): return "hyq"
    return "other"


def wait_for(what, limit):
    end = time.time() + limit
    while time.time() < end:
        if what():
            return True
        time.sleep(0.05)
    return False
