#!/usr/bin/env python3
"""The whole-package timing: the same scenes from the C# QxTui and the Rust port, in hyq, ghostty,
foot and alacritty, each in a headless KWin of its own, timed from the input to what the compositor
shows. See PLAN.md beside this file.

    scripts/whole.sh
    timing.sh scripts/whole/run.py --installed HYQ --main HYQ --out DIR

--installed is a copy of the hyq in use until now, --main a build of hyq's local main. Every
terminal runs with folders of its own under --out and never sees the user's settings or windows.

Stopped (Ctrl+C, a TERM, or a file `stop` in --out, which lets the run going on finish), it goes
on where it was when started again with the same --out."""
import argparse, csv, glob, hashlib, itertools, json, math, os, random, signal, statistics, subprocess, sys, threading, time

here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, here)
import dbus
from PIL import Image
from fake import Fake
from own import Own, wait_for

root = os.path.dirname(os.path.dirname(here))
PROGRAMS = {"cs": f"{root}/parity/.out-whole/whole", "rust": f"{root}/target/release/examples/whole"}
# column: terminal, program, whether the program and the terminal share memory (Zemes)
COLUMNS = {
    "old": ("hyq-old", "cs", False),
    "hc": ("hyq", "cs", False), "hr": ("hyq", "rust", False), "hz": ("hyq", "rust", True),
    "gc": ("ghostty", "cs", False), "gr": ("ghostty", "rust", False),
    "fc": ("foot", "cs", False), "fr": ("foot", "rust", False),
    "ac": ("alacritty", "cs", False), "ar": ("alacritty", "rust", False),
    "ho": ("hyq", "rust", False), "hp": ("hyq", "rust", True),
}
# the Rust port in its own look, as it is used: it fades the page behind a pop-up where the other
# columns, C# and Rust, fill flat grey, so only the pop-up is timed in it
OWN_LOOK = ("ho", "hp")
# the plain program's log goes through no QxTui: once in each terminal
LOG_COLUMNS = ["old", "hc", "gc", "fc", "ac"]
TERMINALS = {"hyq-old": "hyq (until now)", "hyq": "hyq", "ghostty": "ghostty", "foot": "foot",
             "alacritty": "alacritty"}
NAMES = {"cs": "C#", "rust": "Rust", "plain": "plain"}
# both libraries send pictures by kitty's protocol only, which these two don't take
NO_PICTURES = ("foot", "alacritty")
SCENES = ["keys", "scroll", "burst", "hover", "popup", "picture", "still", "log"]
KEY = {"esc": 1, "o": 24, "j": 36, "k": 37, "b": 48}
# a run is repeated if a disk was busy for this part of it, or its own processes (KWin, the
# terminal, the program) all stood still for memory for that part
BUSY, STALLED = 0.35, 0.10
ATTEMPTS = 3
STOPPED = 3  # the exit code when asked to stop
# columns closer than the first can't be told apart by anyone; further apart than the second, they
# already are. Between, more rounds are run until the difference stands out of the runs' scatter.
SAME, FAR = 0.03, 0.25
# pixels, as hyq counts its font-size; the others are told the same size in their own units
FONT_SIZE = 18
ENDS = [(40, 120, 230), (40, 200, 80)]
ECHO = [(230, 230, 230), (230, 120, 40)]
MAGENTA = (255, 0, 255)


class Screen:
    """What the run's compositor shows, a region at a time."""

    def __init__(self, own):
        bus = dbus.bus.BusConnection(open(own.run + "/bus").read().strip())
        if not wait_for(lambda: bus.name_has_owner("org.kde.KWin"), 10):
            raise RuntimeError("KWin never appeared on the run's bus")
        self.it = dbus.Interface(bus.get_object("org.kde.KWin", "/org/kde/KWin/ScreenShot2"),
                                 "org.kde.KWin.ScreenShot2")

    def grab(self, x, y, w, h):
        r, wr = os.pipe()
        data = []
        reader = threading.Thread(target=lambda: data.append(os.fdopen(r, "rb").read()))
        reader.start()
        got = self.it.CaptureArea(x, y, dbus.types.UInt32(w), dbus.types.UInt32(h), {}, dbus.types.UnixFd(wr))
        os.close(wr)
        reader.join()
        # QImage's formats: 4 to 6 are blue first, 16 to 18 red first
        mode = "BGRA" if int(got["format"]) <= 6 else "RGBA"
        return Image.frombuffer("RGBA", (int(got["width"]), int(got["height"])), data[0], "raw", mode,
                                int(got["stride"]), 1).convert("RGB")


class Run:
    def __init__(self, a, column, card, hz, cols, rows, cell, scene, tag):
        self.terminal, program, self.zemes = COLUMNS[column]
        self.card, self.hz, self.cols, self.rows = card, hz, cols, rows
        # the pane's first cell: where it starts, and its size
        self.x, self.y, self.cw, self.ch = cell or (0, 0, 10, 20)
        self.scene, self.samples = scene, a.samples
        size = (1920, 1080)
        if cell:
            # KWin takes a mode of its own only in widths of eights: the few pixels over are less than a cell
            size = ((cols * self.cw + 2 * self.x + 7) // 8 * 8, rows * self.ch + 2 * self.y)
        run = f"{a.out}/r/{tag}"
        # the program waits for a line, so that its start is timed from a moment known here
        if scene == "log":
            started = f"python3 {here}/log.py"
        else:
            started = f"{PROGRAMS[program]} {scene} {hz}"
            if program == "rust" and self.terminal == "hyq" and not self.zemes:
                started += " escapes"
            if column in OWN_LOOK:
                started += " own-look"
        # ready once the window has given the pane its size, which on a loaded machine takes a while
        sized = f'until [ "$(stty size)" = "{rows} {cols}" ]; do sleep 0.05; done; ' if cell else ""
        command = f"{sized}mkfifo go; read x < go; exec {started} 2> err"
        self.own = Own(run, self.terminal, {"hyq-old": a.installed, "hyq": a.main}.get(self.terminal), card,
                       command, port=7700 + random.randrange(200), size=size, font=FONT_SIZE,
                       env={"KWIN_WAYLAND_NO_PERMISSION_CHECKS": "1"}, group=a.group)
        open(f"{run}/config/kwinrulesrc", "w").write(
            "[General]\ncount=1\nrules=1\n\n[1]\nDescription=all\nfullscreen=true\nfullscreenrule=2\n"
            "noborder=true\nnoborderrule=2\nwmclass=.*\nwmclassmatch=3\n")
        self.size = size

    def __enter__(self):
        try:
            self.own.__enter__()
            way = f"{self.own.run}/rt/way"
            # before the window, so that every terminal opens on the output as it stays
            if self.hz != 60:
                self.set_rate(way)
            self.own.window()
            self.screen, self.fake = Screen(self.own), Fake(way)
            go = f"{self.own.run}/panes/a/go"
            if not wait_for(lambda: os.path.exists(go), 60):
                raise RuntimeError("the pane never waited")
            time.sleep(2)
            self.start = time.monotonic()
            open(go, "w").write("\n")
        except BaseException:
            self.own.__exit__()
            raise
        return self

    def set_rate(self, way):
        w, h = self.size
        env = {**self.own.env, "WAYLAND_DISPLAY": way}
        # KWin can answer before it is ready to take the mode, so it is asked again
        for _ in range(4):
            for change in (f"output.1.addCustomMode.{w}.{h}.{self.hz}000.full", f"output.1.mode.{w}x{h}@{self.hz}", "-j"):
                said = subprocess.run(["timeout", "8", "kscreen-doctor", change], env=env, capture_output=True, text=True)
            output = json.loads(said.stdout)["outputs"][0]
            mode = next(m for m in output["modes"] if m["id"] == output["currentModeId"])
            if (mode["size"]["width"], mode["size"]["height"]) == (w, h) and abs(mode["refreshRate"] - self.hz) <= 1:
                return
            time.sleep(1)
        raise RuntimeError(f"the output is {mode['name']}, not {w}x{h}@{self.hz}")

    def __exit__(self, *_):
        self.own.__exit__()

    def pids(self, kind):
        return [p for p, (who, _) in self.own.who().items() if who == kind]

    def shared(self):
        """Whether the program draws into a screen it shares with hyq, as Zemes does."""
        for p in self.pids("program"):
            return "memfd:hyq" in open(f"/proc/{p}/maps").read()
        raise RuntimeError("the program is gone")

    def drew_on_card(self):
        """Whether the terminal has used the card the run is for."""
        pids = self.pids("terminal")
        if self.card == "nvidia":
            seen = subprocess.run(["nvidia-smi", "pmon", "-c", "1"], capture_output=True, text=True).stdout
            used = {line.split()[1] for line in seen.splitlines() if line and not line.startswith("#")}
            return any(str(p) in used for p in pids)
        return any(amd_time(p) > 0 for p in pids)

    # where things are

    def point(self, col, row, w=1, h=1):
        """A few pixels in the middle of a cell, or of the first of several."""
        return (self.x + int((col + 0.5) * self.cw) - 1, self.y + int((row + 0.5) * self.ch) - 1, w, h)

    def cells(self, col, row, n):
        return (self.x + col * self.cw, self.y + row * self.ch, n * self.cw, self.ch)

    def move(self, col, row):
        self.fake.move(self.x + col * self.cw, self.y + row * self.ch)

    def shot(self, name=None):
        image = self.screen.grab(0, 0, *self.size)
        if name:
            image.save(f"{self.own.run}/{name}.png")
        return image

    def until(self, region, what, since, limit=5.0):
        """Milliseconds from `since` to the first picture of the region that answers `what`, or None."""
        while True:
            seen = self.screen.grab(*region)
            now = time.monotonic()
            if what(seen):
                return (now - since) * 1000
            if now - since > limit:
                return None

    def press(self, key):
        time.sleep(random.uniform(0.05, 0.12))  # no beat with the refreshes
        at = time.monotonic()
        self.fake.key(KEY[key])
        return at

    def changes(self, region, seconds):
        """How often the region changed a second, and the refreshes it stood still through."""
        last, times = None, []
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            seen = self.screen.grab(*region).tobytes()
            if seen != last:
                times.append(time.monotonic())
                last = seen
        period = 1 / self.hz
        gaps = [b - a for a, b in zip(times[1:], times[2:])]
        missed = sum(max(0, round(g / period) - 1) for g in gaps)
        return {"changes_s": len(gaps) / sum(gaps) if gaps else 0.0,
                "missed_pct": 100 * missed / (missed + len(gaps)) if gaps else 100.0}


def amd_time(pid):
    """The nanoseconds the AMD card's drawing engine has worked for the process."""
    most = 0
    try:
        for fd in os.listdir(f"/proc/{pid}/fdinfo"):
            info = open(f"/proc/{pid}/fdinfo/{fd}").read()
            if "amdgpu" in info:
                most = max([most] + [int(line.split()[1]) for line in info.splitlines()
                                     if line.startswith("drm-engine-gfx:")])
    except OSError:
        pass
    return most


def near(a, b, by=6):
    return all(abs(x - y) <= by for x, y in zip(a, b))


def colour(expected):
    return lambda seen: near(seen.getpixel((0, 0)), expected)


def echoes(run, out):
    echo = run.point(17, run.rows - 1)
    for k in range(1, run.samples + 1):
        at = run.press("k")
        out.append(run.until(echo, colour(ECHO[k % 2]), at))


def hovered(run):
    """The rows the pointer visits, and its column."""
    return [3 + i * (run.rows - 8) // 7 for i in range(8)], run.cols * 3 // 4


def warm(run):
    """What is paid once, not for every hover: each row lit for the first time. Left in, it would
    weigh on the processor time of so short a scene."""
    if run.scene == "hover":
        targets, col = hovered(run)
        for row in targets:
            run.move(col + 0.5, row + 0.5)
            time.sleep(0.1)
        run.move(col + 0.5, 0.5)
        time.sleep(0.3)


def measure(run):
    got = {}
    rows, cols = run.rows, run.cols
    ms = []
    if run.scene == "keys":
        echoes(run, ms)
        got["mover"] = run.changes(run.cells(30, 0, cols - 31), 2)
    elif run.scene == "picture":
        echoes(run, ms)
        got["mover"] = run.changes(run.point(40, 6, 2, 2), 2)
    elif run.scene == "scroll":
        numbers = run.cells(0, 1, 6)
        for _ in range(run.samples):
            before = run.screen.grab(*numbers).tobytes()
            at = run.press("j")
            ms.append(run.until(numbers, lambda s: s.tobytes() != before, at))
    elif run.scene in ("burst", "log"):
        done = run.point(35, rows - 1)
        for k in range(1, max(6, run.samples // 2) + 1):
            at = run.press("b")
            ms.append(run.until(done, colour(ENDS[k % 2]), at, 60))
            time.sleep(0.5)
    elif run.scene == "hover":
        targets, col = hovered(run)
        base = {r: run.screen.grab(*run.point(col, r)).tobytes() for r in targets}
        for i in range(run.samples):
            row = targets[(i * 3) % 8]
            time.sleep(random.uniform(0.05, 0.12))
            at = time.monotonic()
            run.move(col + 0.5, row + 0.5)
            ms.append(run.until(run.point(col, row), lambda s: s.tobytes() != base[row], at, 1))
    elif run.scene == "popup":
        corner = run.point(cols // 2 - 30, rows // 2)
        for _ in range(max(5, run.samples // 2)):
            before = run.screen.grab(*corner).tobytes()
            at = run.press("o")
            ms.append(run.until(corner, lambda s: s.tobytes() != before, at))
            time.sleep(0.5)
            run.press("esc")
            time.sleep(0.5)
        got["drag"] = drag(run)
    if ms:
        got["ms"] = ms
    return got


def box(run):
    """The pop-up's title row and the column its ground ends at, off the screen: the two looks
    give it different sizes."""
    image = run.shot("popup")
    pixels = image.load()
    top = next(y for y in range(image.height)
               for x in range(image.width // 3, image.width * 2 // 3)
               if pixels[x, y][0] < 50 and pixels[x, y][1] > 140 and pixels[x, y][2] > 200)
    row = (top - run.y) // run.ch
    # the row under the title is blank from one side of the box to the other
    y, x = run.y + int((row + 1.5) * run.ch), image.width // 2
    ground = pixels[x, y]
    while near(pixels[x + 1, y], ground, 2):
        x += 1
    return row, (x - run.x) // run.cw


def drag(run):
    """The pop-up is taken by its top row and carried to and fro; timed is its right edge."""
    run.press("o")
    time.sleep(0.8)
    top, right = box(run)
    x, y = run.cols // 2 + 0.5, top + 0.5
    # just past where the box ends, and inside it once it is carried four cells on
    probe = run.point(right + 2, run.rows // 2)
    outside = run.screen.grab(*probe).tobytes()
    run.move(x, y)
    time.sleep(0.2)
    run.fake.button(1)
    time.sleep(0.2)
    ms = []
    for i in range(run.samples):
        there = i % 2 == 0
        time.sleep(random.uniform(0.05, 0.12))
        at = time.monotonic()
        run.move(x + (4 if there else 0), y)
        ms.append(run.until(probe, lambda s: (s.tobytes() != outside) == there, at, 1))
        if i == 0:
            run.shot("dragged")
    run.fake.button(0)
    return ms


def one(a, column, card, hz, cols, rows, cell, scene, tag):
    with Run(a, column, card, hz, cols, rows, cell, scene, tag) as run:
        startup = run.until(run.point(0, 0), colour(MAGENTA), run.start, 30)
        result = {"startup_ms": startup}
        if startup is None:
            run.shot("no-start")
            return result
        time.sleep(1.5)
        result["shared"] = run.shared()
        if result["shared"] != run.zemes:
            raise RuntimeError(f"Zemes is {'on' if result['shared'] else 'off'} where it shouldn't be")
        result["asked"] = open(f"{run.own.run}/panes/a/size").read()
        # a picture, not cells of two colours each: a few cells of it show many
        if scene == "picture":
            many = lambda s: len(s.getcolors(s.width * s.height)) > 8
            if run.until(run.cells(40, 11, 4), many, time.monotonic(), 10) is None:
                run.shot("no-picture")
                raise RuntimeError("the terminal shows no picture")
        run.shot("first")
        if result["asked"] != f"{cols} {rows}":
            raise RuntimeError(f"the program saw {result['asked']}, not {cols} {rows}")
        warm(run)
        before, began = run.own.cpu(), time.monotonic()
        if scene == "still":
            time.sleep(5)
        result.update(measure(run))
        lasted = time.monotonic() - began
        cpu = {}
        for thread, ran in run.own.cpu().items():
            cpu[thread[0]] = cpu.get(thread[0], 0) + ran - before.get(thread, 0)
        # a second of burst or log is mostly how long was waited, so there it is by the one
        if scene in ("burst", "log"):
            result["cpu"], result["per"] = {who: ran / len(result["ms"]) for who, ran in cpu.items()}, f"ms a {scene}"
        else:
            result["cpu"], result["per"] = {who: ran / lasted for who, ran in cpu.items()}, "ms a second"
        result["pss_mib"] = run.own.memory()
        result["processes"] = sorted({f"{who}: {cmd.split(' ')[0].rsplit('/', 1)[-1]}"
                                      for who, cmd in run.own.who().values() if who != "kwin"})
        # foot draws on the processor
        if run.terminal != "foot" and not run.drew_on_card():
            raise RuntimeError(f"the terminal did not draw on the {card} card")
        run.shot("last")
        return result


def cell_of(a, column, card, hz):
    """Where the terminal's first cell lies and its size in pixels, read off the magenta cell the
    program puts in the corner."""
    with Run(a, column, card, hz, 0, 0, None, "still", f"probe-{card}-{column}") as run:
        wait_for(lambda: os.path.exists(f"{run.own.run}/panes/a/size"), 30)
        time.sleep(3)
        image = run.shot("probe")
        mask = Image.new("L", image.size)
        mask.putdata([255 if near(p, MAGENTA) else 0 for p in image.get_flattened_data()])
        left, top, right, bottom = mask.getbbox()
        width, height = right - left, bottom - top
        # foot centres what a window has over its grid; the output made for the grid has nothing over
        if run.terminal == "foot":
            left = top = 0
        return left, top, width, height


def versions(a):
    def said(*argv):
        try:
            return subprocess.run(argv, capture_output=True, text=True, timeout=30).stdout.strip()
        except OSError as e:
            return str(e)

    def file(path):
        return f"{path}  sha256 {hashlib.sha256(open(path, 'rb').read()).hexdigest()[:16]}"

    return "\n".join([
        f"when         {time.strftime('%Y-%m-%d %H:%M')}",
        f"hyq old      {file(a.installed)}",
        f"hyq          {file(a.main)}  {a.main_commit}",
        f"ghostty      {said('ghostty', '--version').splitlines()[0]}",
        f"foot         {said('foot', '--version')}",
        f"alacritty    {said('alacritty', '--version')}",
        f"QxTui C#     {open(f'{root}/parity/REFERENCE').read().split()[0]}  {file(PROGRAMS['cs'])}",
        f"QxTui Rust   {said('git', '-C', root, 'rev-parse', 'HEAD')}  {file(PROGRAMS['rust'])}",
        f"KWin         {said('kwin_wayland', '--version')}",
        f"NVIDIA       {said('nvidia-smi', '--query-gpu=name,driver_version', '--format=csv,noheader')}",
        f"kernel       {os.uname().release}",
    ]) + "\n"


def memory_stall(group):
    """Microseconds all of a cgroup's running tasks stood still for memory."""
    line = next(line for line in open(f"{group}/memory.pressure") if line.startswith("full"))
    return int(line.rsplit("=", 1)[1])


def machine():
    """Each disk's milliseconds with a request in flight, and pages swapped, since boot. Not the I/O
    pressure: the kernel counts a thread asleep in io_uring as waiting for I/O, as ghostty's are all
    the time, so that reads 30 to 50 % of a run that never touches the disk."""
    disks = {path.split("/")[3]: int(open(path).read().split()[9]) for path in glob.glob("/sys/block/*/stat")
             if os.path.exists(os.path.dirname(path) + "/device")}
    vm = dict(line.split() for line in open("/proc/vmstat"))
    return disks, int(vm["pswpin"]) + int(vm["pswpout"])


def own_scope():
    """Starts this program again in a systemd scope of its own, unless it is in one, and returns the
    scope's cgroup: each run gets a cgroup below it, so that only its own stalls count against it."""
    if os.environ.get("QX_SCOPE") != str(os.getpid()):
        os.environ["QX_SCOPE"] = str(os.getpid())  # the scope's command keeps the process id
        os.execvp("systemd-run", ["systemd-run", "--user", "--scope", "--quiet", "--collect", "-p",
                                  "Delegate=yes", sys.executable, "-W", "ignore", os.path.abspath(__file__),
                                  *sys.argv[1:]])
    own = next(line for line in open("/proc/self/cgroup") if line.startswith("0::"))
    return "/sys/fs/cgroup" + own[3:].strip()


def middle(values, part=0.5):
    values = sorted(v for v in values if v is not None)
    return values[min(len(values) - 1, int(len(values) * part))] if values else None


def within(each):
    """Twice the standard error of the runs' middles: what more rounds make smaller."""
    return 2 * statistics.stdev(each) / math.sqrt(len(each)) if len(each) > 1 else None


def program_of(column, scene):
    if scene == "log":
        return NAMES["plain"]
    return NAMES[COLUMNS[column][1]] + (" (as you use it)" if column in OWN_LOOK else "")


def latest(results):
    """A run done again counts as its last."""
    return {r["tag"]: r for r in results}


def unresolved(results, card, size, upto):
    """The (scene, column) of this card and size that another round should run: those of two
    columns whose difference, in the rounds before `upto`, is small and lost in the runs' scatter."""
    groups = {}
    for r in latest(results).values():
        if (r["card"], r["size"]) != (card, size) or r["round"] >= upto:
            continue
        for key in ("ms", "drag"):
            values = r.get(key) or []
            if middle(values) is not None:
                groups.setdefault((r["scene"], key), {}).setdefault(r["column"], []).append(middle(values))
    need = set()
    for (scene, _), columns in groups.items():
        for (a, x), (b, y) in itertools.combinations(columns.items(), 2):
            if len(x) < 2 or len(y) < 2:
                continue
            p, q = statistics.mean(x), statistics.mean(y)
            apart = abs(p - q)
            if SAME < apart / min(p, q) < FAR and apart <= math.hypot(within(x), within(y)):
                need |= {(scene, a), (scene, b)}
    return need


def rows_of(results):
    """One row per scene, size, card and column: what the table and the CSV show."""
    by_tag = latest(results)
    groups = {}
    for r in by_tag.values():
        if r.get("cant") or r.get("startup_ms") is not None:
            groups.setdefault((r["card"], r["size"], r["scene"], r["column"]), []).append(r)
    starts = {}
    rows = []

    def row(card, size, scene, column, runs, key):
        terminal, _, zemes = COLUMNS[column]
        out = {"scene": scene, "size": size, "card": card, "terminal": TERMINALS[terminal],
               "program": program_of(column, runs[0]["scene"]), "zemes": "yes" if zemes else "no"}
        if runs[0].get("cant"):
            return {**out, "middle": "can't"}
        out["runs"] = len(runs)
        out["cell"] = "{2}x{3}".format(*runs[0]["cell"])
        out["disturbed"] = sum(r.get("disturbed", False) for r in runs)
        for name in ("disk_busy_pct", "memory_stall_pct"):
            out[name] = statistics.median(r.get(name, 0) for r in runs)
        if key:
            values = [v for r in runs for v in r.get(key) or []]
            each = [m for m in (middle(r.get(key) or []) for r in runs) if m is not None]
            if values:
                out.update(middle=middle(values), p95=middle(values, 0.95) if len(values) >= 20 else None,
                           within=within(each),
                           lowest_run_middle=min(each, default=None), highest_run_middle=max(each, default=None),
                           samples=len(values), never_seen=sum(v is None for v in values))
        for who, cpu, memory in (("terminal", "cpu", "memory"), ("program", "cpu_program", "memory_program")):
            out[cpu] = statistics.median(r["cpu"].get(who, 0) for r in runs)
            out[memory] = statistics.median(r["pss_mib"].get(who, 0) for r in runs)
        out["cpu_unit"] = runs[0]["per"]
        movers = [r["mover"] for r in runs if "mover" in r]
        if movers:
            out["new_pictures_a_second"] = statistics.median(m["changes_s"] for m in movers)
            out["periods_without_pct"] = statistics.median(m["missed_pct"] for m in movers)
        return out

    order = list(COLUMNS)
    for card, size, scene, column in sorted(groups, key=lambda k: (k[0] != "nvidia", int(k[1].split("x")[0]),
                                                                   SCENES.index(k[2]), order.index(k[3]))):
        runs = groups[card, size, scene, column]
        rows.append(row(card, size, scene, column, runs, "ms"))
        if scene == "popup":
            rows.append(row(card, size, "drag", column, runs, "drag"))
        # the start is the same work in every scene, so all runs of a column count as its samples
        if scene != "log" and column not in OWN_LOOK and not runs[0].get("cant"):
            starts.setdefault((card, size, column), []).extend(runs)

    for (card, size, column), runs in sorted(starts.items(), key=lambda k: (k[0][0] != "nvidia",
                                             int(k[0][1].split("x")[0]), order.index(k[0][2]))):
        values = [r["startup_ms"] for r in runs]
        scenes = {}
        for r in runs:
            scenes.setdefault(r["round"], []).append(r["startup_ms"])
        each = [middle(v) for v in scenes.values()]
        terminal, _, zemes = COLUMNS[column]
        rows.append({"scene": "start", "size": size, "card": card, "terminal": TERMINALS[terminal],
                     "program": program_of(column, "start"), "zemes": "yes" if zemes else "no",
                     "cell": "{2}x{3}".format(*runs[0]["cell"]), "middle": middle(values),
                     "within": within(each), "runs": len(each),
                     "p95": middle(values, 0.95) if len(values) >= 20 else None,
                     "lowest_run_middle": min(each), "highest_run_middle": max(each), "samples": len(values)})
    # one block per scene: popup and drag come from the same runs
    blocks = SCENES[:SCENES.index("popup") + 1] + ["drag"] + SCENES[SCENES.index("popup") + 1:] + ["start"]
    rows.sort(key=lambda r: (r["card"] != "nvidia", int(r["size"].split("x")[0]), blocks.index(r["scene"])))
    return rows


CSV = ["scene", "size", "card", "terminal", "program", "zemes", "middle", "p95", "within", "runs",
       "disturbed", "disk_busy_pct", "memory_stall_pct", "cell", "lowest_run_middle", "highest_run_middle", "cpu", "memory", "cpu_unit", "cpu_program", "memory_program", "samples",
       "never_seen", "new_pictures_a_second", "periods_without_pct"]
# the table's columns: the row's key and the heading
SHOWN = [("middle", "ms"), ("p95", "95 %"), ("within", "+-"), ("runs", "runs"), ("samples", "samples"),
         ("never_seen", "unseen"), ("lowest_run_middle", "low run"),
         ("highest_run_middle", "high run"), ("cpu", "CPU term"), ("memory", "MiB term"),
         ("cpu_program", "CPU prog"), ("memory_program", "MiB prog"), ("new_pictures_a_second", "pict/s"),
         ("periods_without_pct", "without %")]
NOTES = """ms: from the input to the compositor's picture that shows it (start: from the program's start to
its first screen). low and high run: the lowest and highest of the runs' own middles. CPU: processor
time, ms a second of the scene, in burst and log ms each. term: the whole terminal (hyq: server and
window); prog: the program inside it. MiB: proportional set size. foot draws on the processor, the
others on the graphics card. can't: the terminal takes no pictures by the protocol both libraries
send them with; not counted as slow. +-: twice the standard error of the runs' middles. A difference
between two rows counts where it is larger than both +- joined (the root of the sum of their squares);
rounds were added where two rows were close and it was not. as you use it: the Rust library's own
look behind a pop-up (the page faded and live, and graphical with Zemes); every other row draws the
C#'s flat grey in the text look, also with Zemes, so popup and drag there don't show Zemes' look.
runs: the runs a row rests on. unseen: samples whose change never showed; the times leave them out.
burst: a C# time near 1000 ms is the C# QxTui's own fault, not the terminal's: it can miss the
wake-up for what another thread posted and draw it only a second later."""


def show(value):
    return "-" if value is None else value if isinstance(value, str) else str(value) if isinstance(value, int) \
        else f"{value:.1f}"


def table(rows):
    lines = [NOTES]
    block = None
    for r in rows:
        if block != (r["card"], r["size"], r["scene"]):
            block = (r["card"], r["size"], r["scene"])
            lines.append(f"\n{r['scene']}  {r['size']}  {r['card']}")
            lines.append(f"  {'terminal':16}{'program':22}{'Zemes':6}" + "".join(f"{h:>10}" for _, h in SHOWN))
        lines.append(f"  {r['terminal']:16}{r['program']:22}{r['zemes']:6}"
                     + "".join(f"{show(r.get(k)) if k in r else '':>10}" for k, _ in SHOWN))
    cells = {}
    for r in rows:
        if "cell" in r:
            cells.setdefault(r["cell"], set()).add(r["terminal"])
    lines.append("\ncell, in pixels (the font is size 18 in each): "
                 + "; ".join(f"{', '.join(sorted(who))} {cell}" for cell, who in cells.items()))
    disturbed = sum(r.get("disturbed", 0) for r in rows if r["scene"] != "start")
    if disturbed:
        lines.append(f"{disturbed} runs in the rows above stayed disturbed (a busy disk, or their own processes stalled for memory) after "
                     f"{ATTEMPTS} tries")
    return "\n".join(lines)


def lost(out, results):
    """The runs planned or tried that gave nothing."""
    path = f"{out}/plan.json"
    planned = json.load(open(path)) if os.path.exists(path) else []
    last = latest(results)
    good = {tag for tag, r in last.items() if r.get("cant") or r.get("startup_ms") is not None}
    return [(tag, last[tag].get("failed", "it never started") if tag in last else "not run")
            for tag in dict.fromkeys(planned + list(last)) if tag not in good]


def report(a):
    results = [json.loads(line) for line in open(f"{a.out}/results.jsonl")]
    rows = rows_of(results)
    with open(f"{a.out}/summary.csv", "w", newline="") as f:
        out = csv.DictWriter(f, CSV)
        out.writeheader()
        for r in rows:
            out.writerow({k: f"{v:.2f}" if isinstance(v, float) else v for k, v in r.items()})
    text = table(rows)
    missing = lost(a.out, results)
    if missing:
        text += f"\n\n{len(missing)} runs gave nothing and are in no row above (n-, a-: the card; then size, "\
                "scene, column and round):\n" + "\n".join(f"  {tag}: {why}" for tag, why in missing)
    if os.path.exists(f"{a.out}/versions.txt"):
        text += "\n\n" + open(f"{a.out}/versions.txt").read()
    open(f"{a.out}/table.txt", "w").write(text + "\n")
    print(text)


def stop_on(signum, _):
    raise KeyboardInterrupt


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--installed")
    p.add_argument("--main")
    p.add_argument("--main-commit", default="")
    p.add_argument("--out", required=True)
    p.add_argument("--table", action="store_true", help="only write the table and CSV of what results.jsonl holds")
    p.add_argument("--sizes", default="200x60")
    p.add_argument("--hz", type=int, default=144)
    p.add_argument("--cards", default="nvidia")
    p.add_argument("--scenes", default=",".join(SCENES))
    p.add_argument("--columns", default=",".join(COLUMNS))
    p.add_argument("--rounds", type=int, default=1)
    p.add_argument("--max-rounds", type=int, default=0, help="go on, where columns are close, up to this")
    p.add_argument("--samples", type=int, default=40)
    a = p.parse_args()
    a.out = os.path.abspath(a.out)
    if a.table:
        return report(a)
    signal.signal(signal.SIGTERM, stop_on)
    os.makedirs(a.out, exist_ok=True)
    a.installed, a.main = os.path.abspath(a.installed), os.path.abspath(a.main)
    scope = own_scope()
    with open(f"{a.out}/versions.txt", "a") as f:
        f.write(versions(a) + "\n")
    path = f"{a.out}/results.jsonl"

    def read():
        return [json.loads(line) for line in open(path)] if os.path.exists(path) else []

    done = {r["tag"] for r in latest(read()).values()
            if r.get("cant") or r.get("startup_ms") is not None
            and (not r.get("disturbed") or r["attempt"] == ATTEMPTS)}
    cells_path = f"{a.out}/cells.json"
    a.group = None
    cells = json.load(open(cells_path)) if os.path.exists(cells_path) else {}
    columns, scenes = a.columns.split(","), a.scenes.split(",")
    pairs = list(itertools.product(a.cards.split(","), a.sizes.split(",")))
    failed = 0

    def stop_asked():
        if not os.path.exists(f"{a.out}/stop"):
            return False
        os.remove(f"{a.out}/stop")
        print("stopped; start again with the same --out to go on")
        return True

    def keep(result):
        with open(path, "a") as results:
            results.write(json.dumps(result) + "\n")

    def name(card, size, scene, column, round_):
        return f"{card[0]}-{size.split('x')[0]}-{scene}-{column}{round_}"

    def take(card, size, scene, column, round_):
        """One run, done again while it fails or the machine disturbs it."""
        nonlocal failed
        cols, rows = map(int, size.split("x"))
        tag = name(card, size, scene, column, round_)
        if tag in done:
            return
        terminal = COLUMNS[column][0]
        about = {"tag": tag, "column": column, "card": card, "hz": a.hz, "size": size, "scene": scene,
                 "round": round_}
        if scene == "picture" and terminal in NO_PICTURES:
            keep({**about, "cant": True})
            return
        measured, error = False, None
        for attempt in range(1, ATTEMPTS + 1):
            try:
                key = f"{card} {terminal}"
                if key not in cells:
                    cells[key] = cell_of(a, column, card, a.hz)
                    json.dump(cells, open(cells_path, "w"))
                    print("cell", key, cells[key], flush=True)
                group = f"{scope}/{tag}.{attempt}.{os.getpid()}"
                os.mkdir(group)
                try:
                    a.group = group
                    began, (disks, swapped) = time.monotonic(), machine()
                    got = one(a, column, card, a.hz, cols, rows, cells[key], scene, tag)
                    lasted = time.monotonic() - began
                    memory = memory_stall(group) / 1e6 / lasted
                    after, swapped = machine()[0], machine()[1] - swapped
                    busy = max((after[d] - disks[d]) / 1e3 / lasted for d in disks)
                finally:
                    a.group = None
                    try:
                        os.rmdir(group)
                    except OSError:  # something of the run still ends; the scope takes it along
                        pass
            except Exception as e:  # one run lost must not lose the rest
                print(f"{tag}: FAILED {e!r}", flush=True)
                error = repr(e)
                continue
            disturbed = busy > BUSY or memory > STALLED
            keep({**about, **got, "cell": cells[key], "attempt": attempt, "disturbed": disturbed,
                  "disk_busy_pct": round(100 * busy, 1), "memory_stall_pct": round(100 * memory, 1),
                  "swapped_pages": swapped})
            ok = got["startup_ms"] is not None
            measured = measured or ok
            word = "DISTURBED" if disturbed else "ok" if ok else "NO START"
            print(tag, word, f"{lasted:.0f} s", flush=True)
            if ok and not disturbed:
                return
            if disturbed:
                time.sleep(10)  # whatever disturbed it may be over by then
        if not measured:
            failed += 1
            if error:
                keep({**about, "failed": error})

    def wanted(scene, column):
        if scene == "log":
            return column in LOG_COLUMNS
        return column not in OWN_LOOK or scene == "popup"

    plan_path = f"{a.out}/plan.json"
    plan = json.load(open(plan_path)) if os.path.exists(plan_path) else []
    plan += [name(card, size, scene, column, round_) for card, size in pairs for round_ in range(a.rounds)
             for scene in scenes for column in columns if wanted(scene, column)]
    json.dump(list(dict.fromkeys(plan)), open(plan_path, "w"))

    for round_ in range(max(a.rounds, a.max_rounds)):
        for card, size in pairs:
            if round_ < a.rounds:
                jobs = [(scene, column) for scene in scenes for column in columns if wanted(scene, column)]
            else:
                need = unresolved(read(), card, size, round_)
                jobs = [(scene, column) for scene in scenes for column in columns if (scene, column) in need]
                print(f"round {round_} {card} {size}: {len(jobs)} runs still close", flush=True)
            # shuffled, so that nothing that drifts falls on one column; the same order when resumed
            random.Random(f"{card} {size} {round_}").shuffle(jobs)
            for scene, column in jobs:
                if stop_asked():
                    report(a)
                    sys.exit(STOPPED)
                take(card, size, scene, column, round_)
    report(a)
    print(f"{failed} runs failed" if failed else "every run went through")


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        print("stopped; start again with the same --out to go on")
        sys.exit(STOPPED)
