import struct, zlib, math, os

S = 1024
R = 200
BG = (26, 26, 26, 255)
BLUE = (90, 120, 255, 255)
WHITE = (240, 240, 240, 255)

def in_rr(x, y, radius=R):
    if x < 0 or y < 0 or x >= S or y >= S:
        return False
    cx = min(max(x, radius), S - radius)
    cy = min(max(y, radius), S - radius)
    return (x - cx) ** 2 + (y - cy) ** 2 <= radius ** 2

def in_tri(x, y):
    # triangle (360,260)-(760,512)-(360,764), shrink by 12 px via barycentric margin
    ax, ay, bx, by, cx, cy = 372, 280, 748, 512, 372, 744
    def sign(px, py, qx, qy, rx, ry):
        return (px - rx) * (qy - ry) - (qx - rx) * (py - ry)
    d1 = sign(x, y, ax, ay, bx, by)
    d2 = sign(x, y, bx, by, cx, cy)
    d3 = sign(x, y, cx, cy, ax, ay)
    neg = (d1 < 0) or (d2 < 0) or (d3 < 0)
    pos = (d1 > 0) or (d2 > 0) or (d3 > 0)
    return not (neg and pos)

def in_tray(x, y):
    return 300 <= x < 724 and 790 <= y < 850

rows = []
for y in range(S):
    row = bytearray([0])
    for x in range(S):
        if not in_rr(x, y):
            row += bytes((0, 0, 0, 0))
        elif in_tri(x, y):
            row += bytes(BLUE)
        elif in_tray(x, y):
            row += bytes(WHITE)
        else:
            row += bytes(BG)
    rows.append(bytes(row))
raw = b''.join(rows)

def chunk(tag, data):
    return struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data) & 0xffffffff)

png = b'\x89PNG\r\n\x1a\n'
png += chunk(b'IHDR', struct.pack('>IIBBBBB', S, S, 8, 6, 0, 0, 0))
png += chunk(b'IDAT', zlib.compress(raw, 9))
png += chunk(b'IEND', b'')
os.makedirs('assets', exist_ok=True)
with open('assets/icon.png', 'wb') as f:
    f.write(png)
print('assets/icon.png written', len(png), 'bytes')
