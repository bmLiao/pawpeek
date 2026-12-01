# 精靈圖每一列切格合成一個透明 GIF（不需要瀏覽器）
# 用法：python -I rows-to-gifs.py [精靈圖.png] [輸出資料夾]
# 預設讀 ../fox_sheet.png，輸出到 ../gifs/fox_row_<列號>.gif
# 每列格數與每格時間照 PawPeek（src/webview.rs 的 STATES、detectRowFrames、buildFrames）
import os, sys
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
SHEET = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, '..', 'fox_sheet.png')
OUT = sys.argv[2] if len(sys.argv) > 2 else os.path.join(HERE, '..', 'gifs')
COLS = 8

# 列號 → (名稱, 定義)；與 src/webview.rs 的 STATES 相同
STATES = {
    0: ('idle', dict(frames=[(0, 280), (1, 110), (2, 110), (3, 140), (4, 140), (5, 320)], slow=6)),
    1: ('running-right', dict(count=8, dur=120, last=220)),
    2: ('running-left', dict(count=8, dur=120, last=220)),
    3: ('waving', dict(count=4, dur=140, last=280)),
    4: ('jumping', dict(count=5, dur=140, last=280)),
    5: ('failed', dict(count=8, dur=140, last=240)),
    6: ('waiting', dict(count=6, dur=150, last=260)),
    7: ('running', dict(count=6, dur=120, last=220)),
    8: ('review', dict(count=6, dur=150, last=280)),
}


def detect_frames(cells):
    """從右往左找最後一個有圖的格子（同 detectRowFrames 的門檻：alpha>40 至少 30 個取樣點）"""
    for c in range(COLS - 1, -1, -1):
        a = cells[c].getchannel('A')
        w, h = a.size
        px = a.load()
        hits = sum(1 for y in range(2, h - 2, 3) for x in range(2, w - 2, 3) if px[x, y] > 40)
        if hits >= 30:
            return c + 1
    return 0


def build_frames(s, n):
    """回傳 [(欄, 毫秒)]，同 buildFrames"""
    if 'frames' in s:
        slow = s.get('slow', 1)
        if not n or n == len(s['frames']):
            return [(c, d * slow) for c, d in s['frames']]
        total = sum(d for _, d in s['frames']) * slow
        return [(i, round(total / n)) for i in range(n)]
    count = n or s['count']
    return [(i, s['last'] if i == count - 1 else s['dur']) for i in range(count)]


def gif_durations(ms):
    """GIF 每格時間只能存 10ms 的倍數：用累積進位分配，讓每格換格時間點誤差 < 5ms、一輪總長與 PawPeek 相同
    （例：待機 8 格各 825ms → 830、820、830、820…，一輪仍是 6600ms）"""
    out, acc, done = [], 0, 0
    for d in ms:
        acc += d
        t = round(acc / 10) * 10
        out.append(t - done)
        done = t
    return out


def to_gif(cells, frames, path):
    # 共用調色盤（255 色 + 1 透明）；alpha < 128 當透明
    w, h = cells[0].size
    used = [cells[c] for c, _ in frames]
    mos = Image.new('RGB', (w, h * len(used)))
    for i, im in enumerate(used):
        mos.paste(im.convert('RGB'), (0, i * h))
    pal = mos.quantize(colors=255, method=Image.Quantize.FASTOCTREE)
    out = []
    for im in used:
        q = im.convert('RGB').quantize(palette=pal, dither=Image.Dither.NONE)
        q.putpalette(pal.getpalette()[:255 * 3] + [0, 0, 0])
        hole = im.getchannel('A').point(lambda v: 255 if v < 128 else 0)
        q.paste(255, mask=hole)
        out.append(q)
    out[0].save(path, save_all=True, append_images=out[1:], duration=gif_durations([d for _, d in frames]),
                loop=0, transparency=255, disposal=2)


def main():
    sheet = Image.open(SHEET).convert('RGBA')
    W, H = sheet.size
    cw = W / COLS
    rows = round(H / (cw * 208 / 192))
    ch = H / rows
    os.makedirs(OUT, exist_ok=True)
    base = os.path.splitext(os.path.basename(SHEET))[0].replace('_sheet', '')
    for r in range(rows):
        cells = [sheet.crop((round(c * cw), round(r * ch), round((c + 1) * cw), round((r + 1) * ch))) for c in range(COLS)]
        n = detect_frames(cells)
        if not n:
            print(f'第 {r} 列：整列空白，略過')
            continue
        name, s = STATES.get(r, (f'row{r}', dict(count=8, dur=150, last=150)))
        frames = build_frames(s, n)
        path = os.path.join(OUT, f'{base}_row_{r}.gif')
        to_gif(cells, frames, path)
        print(f'第 {r} 列 {name}：{len(frames)} 格・{sum(d for _, d in frames) / 1000:.2f} 秒 → {os.path.relpath(path)}（{os.path.getsize(path) // 1024} KB）')


if __name__ == '__main__':
    main()
