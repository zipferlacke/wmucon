#!/usr/bin/env python3
"""Notenmodell trainieren und als ONNX exportieren.

  python3 train_notes.py ausschnitte.npz[,weitere.npz] notes.onnx [epochen] [start.pt]

Eingabe: 1 × 96 × 56 Graustufen (0 = Tinte, 1 = Papier), 8 px je Linienabstand, Kopf bei
x = 2,75 Linienabständen, y = Mitte. Ausgabe: vier Logit-Gruppen, aneinandergehängt
(Kopf 5 | Hals 3 | Fähnchen/Balken 4 | Punkte 3) – siehe notes_crops.py.
Läuft auf CPU, NVIDIA-GPU (CUDA) oder Apple-GPU (MPS); Threads über OMR_THREADS.
"""
import os
import sys
import time

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

from device import pick_device

dev = pick_device()
torch.manual_seed(0)
np.random.seed(0)
files = sys.argv[1].split(",")
out = sys.argv[2]
epochs = int(sys.argv[3]) if len(sys.argv) > 3 else 8
parts = [np.load(f) for f in files]
X = np.concatenate([p["x"] for p in parts])
Y = np.stack([np.concatenate([p[k] for p in parts]).astype(np.int64) for k in ("head", "stem", "flags", "dots")], 1)
G = np.concatenate([p["g"] for p in parts])
val = G < 10
xt, yt, xv, yv = X[~val], Y[~val], X[val], Y[val]
SIZES = [5, 3, 4, 3]
NAMES = ["Kopf", "Hals", "Fähnchen", "Punkte"]
print(f"Gerät {dev}, Training {len(xt)}, Prüfung {len(xv)}")


def weights(col, n):
    c = np.bincount(yt[:, col], minlength=n).astype(np.float32)
    w = 1.0 / np.sqrt(np.maximum(c, 50))
    print(f"  {NAMES[col]}: {c.astype(int).tolist()}")
    return torch.tensor(w / w.mean(), dtype=torch.float32, device=dev)


W = [weights(i, n) for i, n in enumerate(SIZES)]


class Net(nn.Module):
    def __init__(self):
        super().__init__()

        def block(i, o):
            return nn.Sequential(nn.Conv2d(i, o, 3, padding=1, bias=False), nn.BatchNorm2d(o), nn.ReLU(inplace=True),
                                 nn.Conv2d(o, o, 3, padding=1, bias=False), nn.BatchNorm2d(o), nn.ReLU(inplace=True))

        # erster Schritt mit Schrittweite 2 (spart Rechenzeit, Striche sind ≥ 1 px breit)
        self.b1 = nn.Sequential(nn.Conv2d(1, 16, 3, stride=2, padding=1, bias=False), nn.BatchNorm2d(16), nn.ReLU(inplace=True),
                                nn.Conv2d(16, 16, 3, padding=1, bias=False), nn.BatchNorm2d(16), nn.ReLU(inplace=True))
        self.b2, self.b3 = block(16, 32), block(32, 64)
        self.b4 = nn.Sequential(nn.Conv2d(64, 96, 3, padding=1, bias=False), nn.BatchNorm2d(96), nn.ReLU(inplace=True))
        # Lage bleibt wichtig (oben/unten = Halsrichtung, rechts = Punkt): kein globales Pooling
        self.fc1 = nn.Linear(96 * 6 * 3, 128)
        self.fc2 = nn.Linear(128, sum(SIZES))

    def forward(self, x):
        x = self.b1(x)  # 48 × 28
        x = F.max_pool2d(self.b2(x), 2)  # 24 × 14
        x = F.max_pool2d(self.b3(x), 2)  # 12 × 7
        x = F.max_pool2d(self.b4(x), 2)  # 6 × 3
        x = torch.flatten(x, 1)
        return self.fc2(F.dropout(F.relu(self.fc1(x)), 0.2, self.training))


def split_logits(z):
    res, a = [], 0
    for n in SIZES:
        res.append(z[:, a:a + n])
        a += n
    return res


net = Net()
if len(sys.argv) > 4:
    net.load_state_dict(torch.load(sys.argv[4], map_location="cpu"))
net.to(dev)
print(sum(p.numel() for p in net.parameters()), "Parameter")
B = 256
opt = torch.optim.AdamW(net.parameters(), lr=2e-3, weight_decay=1e-4)
steps = epochs * (len(xt) // B + 1)
# Weitertrainieren (Feinabstimmung, z. B. auf eine Notenausgabe): kleinere Lernrate mit OMR_LR=5e-4
sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=float(os.environ.get("OMR_LR", "3e-3")), total_steps=steps, pct_start=0.15)


def batch_tensor(xb, train):
    x = torch.from_numpy(xb).float().unsqueeze(1) / 255.0
    if train:
        b = x.shape[0]
        x = x * torch.empty(b, 1, 1, 1).uniform_(0.8, 1.15) + torch.empty(b, 1, 1, 1).uniform_(-0.1, 0.1)
        if np.random.rand() < 0.5:
            dx, dy = np.random.randint(-1, 2), np.random.randint(-2, 3)
            x = torch.roll(x, shifts=(dy, dx), dims=(2, 3))
        x = x.clamp(0, 1)
    return x.to(dev)


def loss_of(z, y):
    zs = split_logits(z)
    is_head = y[:, 0] > 0
    loss = F.cross_entropy(zs[0], y[:, 0], weight=W[0], label_smoothing=0.03)
    if is_head.any():
        for k in (1, 2, 3):
            loss = loss + F.cross_entropy(zs[k][is_head], y[is_head, k], weight=W[k], label_smoothing=0.03)
    return loss


def predict(xs):
    net.eval()
    res = []
    with torch.no_grad():
        for i in range(0, len(xs), 1024):
            z = net(batch_tensor(xs[i:i + 1024], False))
            res.append(np.stack([p.argmax(1).cpu().numpy() for p in split_logits(z)], 1))
    net.train()
    return np.concatenate(res) if res else np.zeros((0, 4), np.int64)


def report(pred):
    h = yv[:, 0] > 0
    line = [f"Kopf {np.mean(pred[:, 0] == yv[:, 0]) * 100:.2f}"]
    for k in (1, 2, 3):
        line.append(f"{NAMES[k]} {np.mean(pred[h, k] == yv[h, k]) * 100:.2f}")
    # Notenwert ganz richtig (Kopf, Hals, Fähnchen, Punkte)
    ok = np.all(pred[h] == yv[h], axis=1).mean() * 100
    return ", ".join(line) + f" | ganz richtig {ok:.2f} %"


for ep in range(epochs):
    t0 = time.time()
    perm = np.random.permutation(len(xt))
    tot, n = 0.0, 0
    for i in range(0, len(perm), B):
        idx = perm[i:i + B]
        x = batch_tensor(xt[idx], True)
        y = torch.from_numpy(yt[idx]).to(dev)
        loss = loss_of(net(x), y)
        opt.zero_grad()
        loss.backward()
        opt.step()
        sched.step()
        tot += loss.item() * len(idx)
        n += len(idx)
    print(f"Epoche {ep + 1}: Verlust {tot / n:.3f} – {report(predict(xv))} ({time.time() - t0:.0f} s)", flush=True)

pred = predict(xv)
print("\nVerwechslungen (Prüfmenge):")
for k, n in enumerate(SIZES):
    m = yv[:, 0] > 0 if k else np.ones(len(yv), bool)
    cm = np.zeros((n, n), np.int64)
    np.add.at(cm, (yv[m, k], pred[m, k]), 1)
    print(f"  {NAMES[k]} (Zeile = richtig, Spalte = erkannt):")
    for r in cm:
        print("    " + " ".join(f"{v:7d}" for v in r))
net.eval().cpu()
torch.save(net.state_dict(), out.replace(".onnx", ".pt"))
torch.onnx.export(net, torch.zeros(1, 1, 96, 56), out, input_names=["input"], output_names=["logits"],
                  dynamic_axes={"input": {0: "n"}, "logits": {0: "n"}}, opset_version=13, dynamo=False)
print("exportiert:", out)
