"""A plain program that prints a long log at each b: output through hyq, with no QxTui in it.

One process for the whole run, so that its processor time and memory are all in one place."""
import os, termios, tty

LINES = 200_000
# the colour of the bar behind a finished log, in turn: run.py waits for it
ENDS = [(40, 120, 230), (40, 200, 80)]
LEVELS = [(2, "INFO "), (2, "INFO "), (2, "INFO "), (3, "WARN "), (1, "ERROR"), (4, "DEBUG")]
PARTS = ["server", "store", "queue", "render", "net"]


def line(n):
    colour, level = LEVELS[n * 7 % len(LEVELS)]
    return (f"12:{n // 3600 % 60:02}:{n // 60 % 60:02}.{n % 1000:03} \x1b[3{colour}m{level}\x1b[0m "
            f"{PARTS[n % len(PARTS)]:6} request {n:7} from 10.0.{n % 256}.{n * 13 % 256} took {n * 37 % 997:3} ms\n")


def put(data):
    view = memoryview(data)
    while view:
        view = view[os.write(1, view):]


def main():
    log = "".join(map(line, range(LINES))).encode()
    old = termios.tcgetattr(0)
    tty.setcbreak(0)
    cols, rows = os.get_terminal_size()
    with open("size", "w") as f:
        f.write(f"{cols} {rows}")
    first = "".join(map(line, range(rows - 2)))
    # the magenta cell is what the harness times the start by
    put(f"\x1b[?25l\x1b[2J\x1b[H\x1b[48;2;255;0;255m \x1b[0m\n{first}".encode())
    done = 0
    try:
        while key := os.read(0, 1):
            if key == b"b":
                done += 1
                r, g, b = ENDS[done % 2]
                put(b"\n" + log + f"\x1b[48;2;{r};{g};{b}m{' ' * 40}\x1b[0m".encode())
    finally:
        termios.tcsetattr(0, termios.TCSADRAIN, old)


main()
