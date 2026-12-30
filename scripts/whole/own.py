"""A terminal of its own in a headless kwin, apart from the user's: folders, port and bus are its
own, and only processes that carry this run's folder are looked at or ended."""
import os, shutil, signal, subprocess, sys, time

here = os.path.dirname(os.path.abspath(__file__))
FONT = "FiraCode Nerd Font Mono"
# where the font is installed: a run's own data folder gets it, and nothing else of the user's
FONTS = os.path.expanduser("~/.local/share/fonts")
# per card: hyq's choice, the compositor's, and the one of OpenGL programs
CARD = {
    "nvidia": {"ZED_DEVICE_ID": "2860", "KWIN_RENDER_NODES": "/dev/dri/renderD129",
               "__EGL_VENDOR_LIBRARY_FILENAMES": "/usr/share/glvnd/egl_vendor.d/10_nvidia.json",
               "__GLX_VENDOR_LIBRARY_NAME": "nvidia"},
    "amd": {"ZED_DEVICE_ID": "15bf", "KWIN_RENDER_NODES": "/dev/dri/renderD128",
            "__EGL_VENDOR_LIBRARY_FILENAMES": "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
            "__GLX_VENDOR_LIBRARY_NAME": "mesa"},
}

# VeryVague as hyq gives it to its panes with theme_terminal on: the same for every terminal
BACKGROUND, FOREGROUND = "121212", "c8c8c8"
PALETTE = ["27272e", "ba7b89", "819572", "d3b48f", "8f9ecb", "aeaec2", "88999e", "b0b0b3",
           "686875", "ba7b89", "819572", "d3b48f", "8f9ecb", "aeaec2", "88999e", "c8c8c8"]
ANSI = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"]


def configure(run, terminal, size):
    """Writes the terminal's settings and returns how it is started. Only the font, the theme and
    what keeps it away from the user's are set; hyq also gets no chrome around its one pane."""
    config = f"{run}/config"
    if terminal.startswith("hyq"):
        os.makedirs(f"{config}/hyq/themes")
        shutil.copy(f"{here}/veryvague.conf", f"{config}/hyq/themes")
        open(f"{config}/hyq/config", "w").write("\n".join([
            "theme = veryvague", "theme_terminal = on", f"font = {FONT}", f"font-size = {size}", "gaps = 0",
            "borders = off", "border-width = 0", "padding = 0", "margin = 0", "column-width = 100%",
            "bar = off", "session-tabs = off", "opacity = 100%", "blur = off"]) + "\n")
        return None
    if terminal == "foot":
        colours = "".join(f"regular{i}={c}\n" for i, c in enumerate(PALETTE[:8]))
        colours += "".join(f"bright{i}={c}\n" for i, c in enumerate(PALETTE[8:]))
        open(f"{config}/foot.ini", "w").write(
            f"[main]\nfont={FONT}:pixelsize={size}\n\n[colors-dark]\n"
            f"background={BACKGROUND}\nforeground={FOREGROUND}\n{colours}")
        return ["foot", f"--config={config}/foot.ini"]
    if terminal == "ghostty":
        lines = [f"font-family = {FONT}", f"font-size = {size * 0.75}", f"background = #{BACKGROUND}",
                 f"foreground = #{FOREGROUND}", *(f"palette = {i}=#{c}" for i, c in enumerate(PALETTE))]
        open(f"{config}/ghostty.conf", "w").write("\n".join(lines) + "\n")
        return ["ghostty", "--config-default-files=false", f"--config-file={config}/ghostty.conf",
                "--gtk-single-instance=false", "-e"]
    if terminal == "alacritty":
        half = lambda colours: "".join(f'{n} = "#{c}"\n' for n, c in zip(ANSI, colours))
        # its control socket's path would be too long under a run's folder, and the warning takes two rows
        open(f"{config}/alacritty.toml", "w").write(
            f'[general]\nipc_socket = false\n[font]\nsize = {size * 0.75}\nnormal = {{ family = "{FONT}" }}\n'
            f'[colors.primary]\nbackground = "#{BACKGROUND}"\nforeground = "#{FOREGROUND}"\n'
            f"[colors.normal]\n{half(PALETTE[:8])}[colors.bright]\n{half(PALETTE[8:])}")
        return ["alacritty", "--config-file", f"{config}/alacritty.toml", "-e"]
    raise ValueError(terminal)


class Own:
    def __init__(self, run, terminal, hyq, card, command, port, size, font, env=(), group=None):
        """command runs in the terminal's one pane, in the folder panes/a. `font` is in pixels,
        `size` the output's."""
        self.run, self.hyq, self.terminal = run, hyq, terminal
        if len(self.run) > 82:  # hyq's sockets lie under it, and a socket's path has 107 bytes at most
            sys.exit(f"the run's name is too long: {run}")
        shutil.rmtree(self.run, ignore_errors=True)
        for d in ("rt", "state/hyq", "config", "cache", "data", "home", "panes/a"):
            os.makedirs(f"{self.run}/{d}")
        os.chmod(f"{self.run}/rt", 0o700)
        os.symlink(FONTS, f"{self.run}/data/fonts")
        open(f"{self.run}/panes/a/cmd", "w").write(f"cd {self.run}/panes/a\n{command}\n")
        open(f"{self.run}/state/hyq/trial.layout", "w").write(
            "\n".join(["hyq-layout 1", f"pane\t0\t{self.run}/panes/a\tsh", "strip"]) + "\n")
        self.argv = configure(self.run, terminal, font)
        r = self.run
        self.env = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "USER", "LOGNAME", "LC_ALL")}
        self.env.update(
            HOME=f"{r}/home", XDG_RUNTIME_DIR=f"{r}/rt", XDG_STATE_HOME=f"{r}/state", XDG_CONFIG_HOME=f"{r}/config",
            XDG_CACHE_HOME=f"{r}/cache", XDG_DATA_HOME=f"{r}/data", HYQ_MCP_PORT=str(port), SHELL=f"{here}/pick.sh",
            TERM="xterm-256color", RUST_LOG="info", HYQ_MARKS=f"{r}/marks", KWIN_SCREENSHOT_NO_PERMISSION_CHECKS="1",
            **CARD[card], **dict(env))
        self.log = open(f"{r}/log", "w")
        self.size, self.session, self.kwin, self.attached = size, 0, None, None
        self.group = group  # a cgroup that everything started here goes into

    def __enter__(self):
        w, h = self.size
        self.kwin = subprocess.Popen(
            ["dbus-run-session", "sh", "-c", f"echo $DBUS_SESSION_BUS_ADDRESS > {self.run}/bus; exec kwin_wayland "
             f"--virtual --no-lockscreen --width {w} --height {h} --socket way"],
            env=self.env, stdout=self.log, stderr=self.log, start_new_session=True, preexec_fn=self.join)
        self.session = self.kwin.pid
        if not wait_for(lambda: os.path.exists(f"{self.run}/rt/way") and os.path.exists(f"{self.run}/bus"), 10):
            self.__exit__()
            raise RuntimeError(f"kwin made no socket, see {self.run}/log")
        return self

    def window(self):
        """Opens the terminal's window."""
        env = {**self.env, "WAYLAND_DISPLAY": f"{self.run}/rt/way",
               "DBUS_SESSION_BUS_ADDRESS": open(f"{self.run}/bus").read().strip()}
        argv = [self.hyq, "attach", "trial"] if self.argv is None else [*self.argv, "sh", f"{self.run}/panes/a/cmd"]
        self.attached = subprocess.Popen(
            argv, env=env, cwd=f"{self.run}/panes/a", stdout=self.log, stderr=self.log, start_new_session=True,
            preexec_fn=self.join)
        if self.argv is None:
            why = f"{self.run}/rt/hyq/trial.log"
            if wait_for(lambda: os.path.exists(why) and "hyq: session" in open(why).read(), 1):
                raise RuntimeError(f"hyq's session didn't start: {open(why).read().strip()}")

    def join(self):
        if self.group:
            with open(f"{self.group}/cgroup.procs", "w") as f:
                f.write("0")

    def mine(self):
        """{pid: command line} of every process of the run."""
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
                if own or (self.session and int(stat(p)[3]) == self.session):
                    out[int(p)] = open(f"/proc/{p}/cmdline").read().replace("\0", " ").strip()
            except OSError:
                pass
        return out

    def who(self):
        """{pid: (kind, command line)}: the program, the terminal (hyq's server and window, or the
        terminal and whatever it started), the compositor, and what else runs."""
        mine = self.mine()
        parents = {}
        for p in mine:
            try:
                parents[p] = int(stat(p)[1])
            except OSError:
                pass
        root = self.attached.pid if self.attached else None

        def below(p):
            while p in parents:
                if p == root:
                    return True
                p = parents[p]
            return False

        out = {}
        for p, cmd in mine.items():
            name = cmd.split(" ")[0].rsplit("/", 1)[-1]
            if name == "whole" or "/log.py" in cmd:
                kind = "program"
            elif "kwin_wayland " in cmd:
                kind = "kwin"
            elif name in ("sh", "sleep", "dbus-daemon", "dbus-run-session"):
                kind = "other"  # the harness's own shells and bus
            elif name.startswith("hyq") or below(p):
                kind = "terminal"
            else:
                kind = "other"
            out[p] = (kind, cmd)
        return out

    def memory(self):
        """Proportional set size in MiB, by who."""
        out = {}
        for p, (kind, _) in self.who().items():
            try:
                rollup = open(f"/proc/{p}/smaps_rollup").read()
            except OSError:
                continue
            kb = int(next(l for l in rollup.splitlines() if l.startswith("Pss:")).split()[1])
            out[kind] = out.get(kind, 0) + kb / 1024
        return out

    def cpu(self):
        """Milliseconds each process has run, by (who, process), its ended threads included."""
        out = {}
        for p, (kind, _) in self.who().items():
            try:
                # the process's CPU clock, as clock_getcpuclockid(3) names it
                out[(kind, p)] = time.clock_gettime(~p << 3 | 2) * 1000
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


def stat(pid):
    """The fields of /proc/pid/stat from the state on: [1] the parent, [3] the session."""
    return open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()


def wait_for(what, limit):
    end = time.time() + limit
    while time.time() < end:
        if what():
            return True
        time.sleep(0.05)
    return False
