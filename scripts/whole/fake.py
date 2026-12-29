"""Pointer and keys for the headless KWin of a run (org_kde_kwin_fake_input), spoken straight over its socket.
Only ever given the socket in the run's own folder."""
import os, socket, struct, time

class Fake:
    def __init__(self, path):
        # only ever a run's own compositor: the user's would take the input as theirs
        assert path.endswith('/rt/way'), path
        self.s = socket.socket(socket.AF_UNIX); self.s.connect(path); self.next = 2; self.buf = b''
        self.reg = self.new(); self.req(1, 1, struct.pack('<I', self.reg))
        names = {}
        for obj, op, b in self.sync():
            if obj == self.reg and op == 0:
                name, n = struct.unpack_from('<II', b); names[b[8:8 + n - 1].decode()] = (name, struct.unpack_from('<I', b, 8 + (n + 3 & ~3))[0])
        if 'org_kde_kwin_fake_input' not in names: raise RuntimeError('no fake input: ' + ' '.join(names))
        name, version = names['org_kde_kwin_fake_input']; self.id = self.new()
        self.req(self.reg, 0, struct.pack('<I', name) + self.str('org_kde_kwin_fake_input') + struct.pack('<II', min(version, 4), self.id))
        self.req(self.id, 0, self.str('shots') + self.str('pictures of a test')); self.sync()
    def new(self): self.next += 1; return self.next - 1
    def str(self, t): b = t.encode() + b'\0'; return struct.pack('<I', len(b)) + b + b'\0' * (-len(b) % 4)
    def req(self, obj, op, body=b''): self.s.sendall(struct.pack('<IHH', obj, op, 8 + len(body)) + body)
    def sync(self):
        cb = self.new(); self.req(1, 0, struct.pack('<I', cb)); got = []
        while True:
            while len(self.buf) >= 8:
                obj, op, n = struct.unpack_from('<IHH', self.buf)
                if len(self.buf) < n: break
                b, self.buf = self.buf[8:n], self.buf[n:]
                if obj == 1 and op == 0: raise RuntimeError(f'wayland error {b}')
                got.append((obj, op, b))
                if obj == cb: return got
            more = self.s.recv(65536)
            if not more: raise RuntimeError('kwin hung up')
            self.buf += more
    def fixed(self, v): return struct.pack('<i', round(v * 256))
    def move(self, x, y): self.req(self.id, 9, self.fixed(x) + self.fixed(y)); self.sync(); time.sleep(0.03)
    def button(self, down): self.req(self.id, 2, struct.pack('<II', 0x110, down)); self.sync(); time.sleep(0.03)
    def wheel(self, v): self.req(self.id, 3, struct.pack('<I', 0) + self.fixed(v)); self.sync(); time.sleep(0.03)
    def key(self, *codes):
        for c in codes: self.req(self.id, 10, struct.pack('<II', c, 1))
        for c in reversed(codes): self.req(self.id, 10, struct.pack('<II', c, 0))
        self.sync(); pass
