#!/usr/bin/env python3
"""Erkennungsmodell (alle Zeichen einer Notenzeile auf einmal) trainieren und als ONNX exportieren.

  python3 train_det.py daten_ordner[:gewicht][,weitere[:gewicht]] det.onnx [epochen] [start.pt]

Ordner aus det_data.py, beliebig viele; `:gewicht` nimmt einen Ordner so oft in jede Epoche
(z. B. `eigene_seiten:5,stuecke,klavier`, um gezielt auf eigene Seiten nachzutrainieren, ohne das
Übrige zu verlernen).

Fortsetzen: Nach jeder Epoche wird det.pt geschrieben (Modell, Optimierer, Lernraten-Plan, Epoche).
Mit demselben Aufruf und det.pt als viertem Argument geht ein abgebrochener Lauf genau dort weiter
(auch auf einem anderen Rechner, z. B. vom Container auf den Mac); `epochen` ist die Gesamtzahl.
Ein älteres det.pt nur mit Gewichten dient als Startpunkt für einen neuen Lauf.

Daten aus det_strips.py. Eigenes kleines Netz in der Art von CenterNet (keine fremde Lizenz):
Eingabe 1 × 128 × B Graustufen (0 = Tinte, 1 = Papier), 8 px je Linienabstand, B beliebig
(Vielfaches von 16). Ausgaben im Raster 4 px (halber Linienabstand):
  heat  [1, K, 32, B/4]  Wahrscheinlichkeit „hier liegt die Mitte eines Zeichens der Klasse k“
  size  [1, 2, 32, B/4]  Breite/Höhe in Linienabständen
  off   [1, 2, 32, B/4]  Versatz der Mitte innerhalb der Rasterzelle (0..1)
Läuft auf NVIDIA (CUDA), Apple-GPU (MPS, macOS) oder CPU – siehe device.py.
Am Ende: Treffer je Klasse auf Stücken, die nicht im Training waren (Gruppe < 10).
"""
import json
import os
import math
import random
import sys
import time
from pathlib import Path

import cv2
import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

from device import pick_device

dev = pick_device()
torch.manual_seed(0)
random.seed(0)
specs = [a.rsplit(":", 1) if a.rsplit(":", 1)[-1].isdigit() else [a, "1"] for a in sys.argv[1].split(",")]
dirs = [(Path(p), int(w)) for p, w in specs]
out = sys.argv[2]
epochs = int(sys.argv[3]) if len(sys.argv) > 3 else 20
start = sys.argv[4] if len(sys.argv) > 4 else None

H, STRIDE, TILE = 128, 4, 512
classes = json.loads((dirs[0][0] / "classes.json").read_text())
K = len(classes)
train_rows, val_rows = [], []
for d, weight in dirs:
    if json.loads((d / "classes.json").read_text()) != classes:
        sys.exit(f"{d}: andere Klassen als {dirs[0][0]} – Daten mit derselben labels.json erzeugen")
    for line in (d / "labels.jsonl").read_text().splitlines():
        try:
            r = json.loads(line)
        except json.JSONDecodeError:
            continue
        r["path"] = str(d / "streifen" / r["img"])
        # Stücke mit Gruppe < 10 nur zur Prüfung (nie im Training)
        if r["group"] < 10:
            val_rows.append(r)
        else:
            train_rows += [r] * weight
print(f"{len(train_rows)} Streifen Training, {len(val_rows)} Prüfung, {K} Klassen, Gerät {dev}", flush=True)


def load(r):
    return cv2.imread(r["path"], cv2.IMREAD_GRAYSCALE)


def targets(boxes, w):
    """Zielkarten: Gauß-Hügel je Zeichenmitte, Größe und Versatz an der Mittelzelle."""
    gh, gw = H // STRIDE, w // STRIDE
    heat = np.zeros((K, gh, gw), np.float32)
    size = np.zeros((2, gh, gw), np.float32)
    off = np.zeros((2, gh, gw), np.float32)
    mask = np.zeros((gh, gw), np.float32)
    ys, xs = np.mgrid[0:gh, 0:gw]
    for k, x0, y0, x1, y1 in boxes:
        cx, cy = (x0 + x1) / 2 / STRIDE, (y0 + y1) / 2 / STRIDE
        ix, iy = int(cx), int(cy)
        if not (0 <= ix < gw and 0 <= iy < gh):
            continue
        bw, bh = max(x1 - x0, 1.0), max(y1 - y0, 1.0)
        sig = max(0.5, min(bw, bh) / STRIDE / 3.0)
        r = int(3 * sig) + 1
        ya, yb, xa, xb = max(0, iy - r), min(gh, iy + r + 1), max(0, ix - r), min(gw, ix + r + 1)
        g = np.exp(-((xs[ya:yb, xa:xb] - ix) ** 2 + (ys[ya:yb, xa:xb] - iy) ** 2) / (2 * sig * sig))
        heat[k, ya:yb, xa:xb] = np.maximum(heat[k, ya:yb, xa:xb], g)
        heat[k, iy, ix] = 1.0
        size[:, iy, ix] = (bw / 8.0, bh / 8.0)  # in Linienabständen
        off[:, iy, ix] = (cx - ix, cy - iy)
        mask[iy, ix] = 1.0
    return heat, size, off, mask


ID = {c: i for i, c in enumerate(classes)}


def add_graces(crop, boxes):
    """Vorschlagsnoten einzeichnen (in echten Daten selten): kleiner Kopf mit Hals und Fähnchen, oft
    durchgestrichen, oder zwei bis drei mit Balken – links vor vorhandenen Noten, wo Platz ist."""
    heads = [b for b in boxes if classes[b[0]] in ("head_filled", "head_half") and 34 < (b[2] + b[4]) / 2 < 94]
    if not heads:
        return crop, boxes
    boxes = list(boxes)
    ink = int(np.percentile(crop, 1))
    for h in random.sample(heads, min(len(heads), random.randint(1, 4))):
        hx, hy = (h[1] + h[3]) / 2, (h[2] + h[4]) / 2
        n = random.choice([1, 1, 1, 1, 2, 2, 3])
        s = random.uniform(0.55, 0.75)
        hw, hh, step = 10.8 * s, 8.4 * s, random.uniform(8.5, 11.5)
        x1 = hx - random.uniform(12, 20)
        xs = [x1 - (n - 1 - i) * step for i in range(n)]
        # Kopfhöhen auf Linie oder Zwischenraum (Raster 4 px um die Mittellinie)
        y0 = 64 + 4 * round((hy - 64) / 4) + 4 * random.randint(-3, 3)
        ys = [y0 + 4 * random.randint(-1, 1) for _ in xs]
        up = random.random() < 0.85
        ln = random.uniform(16, 22)
        tip = min(ys) - ln if up else max(ys) + ln
        a, b = (tip - 2, max(ys) + hh) if up else (min(ys) - hh, tip + 2)
        l, r = xs[0] - hw / 2 - 3, xs[-1] + hw / 2 + (7 if n == 1 and up else 2)
        if l < 2 or r > crop.shape[1] - 2 or a < 2 or b > H - 2:
            continue
        # Platz? Keine anderen Zeichen und (außer den Notenlinien) kaum Tinte
        if any(q[1] < r and q[3] > l and q[2] < b and q[4] > a for q in boxes):
            continue
        area = crop[int(a):int(b), int(l):int(r)]
        rows = [y for y in range(area.shape[0]) if min(abs(int(a) + y + 0.5 - (64 + 8 * j)) for j in range(-2, 3)) > 1.6]
        if not rows or (area[rows] < 128).mean() > 0.03:
            continue
        S = 8
        c0, c1 = max(0, int(l) - 4), min(crop.shape[1], int(r) + 5)
        m = np.zeros((H * S, (c1 - c0) * S), np.uint8)
        P = lambda x, y: (int(round((x - c0) * S)), int(round(y * S)))
        th = random.uniform(0.8, 1.3)
        new = []
        side = hw / 2 - th / 2
        for x, y in zip(xs, ys):
            cv2.ellipse(m, (P(x, y), (hw * S * 1.03, hh * S * 0.86), -random.uniform(18, 28)), 255, -1)
            for yl in [v for v in range(40, 0, -8) if v >= y - 2] + [v for v in range(88, 128, 8) if v <= y + 2]:  # Hilfslinien
                cv2.line(m, P(x - hw * 0.75, yl), P(x + hw * 0.75, yl), 255, max(1, int(0.8 * S)))
            new.append([ID["head_filled"], x - hw / 2, y - hh / 2, x + hw / 2, y + hh / 2])
            sx = x + side if up else x - side
            cv2.line(m, P(sx, y), P(sx, tip), 255, max(1, int(th * S)))
            new.append([ID["stem"], sx, min(tip, y), sx, max(tip, y)])
        d = 1 if up else -1
        sx = xs[0] + side if up else xs[0] - side
        if n == 1:
            nf = random.choice([1, 1, 1, 2])
            for f in range(nf):
                t = tip + d * f * 4
                pts = np.array([P(sx, t), P(sx + 1.5, t + d * 4), P(sx + 5.2, t + d * 8), P(sx + 4.2, t + d * 13), P(sx + 4.4, t + d * 8.5), P(sx, t + d * 5)])
                cv2.fillPoly(m, [pts], 255)
            new.append([ID["flag8" if nf == 1 else "flag16"], sx, min(tip, tip + d * 13), sx + 5.2, max(tip, tip + d * 13)])
            if random.random() < 0.5:
                my = tip + d * random.uniform(5, 8)
                cv2.line(m, P(sx - 4, my + 4), P(sx + 6, my - 4), 255, max(1, int(0.8 * S)))
        else:
            ex = xs[-1] + side if up else xs[-1] - side
            nb = random.choice([1, 2, 2])
            for f in range(nb):
                y = tip + d * (1.2 + f * 3.6)
                cv2.line(m, P(sx, y), P(ex, y), 255, int(2.3 * S))
                new.append([ID["beam"], sx, y - 1.2, ex, y + 1.2])
            for q in new:
                if q[0] == ID["stem"]:
                    q[0] = ID[f"stem_b{nb}"]
        # beim Verkleinern gemittelt, leicht weichgezeichnet wie der Scan
        k = cv2.resize(m, (c1 - c0, H), interpolation=cv2.INTER_AREA).astype(np.float32) / 255
        k = cv2.GaussianBlur(k, (0, 0), random.uniform(0.35, 0.7))
        crop = crop.copy()
        crop[:, c0:c1] = np.minimum(crop[:, c0:c1], (255 - k * (255 - ink)).astype(np.uint8))
        boxes += new
    return crop, boxes


class Strips(torch.utils.data.Dataset):
    def __init__(self, rows, train):
        self.rows, self.train = rows, train

    def __len__(self):
        return len(self.rows)

    def __getitem__(self, i):
        r = self.rows[i]
        img = load(r)
        w = img.shape[1]
        # zufälliges Stück von TILE px (kürzere Streifen mit Papier auffüllen)
        x0 = random.randint(0, max(0, w - TILE)) if self.train else 0
        crop = np.full((H, TILE), 255, np.uint8)
        part = img[:, x0 : x0 + TILE]
        crop[:, : part.shape[1]] = part
        boxes = [(k, a - x0, b, c - x0, d) for k, a, b, c, d in r["boxes"] if 0 <= (a + c) / 2 - x0 < part.shape[1]]
        if self.train and random.random() < 0.35:
            crop, boxes = add_graces(crop, boxes)
        x = crop.astype(np.float32) / 255.0
        if self.train:
            # Helligkeit/Kontrast leicht verändern
            x = np.clip((x - 0.5) * random.uniform(0.8, 1.2) + 0.5 + random.uniform(-0.08, 0.08), 0, 1)
            if random.random() < 0.3:  # etwas unscharf bzw. verrauscht wie bei Scans und Fotos
                x = cv2.GaussianBlur(x, (0, 0), random.uniform(0.3, 0.9))
            if random.random() < 0.3:
                x = np.clip(x + np.random.normal(0, random.uniform(0.01, 0.06), x.shape).astype(np.float32), 0, 1)
        heat, size, off, mask = targets(boxes, TILE)
        # `skip` (echte_streifen.py): x-Bereiche ohne gesicherte Beschriftung zählen nicht
        valid = np.ones((1, 1, TILE // STRIDE), np.float32)
        for a, b in r.get("skip", []):
            valid[..., max(0, int((a - x0) // STRIDE)) : max(0, math.ceil((b - x0) / STRIDE))] = 0
        return torch.from_numpy(x[None]), torch.from_numpy(heat), torch.from_numpy(size), torch.from_numpy(off), torch.from_numpy(mask * valid[0]), torch.from_numpy(valid)


def cbr(i, o, s=1):
    return nn.Sequential(nn.Conv2d(i, o, 3, s, 1, bias=False), nn.BatchNorm2d(o), nn.ReLU(inplace=True))


class Block(nn.Module):
    def __init__(self, c):
        super().__init__()
        self.a, self.b = cbr(c, c), nn.Sequential(nn.Conv2d(c, c, 3, 1, 1, bias=False), nn.BatchNorm2d(c))

    def forward(self, x):
        return F.relu(x + self.b(self.a(x)))


class Det(nn.Module):
    """Encoder bis 1/16 (Blickfeld über mehrere Linienabstände), dann zurück auf 1/4 mit Abkürzungen."""

    def __init__(self, k):
        super().__init__()
        self.s2 = nn.Sequential(cbr(1, 24, 2), cbr(24, 24))
        self.s4 = nn.Sequential(cbr(24, 48, 2), Block(48), Block(48))
        self.s8 = nn.Sequential(cbr(48, 96, 2), Block(96), Block(96))
        self.s16 = nn.Sequential(cbr(96, 160, 2), Block(160), Block(160))
        self.u8 = cbr(160 + 96, 96)
        self.u4 = cbr(96 + 48, 64)
        self.heat = nn.Sequential(cbr(64, 64), nn.Conv2d(64, k, 1))
        self.size = nn.Sequential(cbr(64, 32), nn.Conv2d(32, 2, 1))
        self.off = nn.Sequential(cbr(64, 32), nn.Conv2d(32, 2, 1))
        self.heat[-1].bias.data.fill_(-2.19)  # Startwahrscheinlichkeit 0,1

    def forward(self, x):
        a = self.s4(self.s2(x))
        b = self.s8(a)
        c = self.s16(b)
        u = self.u8(torch.cat([F.interpolate(c, scale_factor=2.0, mode="nearest"), b], 1))
        u = self.u4(torch.cat([F.interpolate(u, scale_factor=2.0, mode="nearest"), a], 1))
        return self.heat(u), self.size(u), self.off(u)


def focal(logit, gt, valid):
    """CenterNet-Fokusverlust (Mitten positiv, Umgebung je nach Nähe weniger bestraft)."""
    p = torch.sigmoid(logit).clamp(1e-4, 1 - 1e-4)
    pos = gt.eq(1).float() * valid
    neg = (1 - gt.eq(1).float()) * valid
    pl = torch.log(p) * (1 - p) ** 2 * pos
    nl = torch.log(1 - p) * p**2 * (1 - gt) ** 4 * neg
    n = pos.sum().clamp(min=1)
    return -(pl.sum() + nl.sum()) / n


model = Det(K).to(dev)
ckpt = torch.load(start, map_location="cpu") if start else None
if ckpt is not None:
    sd = ckpt["model"] if "model" in ckpt else ckpt
    own = model.state_dict()
    if sd["heat.1.weight"].shape != own["heat.1.weight"].shape:
        # neue Klassen dazugekommen (z. B. Hals mit Balkenzahl): gleiche Klassen übernehmen, neue
        # starten wie ihre Grundklasse („stem_b2“ wie „stem“); Lauf beginnt neu (Optimierer, Plan)
        old = ckpt.get("classes") or []
        for key in ("heat.1.weight", "heat.1.bias"):
            nv = own[key].clone()
            for i, c in enumerate(classes):
                base = c if c in old else c.split("_b")[0]
                if base in old:
                    nv[i] = sd[key][old.index(base)]
            sd[key] = nv
        print(f"Klassen erweitert: {len(old)} → {len(classes)}, neuer Lauf ab diesen Gewichten", flush=True)
        ckpt = {"model": sd}
    model.load_state_dict(sd)
print(f"{sum(p.numel() for p in model.parameters()) / 1e6:.2f} Mio. Parameter", flush=True)
workers = 0 if dev.type == "mps" else min(4, (torch.get_num_threads() or 2))
dl = torch.utils.data.DataLoader(Strips(train_rows, True), batch_size=16, shuffle=True, num_workers=workers, drop_last=True)
# DET_LR: höchste Lernrate (zum Nachtrainieren ab fertigen Gewichten kleiner wählen, z. B. 8e-4)
max_lr = float(os.environ.get("DET_LR", "2e-3"))
opt = torch.optim.AdamW(model.parameters(), lr=max_lr, weight_decay=1e-4)
steps = epochs * max(1, len(dl))
sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=max_lr, total_steps=steps, pct_start=0.1)
first = 0
if ckpt is not None and "epoch" in ckpt:
    opt.load_state_dict(ckpt["opt"])
    for st in opt.state.values():
        for k, v in st.items():
            if torch.is_tensor(v):
                st[k] = v.to(dev)
    first = min(ckpt["epoch"], epochs)
    # Lernraten-Plan an derselben Stelle fortsetzen (Anteil der Epochen; Datenmenge darf anders sein)
    sched.last_epoch = int(first / epochs * steps) - 1
    sched.step()
    print(f"setze fort nach Epoche {first}", flush=True)

for ep in range(first, epochs):
    model.train()
    t0, tot, nb = time.time(), 0.0, 0
    for x, heat, size, off, mask, valid in dl:
        x, heat, size, off, mask, valid = (t.to(dev) for t in (x, heat, size, off, mask, valid))
        ph, ps, po = model(x)
        m = mask[:, None]
        n = mask.sum().clamp(min=1)
        loss = focal(ph, heat, valid) + 0.1 * (F.l1_loss(ps * m, size * m, reduction="sum") / n) + (F.l1_loss(torch.sigmoid(po) * m, off * m, reduction="sum") / n)
        opt.zero_grad()
        loss.backward()
        opt.step()
        sched.step()
        tot += loss.item()
        nb += 1
    print(f"Epoche {ep + 1}/{epochs}: Verlust {tot / max(nb, 1):.3f} ({time.time() - t0:.0f} s)", flush=True)
    torch.save({"model": model.state_dict(), "opt": opt.state_dict(), "epoch": ep + 1, "classes": classes},
               out.replace(".onnx", ".pt"))


def decode(heat, size, off, thr=0.3):
    """Spitzen der Karten (3×3-Maximum) → [(klasse, p, cx, cy, w, h)] in Streifenpixeln."""
    hmax = F.max_pool2d(heat, 3, 1, 1)
    keep = (heat == hmax) & (heat > thr)
    dets = []
    for k, iy, ix in keep[0].nonzero().tolist():
        cx = (ix + off[0, 0, iy, ix].item()) * STRIDE
        cy = (iy + off[0, 1, iy, ix].item()) * STRIDE
        dets.append((k, heat[0, k, iy, ix].item(), cx, cy, size[0, 0, iy, ix].item() * 8, size[0, 1, iy, ix].item() * 8))
    return dets


# Prüfung: Treffer = gleiche Klasse, Mitte höchstens einen halben Linienabstand entfernt
model.eval()
tp = np.zeros(K)
fp = np.zeros(K)
fn = np.zeros(K)
with torch.no_grad():
    for r in val_rows[:600]:
        img = load(r)
        w = (img.shape[1] + 15) // 16 * 16
        x = np.full((H, w), 255, np.uint8)
        x[:, : img.shape[1]] = img
        ph, ps, po = model(torch.from_numpy(x[None, None].astype(np.float32) / 255.0).to(dev))
        dets = decode(torch.sigmoid(ph).cpu(), ps.cpu(), torch.sigmoid(po).cpu())
        gts = [(k, (a + c) / 2, (b + d) / 2) for k, a, b, c, d in r["boxes"] if 0 <= (b + d) / 2 < H]
        used = set()
        for k, p, cx, cy, _w, _h in sorted(dets, key=lambda d: -d[1]):
            best = None
            for j, (gk, gx, gy) in enumerate(gts):
                if j not in used and gk == k and math.hypot(gx - cx, gy - cy) <= 4.0:
                    best = j
                    break
            if best is None:
                fp[k] += 1
            else:
                used.add(best)
                tp[k] += 1
        for j, (gk, _gx, _gy) in enumerate(gts):
            if j not in used:
                fn[gk] += 1
print("Klasse            Treffer  Genauigkeit  Vollständigkeit")
for k in np.argsort(-(tp + fn)):
    if tp[k] + fn[k] == 0:
        continue
    prec = tp[k] / max(tp[k] + fp[k], 1)
    rec = tp[k] / max(tp[k] + fn[k], 1)
    print(f"{classes[k]:<16} {int(tp[k]):>8}  {prec * 100:10.1f} %  {rec * 100:12.1f} %")
P, R = tp.sum() / max(tp.sum() + fp.sum(), 1), tp.sum() / max(tp.sum() + fn.sum(), 1)
print(f"GESAMT: Genauigkeit {P * 100:.1f} %, Vollständigkeit {R * 100:.1f} %")

# Export: Karten schon als Wahrscheinlichkeit (heat, off durch Sigmoid), Breite frei
class Export(nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, x):
        h, s, o = self.m(x)
        return torch.sigmoid(h), s, torch.sigmoid(o)


model.cpu()
torch.onnx.export(Export(model), torch.zeros(1, 1, H, 512), out, input_names=["strip"], output_names=["heat", "size", "off"],
                  dynamic_axes={"strip": {3: "w"}, "heat": {3: "w4"}, "size": {3: "w4"}, "off": {3: "w4"}}, opset_version=17, dynamo=False)
(Path(out).with_suffix(".json")).write_text(json.dumps({"classes": classes, "stride": STRIDE, "height": H, "px_per_il": 8}))
print("exportiert:", out)
